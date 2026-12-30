//! These COM interfaces are created, used and released on the media MTA.
//! Neither the player nor the mixer can fall back to the system endpoint.

mod bands;
mod loopback;
mod mixer;
mod pulse;

pub(crate) use pulse::PulseStream;

/// Each step feeds 10 ms of generated audio directly into the production filter.
#[cfg(test)]
pub(crate) fn test_envelope() -> impl FnMut(&dyn Fn(usize) -> f32) -> Option<f32> {
    let mut analyzer = bands::Bands::new(48000, 1);
    move |signal| {
        let mut update = None;
        for i in 0..480 {
            update = analyzer.frame(&[signal(i)]);
        }
        update
    }
}

#[test]
fn quiet_consonants_and_voiced_tails_keep_the_envelope_alive() {
    let mut step = test_envelope();
    for _ in 0..3 {
        for (gain, hz, count) in [(0.08, 200., 15), (0.0016, 5700., 30), (0.0012, 1300., 35)] {
            let mut gap = 0;
            for _ in 0..count {
                if let Some(level) =
                    step(&|i| gain * (std::f32::consts::TAU * i as f32 * hz / 48000.).sin())
                {
                    assert!(level >= 0.08, "{hz} Hz fell to {level}");
                    gap = 0;
                } else {
                    gap += 1;
                    assert!(gap < 4, "missing 40 ms of audible {hz} Hz");
                }
            }
        }
    }
    for _ in 0..5 {
        step(&|_| 0.);
    }
    assert!(step(&|_| 0.).is_none());
}

pub(super) use mixer::Mixer;
pub use mixer::MixerRow;

use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    ptr,
};
use windows::{
    Win32::{
        Foundation::{
            APPMODEL_ERROR_NO_APPLICATION, APPMODEL_ERROR_NO_PACKAGE, E_FAIL, HANDLE, NO_ERROR,
            S_FALSE, S_OK, WAIT_TIMEOUT,
        },
        Media::Audio::{
            AudioSessionStateActive, AudioSessionStateExpired,
            Endpoints::{IAudioEndpointVolume, IAudioMeterInformation},
            IAudioSessionControl2, IAudioSessionEnumerator, IAudioSessionManager2, IMMDevice,
            IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eMultimedia, eRender,
        },
        Storage::Packaging::Appx::GetApplicationUserModelId,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
            },
        },
        UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY},
    },
    core::{HSTRING, Interface, Owned, PWSTR, Result},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    pub percent: u8,
    pub muted: bool,
}

impl Volume {
    fn new(level: f32, muted: bool) -> Option<Self> {
        (0.0..=1.0).contains(&level).then(|| Self {
            percent: (level * 100.0).round() as u8,
            muted,
        })
    }

    fn read(control: &ISimpleAudioVolume) -> Option<Self> {
        // SAFETY: Read a session control obtained in this apartment.
        unsafe {
            Self::new(
                control.GetMasterVolume().ok()?,
                control.GetMute().ok()?.as_bool(),
            )
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Level(u8),
    Mute(bool),
}

impl Change {
    fn apply(self, control: &ISimpleAudioVolume) -> bool {
        // SAFETY: Session-scoped interface only. The event context is optional
        // and the worker reads back the actual level after each change.
        unsafe {
            match self {
                Self::Level(n) if n <= 100 => {
                    control.SetMasterVolume(f32::from(n) / 100., ptr::null())
                }
                Self::Level(_) => return false,
                Self::Mute(muted) => control.SetMute(muted, ptr::null()),
            }
            .is_ok()
        }
    }
}

#[derive(Default)]
pub(super) struct Audio {
    device: Option<String>,
    session: Option<String>,
    source: Option<String>,
    system: Option<Volume>,
    player: Option<Volume>,
    capture: Option<PlaybackProcess>,
}

impl Audio {
    pub fn system_volume(&self) -> Option<Volume> {
        self.system
    }

    pub fn player_volume(&self) -> Option<Volume> {
        self.player
    }

    pub fn player_source(&self) -> Option<&str> {
        self.source.as_deref()
    }

    pub fn take_capture(&mut self) -> Option<PlaybackProcess> {
        self.capture.take()
    }

    pub fn refresh(&mut self, source: Option<&str>, prefer_discord: bool) -> bool {
        let old = std::mem::take(self);
        self.read(source, prefer_discord);
        old.device != self.device || old.session != self.session
    }

    fn read(&mut self, source: Option<&str>, prefer_discord: bool) {
        let Some((id, device)) = endpoint() else {
            return;
        };
        self.device = Some(id);
        // SAFETY: Both interfaces belong to this worker's live audio endpoint.
        // Read the endpoint and session independently so a missing player is harmless.
        unsafe {
            self.system = device
                .Activate::<IAudioEndpointVolume>(CLSCTX_INPROC_SERVER, None)
                .ok()
                .and_then(|control| {
                    Volume::new(
                        control.GetMasterVolumeLevelScalar().ok()?,
                        control.GetMute().ok()?.as_bool(),
                    )
                });
        }
        for source in prefer_discord
            .then_some("Discord")
            .into_iter()
            .chain(source)
        {
            if source.is_empty() {
                continue;
            }
            let Some(routes) = matching_sessions(&device, source) else {
                continue;
            };
            self.capture = routes.capture;
            if let Some((id, control)) = routes.volume
                && let Some(volume) = Volume::read(&control)
            {
                self.source = Some(source.into());
                self.session = Some(id);
                self.player = Some(volume);
                break;
            }
        }
    }

    fn current_device(&self) -> Option<IMMDevice> {
        let (id, device) = endpoint()?;
        (self.device.as_ref()? == &id).then_some(device)
    }

    pub fn change_system(&self, change: Change) -> bool {
        let Some(device) = self.current_device() else {
            return false;
        };
        // SAFETY: Reacquire the same endpoint in this apartment. A null context
        // requests no identifying event GUID. The caller reads back actual state.
        unsafe {
            let Ok(control) = device.Activate::<IAudioEndpointVolume>(CLSCTX_INPROC_SERVER, None)
            else {
                return false;
            };
            match change {
                Change::Level(n) => {
                    control.SetMasterVolumeLevelScalar(f32::from(n) / 100.0, ptr::null())
                }
                Change::Mute(muted) => control.SetMute(muted, ptr::null()),
            }
            .is_ok()
        }
    }

    pub fn change_player(&self, change: Change) -> bool {
        let (Some(device), Some(source)) = (self.current_device(), self.source.as_ref()) else {
            return false;
        };
        let Some((id, control)) = matching_sessions(&device, source).and_then(|r| r.volume) else {
            return false;
        };
        self.session.as_ref() == Some(&id)
            && self.current_device().is_some()
            && change.apply(&control)
    }
}

fn endpoint() -> Option<(String, IMMDevice)> {
    // SAFETY: Called only on the initialised media worker. GetId transfers
    // one task-allocated, NUL-terminated string to take_id.
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER).ok()?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        Some((take_id(device.GetId().ok()?)?, device))
    }
}

unsafe fn take_id(value: PWSTR) -> Option<String> {
    if value.is_null() {
        return None;
    }
    // SAFETY: The caller transfers a single Core Audio task allocation.
    // Copy it before freeing, also on invalid UTF-16.
    unsafe {
        let id = value.to_string().ok();
        CoTaskMemFree(Some(value.0.cast()));
        id.filter(|s| !s.is_empty())
    }
}

struct Session {
    control: IAudioSessionControl2,
    pid: u32,
    active: bool,
}

fn sessions(device: &IMMDevice) -> Option<impl Iterator<Item = Result<Session>>> {
    // SAFETY: The enumerator and its session objects stay on the media MTA.
    unsafe {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_INPROC_SERVER, None).ok()?;
        let list = manager.GetSessionEnumerator().ok()?;
        let count = list.GetCount().ok()?;
        Some((0..count).filter_map(move |i| Session::read(&list, i).transpose()))
    }
}

impl Session {
    fn read(list: &IAudioSessionEnumerator, index: i32) -> Result<Option<Self>> {
        // SAFETY: Check the raw HRESULT. The projected GetProcessId also
        // accepts shared sessions, for which the first PID is not the owner.
        unsafe {
            let control: IAudioSessionControl2 = list.GetSession(index)?.cast()?;
            let state = control.GetState()?;
            if state == AudioSessionStateExpired {
                return Ok(None);
            }
            match control.IsSystemSoundsSession() {
                S_OK => return Ok(None),
                S_FALSE => {}
                _ => return Err(E_FAIL.into()),
            }
            let mut pid = 0;
            let status = (control.vtable().GetProcessId)(control.as_raw(), &mut pid);
            if status != S_OK || pid == 0 {
                return Err(E_FAIL.into());
            }
            Ok(Some(Self {
                control,
                pid,
                active: state == AudioSessionStateActive,
            }))
        }
    }

    fn instance(&self) -> Option<String> {
        // SAFETY: Core Audio transfers one task allocation to take_id.
        unsafe { take_id(self.control.GetSessionInstanceIdentifier().ok()?) }
    }

    fn process(&self) -> Option<Owned<HANDLE>> {
        // SAFETY: Non-inheritable, read-only handle. Observe exit without waiting.
        unsafe {
            let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
            let handle = Owned::new(OpenProcess(rights, false, self.pid).ok()?);
            (WaitForSingleObject(*handle, 0) == WAIT_TIMEOUT).then_some(handle)
        }
    }
}

pub(crate) fn image(process: HANDLE) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    // SAFETY: The live process is borrowed. The capacity is in UTF-16 units.
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
    }
    String::from_utf16(path.get(..len as usize)?).ok()
}

fn desktop_spotify(image: &str, root: &Path) -> bool {
    root.is_absolute()
        && !image.starts_with(r"\\")
        && root
            .join(r"Spotify\Spotify.exe")
            .to_str()
            .is_some_and(|expected| image.eq_ignore_ascii_case(expected))
}

pub(crate) fn known_browser(source: &str) -> Option<&'static str> {
    // Match only known source IDs and exact executable names, never a tab title.
    for exe in [
        "firefox.exe",
        "chrome.exe",
        "msedge.exe",
        "brave.exe",
        "opera.exe",
        "vivaldi.exe",
    ] {
        if source.eq_ignore_ascii_case(exe) || source.eq_ignore_ascii_case(&exe[..exe.len() - 4]) {
            return Some(exe);
        }
    }
    match source {
        "Mozilla.Firefox" | "Mozilla.Firefox_n80bbvh6b1yt2!App" => Some("firefox.exe"),
        "Google.Chrome" => Some("chrome.exe"),
        "Microsoft.MicrosoftEdge_8wekyb3d8bbwe!MicrosoftEdge" => Some("msedge.exe"),
        _ => None,
    }
}

pub(super) fn browser_executable(source: &str) -> Option<&'static str> {
    known_browser(source).or_else(|| {
        // Firefox may publish its installation-specific Windows AppID.
        // An opaque ID is never evidence by itself. Resolve only a bounded
        // hex key in AppsFolder, then independently check the session image.
        let id = firefox_key(source)?;
        let key = HSTRING::from(format!(r"shell:AppsFolder\{id}"));
        // SAFETY: The fixed namespace cannot contain a user-supplied path.
        // Ask for metadata only. GetDisplayName transfers a task allocation.
        let name = unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(&key, None).ok()?;
            take_id(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?)?
        };
        matches!(name.as_str(), "Firefox" | "Mozilla Firefox").then_some("firefox.exe")
    })
}

pub(crate) fn firefox_key(source: &str) -> Option<&str> {
    let id = source
        .strip_suffix(";PrivateBrowsingAUMID")
        .unwrap_or(source);
    (id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some(id)
}

fn matches_source(process: HANDLE, source: &str, executable: Option<&str>) -> Option<bool> {
    if let Some(exe) = executable {
        return Some(
            Path::new(&image(process)?)
                .file_name()?
                .eq_ignore_ascii_case(exe),
        );
    }
    let mut name = [0u16; 256];
    let mut length = name.len() as u32;
    // SAFETY: The handle and bounded output buffer remain live for the call.
    let result =
        unsafe { GetApplicationUserModelId(process, &mut length, Some(PWSTR(name.as_mut_ptr()))) };
    match result {
        NO_ERROR => Some(
            name[..name.iter().position(|c| *c == 0)?]
                .iter()
                .copied()
                .eq(source.encode_utf16()),
        ),
        APPMODEL_ERROR_NO_APPLICATION | APPMODEL_ERROR_NO_PACKAGE => {
            // Store IDs require the exact packaged identity above. For desktop
            // Spotify require a known source and a matching full process image.
            if !super::media::is_spotify(source) || source.contains('!') {
                return Some(false);
            }
            let path = image(process)?;
            if !Path::new(&path)
                .file_name()?
                .eq_ignore_ascii_case("Spotify.exe")
            {
                return Some(false);
            }
            Some(
                [
                    "APPDATA",
                    "LOCALAPPDATA",
                    "ProgramFiles",
                    "ProgramFiles(x86)",
                ]
                .into_iter()
                .filter_map(std::env::var_os)
                .any(|root| desktop_spotify(&path, Path::new(&root))),
            )
        }
        _ => None,
    }
}

// Keep the verified kernel object alive while its PID is displayed. No COM
// interfaces leave the media apartment.
pub(super) struct PlaybackProcess {
    pub pid: u32,
    handle: OwnedHandle,
}

impl PlaybackProcess {
    fn new(pid: u32, process: Owned<HANDLE>) -> Self {
        let process = std::mem::ManuallyDrop::new(process);
        // SAFETY: Transfer sole ownership of the non-inheritable OpenProcess
        // handle. OwnedHandle closes the same handle when the last view drops.
        let handle = unsafe { OwnedHandle::from_raw_handle(process.0) };
        Self { pid, handle }
    }

    pub fn live(&self) -> bool {
        // SAFETY: Borrow the verified process for a non-blocking exit check.
        unsafe { WaitForSingleObject(HANDLE(self.handle.as_raw_handle()), 0) == WAIT_TIMEOUT }
    }

    #[cfg(test)]
    pub(super) fn simulated(pid: u32, exited: bool) -> Self {
        use windows::Win32::System::Threading::CreateEventW;
        // SAFETY: Private event with the same wait semantics as a process
        // handle. No running applications or audio devices are inspected.
        let event = unsafe { Owned::new(CreateEventW(None, true, exited, None).unwrap()) };
        Self::new(pid, event)
    }
}

#[derive(Default)]
struct Candidates {
    sessions: usize,
    active: Option<u32>,
}

impl Candidates {
    // Volume always requires one exact session, including inactive sessions.
    // Capture only needs all active matches to agree on one live process.
    fn observe(&mut self, pid: u32, active: bool) -> Option<bool> {
        self.sessions += 1;
        if !active {
            return Some(false);
        }
        match self.active.replace(pid) {
            None => Some(true),
            Some(old) if old == pid => Some(false),
            Some(_) => None,
        }
    }
}

struct Routes {
    volume: Option<(String, ISimpleAudioVolume)>,
    capture: Option<PlaybackProcess>,
}

fn matching_sessions(device: &IMMDevice, source: &str) -> Option<Routes> {
    let mut candidates = Candidates::default();
    let mut capture = None;
    let mut single = None;
    let executable = if source == "Discord" {
        Some("Discord.exe")
    } else {
        browser_executable(source)
    };
    for session in sessions(device)? {
        let session = session.ok()?;
        let process = session.process();
        let matched = process
            .as_ref()
            .and_then(|p| matches_source(**p, source, executable));
        match matched {
            Some(false) => continue,
            // A stale, inaccessible session still blocks volume writes, but
            // cannot be the playing process. Unknown active owners fail closed.
            None if !session.active => {
                candidates.sessions += 1;
                continue;
            }
            None => return None,
            Some(true) => {}
        }
        if candidates.observe(session.pid, session.active)? {
            let process = process?;
            if image(*process).as_deref().and_then(discord_executable) == Some(false) {
                capture = Some(PlaybackProcess::new(session.pid, process));
            }
        }
        single = Some(session);
    }
    let volume = single
        .filter(|_| candidates.sessions == 1)
        .and_then(|session| Some((session.instance()?, session.control.cast().ok()?)));
    Some(Routes { volume, capture })
}

/// Peak levels from separate Windows render sessions, never the mixed endpoint.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlowLevels {
    pub media: Option<f32>,
    pub discord: Option<f32>,
}

impl GlowLevels {
    fn include(&mut self, discord: bool, level: f32) {
        if !(0.0..=1.0).contains(&level) {
            return;
        }
        let peak = if discord {
            &mut self.discord
        } else {
            &mut self.media
        };
        *peak = Some(peak.unwrap_or_default().max(level));
    }
}

fn discord_executable(path: &str) -> Option<bool> {
    let exe = Path::new(path).file_name()?;
    Some(
        [
            "Discord.exe",
            "DiscordPTB.exe",
            "DiscordCanary.exe",
            "DiscordDevelopment.exe",
        ]
        .iter()
        .any(|name| exe.eq_ignore_ascii_case(name)),
    )
}

struct SessionPeak {
    discord: bool,
    meter: IAudioMeterInformation,
    volume: ISimpleAudioVolume,
}

impl SessionPeak {
    fn new(session: Session) -> Option<Self> {
        let process = session.process()?;
        let discord = discord_executable(&image(*process)?)?;
        Some(Self {
            discord,
            meter: session.control.cast().ok()?,
            volume: session.control.cast().ok()?,
        })
    }

    fn level(&self) -> Option<f32> {
        // SAFETY: Read scalar values from one render session on the owning MTA.
        unsafe {
            let peak = self.meter.GetPeakValue().ok()?;
            if peak <= 0. || self.volume.GetMute().ok()?.as_bool() {
                return Some(0.);
            }
            Some(peak * self.volume.GetMasterVolume().ok()?)
        }
    }
}

pub(super) struct PeakMeter(Vec<SessionPeak>);

impl PeakMeter {
    pub fn open() -> Option<Self> {
        let (_, device) = endpoint()?;
        // Cache interfaces between samples. An unknown owner cannot safely be
        // assigned to either glow. Never substitute a mixed endpoint reading.
        let controls = sessions(&device)?.flatten().filter_map(SessionPeak::new);
        Some(Self(controls.collect()))
    }

    pub fn levels(&self, include_media: bool) -> GlowLevels {
        let mut levels = GlowLevels::default();
        for session in &self.0 {
            if (include_media || session.discord)
                && let Some(level) = session.level()
            {
                levels.include(session.discord, level);
            }
        }
        levels
    }
}

#[test]
fn discord_and_media_peaks_never_cross_or_add_between_sessions() {
    let mut levels = GlowLevels::default();
    for path in ["Discord.exe", "discordPTB.EXE", "DiscordCanary.exe"] {
        levels.include(discord_executable(path).unwrap(), 0.8);
    }
    assert_eq!(levels.media, None);
    assert_eq!(levels.discord, Some(0.8));
    for (exe, peak) in [
        ("firefox.exe", 0.3),
        ("Spotify.exe", 0.2),
        ("NotDiscord.exe", f32::NAN),
    ] {
        levels.include(discord_executable(exe).unwrap(), peak);
    }
    assert_eq!(
        levels,
        GlowLevels {
            media: Some(0.3),
            discord: Some(0.8)
        }
    );
    assert_eq!(discord_executable("NotDiscord.exe"), Some(false));
    assert_eq!(discord_executable(""), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_requires_one_active_owner_while_volume_requires_one_session() {
        let mut matches = Candidates::default();
        assert_eq!(matches.observe(1, false), Some(false));
        assert_eq!(matches.active, None);
        assert_eq!(matches.observe(7, true), Some(true));
        assert_eq!(matches.observe(7, true), Some(false));
        assert_eq!(matches.observe(9, false), Some(false));
        assert_eq!(matches.active, Some(7));
        assert_eq!(matches.sessions, 4);
        assert_eq!(matches.observe(8, true), None);
    }

    #[test]
    fn browser_routes_require_a_known_executable_or_bounded_windows_identity() {
        assert_eq!(browser_executable("FIREFOX.EXE"), Some("firefox.exe"));
        assert_eq!(browser_executable("Firefox - YouTube"), None);
        assert_eq!(browser_executable("chrome.exe.tmp"), None);
        let id = "0123456789abcdef";
        assert_eq!(firefox_key(id), Some(id));
        assert_eq!(firefox_key(&format!("{id};PrivateBrowsingAUMID")), Some(id));
        for key in ["0123456789abcdeg", "../firefox", "0123456789abcdef;open"] {
            assert_eq!(firefox_key(key), None);
        }
    }

    #[test]
    fn volume_is_rounded_without_inventing_levels_on_failure() {
        assert_eq!(
            Volume::new(0.786, true),
            Some(Volume {
                percent: 79,
                muted: true
            })
        );
        assert_eq!(Volume::new(0.0, false).unwrap().percent, 0);
        assert_eq!(Volume::new(1.0, false).unwrap().percent, 100);
        assert_eq!(Volume::new(f32::NAN, true), None);
        assert_eq!(Volume::new(-0.1, false), None);
        assert_eq!(Volume::new(1.1, false), None);
    }

    #[test]
    fn spotify_requires_an_exact_local_install_image() {
        let root = Path::new(r"C:\Apps");
        assert!(desktop_spotify(r"C:\Apps\Spotify\SPOTIFY.EXE", root));
        for other in [
            r"C:\Other\Spotify\Spotify.exe",
            r"C:\Apps\Spotify\SpotifyHelper.exe",
            r"C:\Apps\Spotify.exe",
            r"C:\Apps\Spotify\Spotify.exe.tmp",
        ] {
            assert!(!desktop_spotify(other, root));
        }
        assert!(!desktop_spotify(
            r"\\server\apps\Spotify\Spotify.exe",
            Path::new(r"\\server\apps")
        ));
    }
}
