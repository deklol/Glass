//! Local selections only. The host calls the dialog and player on its WinRT STA.

use crate::sources::{LocalCover, Media, Track, Transport, Volume};
use std::{
    cell::Cell,
    ffi::OsString,
    fs::{self, File},
    io::Read,
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, PathBuf, Prefix},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use windows::{
    Foundation::TypedEventHandler,
    Media::{
        Core::MediaSource,
        Playback::{
            MediaPlaybackItem, MediaPlaybackList, MediaPlaybackSession, MediaPlaybackState,
            MediaPlayer,
        },
    },
    Storage::{FileAccessMode, Streams::IRandomAccessStream},
    Win32::{
        Foundation::{E_INVALIDARG, E_POINTER, ERROR_CANCELLED},
        Storage::FileSystem::{
            FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
            FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, GetDriveTypeW,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
            WinRT::CreateRandomAccessStreamOnFile,
            WindowsProgramming::{DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE},
        },
        UI::{
            Input::KeyboardAndMouse::GetActiveWindow,
            Shell::{
                Common::COMDLG_FILTERSPEC, FOS_ALLOWMULTISELECT, FOS_DONTADDTORECENT,
                FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_NODEREFERENCELINKS,
                FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog,
                SIGDN_FILESYSPATH,
            },
        },
    },
    core::{Error, HRESULT, HSTRING, PCWSTR, Result as WinResult, w},
};

const AUDIO_LIMIT: usize = 16;
const AUDIO_COUNT: &str = "Choose between 1 and 16 local audio files.";

#[derive(Clone, Copy)]
pub enum FileKind {
    Layout,
    Pill,
    Edition,
    Picture,
    Audio,
    App,
}

impl FileKind {
    fn filter(self) -> (PCWSTR, &'static str) {
        match self {
            Self::Layout => (w!("Glass layout"), "*.glasslayout"),
            Self::Pill => (w!("Glass pill template"), "*.json"),
            Self::Edition => (
                w!("News edition or RSS / Atom feed"),
                "*.json;*.xml;*.rss;*.atom",
            ),
            Self::Picture => (w!("Picture"), "*.png;*.jpg;*.jpeg;*.webp"),
            Self::Audio => (w!("Audio"), "*.mp3;*.wav;*.flac;*.aac;*.m4a"),
            Self::App => (w!("Application or shortcut"), "*.exe;*.lnk"),
        }
    }

    fn accepts(self, path: &Path) -> bool {
        path.extension().is_some_and(|ext| {
            self.filter()
                .1
                .split(';')
                .any(|pat| ext.eq_ignore_ascii_case(&pat[2..]))
        })
    }
}

pub fn choose(kind: FileKind) -> Result<Option<PathBuf>, String> {
    let Some(path) = dialog(Some(kind), false).map_err(|e| e.to_string())?.pop() else {
        return Ok(None);
    };
    validate(&path, kind)?;
    Ok(Some(path))
}

fn swap_red_blue(rgb: u32) -> u32 {
    (rgb & 0xff) << 16 | (rgb & 0xff00) | (rgb >> 16 & 0xff)
}

pub fn pick_color(rgb: u32) -> Result<Option<u32>, String> {
    use windows::Win32::{Foundation::COLORREF, UI::Controls::Dialogs::*};
    let mut colors = [COLORREF(0xffffff); 16];
    // SAFETY: The modal dialog borrows the current thread's window and palette
    // until it returns. Cancel never changes the caller's colour.
    unsafe {
        let mut picker = CHOOSECOLORW {
            lStructSize: size_of::<CHOOSECOLORW>() as u32,
            hwndOwner: GetActiveWindow(),
            lpCustColors: colors.as_mut_ptr(),
            rgbResult: COLORREF(swap_red_blue(rgb)),
            Flags: CC_RGBINIT | CC_FULLOPEN,
            ..Default::default()
        };
        if ChooseColorW(&mut picker).as_bool() {
            Ok(Some(swap_red_blue(picker.rgbResult.0)))
        } else if CommDlgExtendedError().0 == 0 {
            Ok(None)
        } else {
            Err("Colour picker unavailable".into())
        }
    }
}

#[test]
fn accent_dialog_round_trips_rgb() {
    assert_eq!(swap_red_blue(0x0174ec), 0xec7401);
    assert_eq!(swap_red_blue(swap_red_blue(0xb22222)), 0xb22222);
}

/// An empty list is cancellation. Only the explicitly selected files are opened.
pub fn choose_audio() -> Result<Vec<PathBuf>, String> {
    dialog(Some(FileKind::Audio), true).map_err(|e| e.to_string())
}

pub fn choose_layout_folder() -> Result<Option<PathBuf>, String> {
    let folder = dialog(None, false).map_err(|e| e.to_string())?.pop();
    if let Some(path) = &folder {
        local_directory(path)?;
    }
    Ok(folder)
}

fn dialog(kind: Option<FileKind>, multiple: bool) -> WinResult<Vec<PathBuf>> {
    // SAFETY: The caller owns the UI apartment. Both filter strings outlive
    // the dialog. The returned shell path is copied and freed exactly once.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let mut options = dialog.GetOptions()?
            | FOS_FORCEFILESYSTEM
            | FOS_PATHMUSTEXIST
            | FOS_NODEREFERENCELINKS
            | FOS_NOCHANGEDIR
            | FOS_DONTADDTORECENT;
        let spec;
        if let Some(kind) = kind {
            let (name, pattern) = kind.filter();
            spec = HSTRING::from(pattern);
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: name,
                pszSpec: PCWSTR(spec.as_ptr()),
            }])?;
            options |= FOS_FILEMUSTEXIST;
        } else {
            options |= FOS_PICKFOLDERS;
            dialog.SetTitle(w!("Choose a folder for your Glass layout"))?;
        }
        if multiple {
            options |= FOS_ALLOWMULTISELECT;
            dialog.SetTitle(w!("Select up to 16 local audio files"))?;
        }
        dialog.SetOptions(options)?;
        let owner = GetActiveWindow();
        if let Err(e) = dialog.Show((!owner.is_invalid()).then_some(owner)) {
            return if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                Ok(Vec::new())
            } else {
                Err(e)
            };
        }
        let results = dialog.GetResults()?;
        let count = results.GetCount()?;
        if count as usize > AUDIO_LIMIT || (!multiple && count != 1) {
            return Err(Error::new(E_INVALIDARG, AUDIO_COUNT));
        }
        let mut paths = Vec::with_capacity(count as usize);
        for i in 0..count {
            let raw = results.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            if raw.is_null() {
                return Err(E_POINTER.into());
            }
            let path = OsString::from_wide(raw.as_wide());
            CoTaskMemFree(Some(raw.0.cast()));
            paths.push(PathBuf::from(path));
        }
        Ok(paths)
    }
}

pub(crate) fn drive(path: &Path) -> Option<u8> {
    let mut parts = path.components();
    let Component::Prefix(prefix) = parts.next()? else {
        return None;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return None;
    };
    if parts.next()? != Component::RootDir {
        return None;
    }
    for part in parts {
        let Component::Normal(name) = part else {
            return None;
        };
        let name = name.to_str()?;
        if name.contains([':', '\0']) || name.ends_with([' ', '.']) || reserved_device(name) {
            return None;
        }
    }
    Some(letter)
}

fn reserved_device(name: &str) -> bool {
    let base = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        base.as_str(),
        "NUL" | "CON" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
    ) || matches!(
        base.strip_prefix("COM")
            .or_else(|| base.strip_prefix("LPT")),
        Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
    )
}

const SKIP: u32 = FILE_ATTRIBUTE_DEVICE.0
    | FILE_ATTRIBUTE_OFFLINE.0
    | FILE_ATTRIBUTE_REPARSE_POINT.0
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
    | FILE_ATTRIBUTE_RECALL_ON_OPEN.0;

fn validate(path: &Path, kind: FileKind) -> Result<(), String> {
    if !kind.accepts(path) {
        return Err("The selected file type is not supported.".into());
    }
    check_path(path, true)
}

/// Validate from the drive down before enumerating a trial or comparison folder.
pub fn local_directory(path: &Path) -> Result<(), String> {
    check_path(path, false)
}

pub(crate) fn check_path(path: &Path, file: bool) -> Result<(), String> {
    let local = "Choose a regular file or directory on a local drive.";
    let letter = drive(path).ok_or(local)?;
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: Pass a live, NUL-terminated drive root. Exclude mapped shares
    // and unknown devices before inspecting any directory entries.
    let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
    if !matches!(
        kind,
        DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_CDROM | DRIVE_RAMDISK
    ) {
        return Err(local.into());
    }
    let mut current = PathBuf::new();
    for part in path.components() {
        current.push(part);
        if !matches!(part, Component::Normal(_)) {
            continue;
        }
        let data = fs::symlink_metadata(&current).map_err(|e| e.to_string())?;
        let expected = if file && current == path {
            data.is_file()
        } else {
            data.is_dir()
        };
        if data.file_attributes() & SKIP != 0 || !expected {
            return Err(local.into());
        }
    }
    Ok(())
}

pub fn open_file(path: &Path, kind: FileKind) -> Result<(File, u64), String> {
    if !kind.accepts(path) {
        return Err("The selected file type is not supported.".into());
    }
    open_local_file(path)
}

/// Read an app-owned data file without following links or hydrating cloud files.
pub fn open_local_file(path: &Path) -> Result<(File, u64), String> {
    check_path(path, true)?;
    let file = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .map_err(|e| e.to_string())?;
    let data = file.metadata().map_err(|e| e.to_string())?;
    if !data.is_file() || data.file_attributes() & SKIP != 0 || data.len() == 0 {
        return Err("The file must be local, available and nonempty.".into());
    }
    Ok((file, data.len()))
}

/// Use the same checked handle for the size test and the bounded feed read.
pub fn edition(path: &Path) -> Result<(File, u64), String> {
    open_file(path, FileKind::Edition)
}

fn picture_header(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

/// Collect directly into the final shared slice. Callers bound the length
/// before allocation and fill it while the reference is unique.
pub fn image_buffer(len: usize) -> Arc<[u8]> {
    std::iter::repeat_n(0, len).collect()
}

/// The decoder must also bound decoded dimensions and allocation size.
pub fn picture(path: &Path) -> Result<Arc<[u8]>, String> {
    let (mut file, len) = open_file(path, FileKind::Picture)?;
    if len > 4 * 1024 * 1024 {
        return Err("Choose a picture no larger than 4 MiB.".into());
    }
    let mut bytes = image_buffer(len as usize);
    file.read_exact(Arc::get_mut(&mut bytes).expect("new image buffer"))
        .map_err(|e| e.to_string())?;
    if !picture_header(&bytes) {
        return Err("Choose a JPEG, PNG or WebP picture.".into());
    }
    Ok(bytes)
}

/// Worker-only preview validation. Never keep a decoder or apartment open
/// after returning a public image to the caller.
pub fn readable_picture(bytes: &[u8]) -> bool {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
    if bytes.len() > 4 * 1024 * 1024
        || !(picture_header(bytes) || bytes.get(4..12) == Some(b"ftypavif"))
    {
        return false;
    }
    // SAFETY: Data and wallpaper workers have no UI objects. Every successful
    // initialisation, including S_FALSE, is balanced on the same thread.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return false;
    }
    let valid = crate::drawing::validate_picture(bytes).is_ok();
    // SAFETY: All local WIC objects were released before leaving validate_picture.
    unsafe { CoUninitialize() };
    valid
}

// Base64 fits a single 64 KiB settings string at this size.
pub const START_PICTURE_LIMIT: usize = 48 * 1024;

/// Validate a saved Start picture in the already initialised UI apartment.
pub fn valid_icon_picture(bytes: &[u8]) -> bool {
    bytes.len() <= START_PICTURE_LIMIT
        && picture_header(bytes)
        && crate::drawing::validate_picture(bytes).is_ok()
}

pub fn checked_picture(path: &Path) -> Result<Arc<[u8]>, String> {
    let bytes = picture(path)?;
    crate::drawing::validate_picture(&bytes)
        .map_err(|_| "Windows could not decode that picture within the image limits.")?;
    Ok(bytes)
}

fn audio_type(header: &[u8]) -> Option<&'static str> {
    match header {
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'A',
            b'V',
            b'E',
            ..,
        ] => Some("audio/wav"),
        [b'f', b'L', b'a', b'C', ..] => Some("audio/flac"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("audio/mp4"),
        [0xff, b, ..] if b & 0xf6 == 0xf0 => Some("audio/aac"),
        [0xff, b, ..] if b & 0xe0 == 0xe0 => Some("audio/mpeg"),
        [b'I', b'D', b'3', ..] => Some("audio/mpeg"),
        _ => None,
    }
}

struct Playback {
    player: MediaPlayer,
    list: MediaPlaybackList,
    titles: Vec<String>,
    cover: LocalCover,
    displayed: Option<u32>,
    before_mute: Cell<Option<u8>>,
    failed: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
    failure_token: i64,
    item_token: i64,
    end_token: i64,
}

impl Playback {
    fn prepare(paths: &[PathBuf]) -> WinResult<Self> {
        let list = MediaPlaybackList::new()?;
        let items = list.Items()?;
        let mut titles = Vec::with_capacity(paths.len());
        for path in paths {
            let (mut file, _) = open_file(path, FileKind::Audio)
                .map_err(|message| Error::new(E_INVALIDARG, message))?;
            let mut header = [0; 12];
            let mime = file
                .read_exact(&mut header)
                .ok()
                .and_then(|_| audio_type(&header))
                .ok_or_else(|| Error::new(E_INVALIDARG, "Unsupported local audio format."))?;
            let name = HSTRING::from(path.as_os_str());
            // SAFETY: Keep the checked, deny-write file open until the local
            // stream exists. Windows receives no URI, directory or playlist.
            let stream: IRandomAccessStream =
                unsafe { CreateRandomAccessStreamOnFile(&name, FileAccessMode::Read.0 as u32)? };
            let source = MediaSource::CreateFromStream(&stream, &HSTRING::from(mime))?;
            items.Append(&MediaPlaybackItem::Create(&source)?)?;
            titles.push(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        // The native list advances during minimisation, independent of UI ticks.
        list.SetAutoRepeatEnabled(paths.len() > 1)?;
        let player = MediaPlayer::new()?;
        player.SetAutoPlay(false)?;
        player.CommandManager()?.SetIsEnabled(false)?;
        let failed = Arc::new(AtomicBool::new(false));
        let flag = failed.clone();
        let failure_token = player.MediaFailed(&TypedEventHandler::new(move |_, _| {
            flag.store(true, Ordering::Release);
            Ok(())
        }))?;
        let flag = failed.clone();
        let item_token = list.ItemFailed(&TypedEventHandler::new(move |_, _| {
            flag.store(true, Ordering::Release);
            Ok(())
        }))?;
        let ended = Arc::new(AtomicBool::new(false));
        let flag = ended.clone();
        let single = paths.len() == 1;
        let end_token = player.MediaEnded(&TypedEventHandler::new(move |_, _| {
            if single {
                flag.store(true, Ordering::Release);
            }
            Ok(())
        }))?;
        let playback = Self {
            player,
            list,
            titles,
            cover: LocalCover::default(),
            displayed: None,
            before_mute: Cell::new(None),
            failed,
            ended,
            failure_token,
            item_token,
            end_token,
        };
        playback.player.SetSource(&playback.list)?;
        Ok(playback)
    }

    fn index(&self) -> Option<u32> {
        if self.failed.load(Ordering::Acquire) {
            return None;
        }
        if self.ended.load(Ordering::Acquire) {
            return Some(self.titles.len() as u32 - 1);
        }
        let index = self.list.CurrentItemIndex().ok()?;
        (index < self.titles.len() as u32).then_some(index)
    }

    fn session(&self) -> Option<MediaPlaybackSession> {
        if self.failed.load(Ordering::Acquire) {
            return None;
        }
        self.player.PlaybackSession().ok()
    }
}

fn progress(session: &MediaPlaybackSession, state: MediaPlaybackState) -> (u32, u32, bool) {
    let duration = session
        .NaturalDuration()
        .map_or(0, |value| Track::seconds(value.Duration));
    let position = session
        .Position()
        .map_or(0, |value| Track::seconds(value.Duration))
        .min(duration);
    let available = duration > 0
        && matches!(
            state,
            MediaPlaybackState::Playing | MediaPlaybackState::Paused
        )
        && session.CanSeek().unwrap_or(false);
    (position, duration, available)
}

impl Drop for Playback {
    fn drop(&mut self) {
        let _ = self.player.RemoveMediaFailed(self.failure_token);
        let _ = self.player.RemoveMediaEnded(self.end_token);
        let _ = self.list.RemoveItemFailed(self.item_token);
        let _ = self.player.Pause();
        let _ = self.player.Close();
        if let Ok(items) = self.list.Items() {
            for i in 0..self.titles.len() {
                if let Ok(source) = items.GetAt(i as u32).and_then(|item| item.Source()) {
                    let _ = source.Close();
                }
            }
        }
    }
}

fn neighbour(count: u32, current: u32, command: Transport) -> Option<u32> {
    if count <= 1 || current >= count {
        return None;
    }
    match command {
        Transport::Previous => Some(if current == 0 { count - 1 } else { current - 1 }),
        Transport::Next => Some((current + 1) % count),
        Transport::Toggle => None,
    }
}

fn label(raw: Option<HSTRING>, fallback: &str) -> String {
    let text = raw.map(|value| value.to_string_lossy()).unwrap_or_default();
    let text = text.trim();
    let name = if text.is_empty() { fallback } else { text };
    name.chars().filter(|c| !c.is_control()).take(128).collect()
}

// An explicit click on the local silent glyph should restore audible playback.
// This fallback never applies to any Windows session or the system endpoint.
fn local_mute(level: Volume, saved: Option<u8>) -> Volume {
    if level.percent == 0 {
        Volume {
            percent: saved.unwrap_or(65),
            muted: false,
        }
    } else {
        Volume {
            muted: !level.muted,
            ..level
        }
    }
}

#[derive(Default)]
pub struct LocalPlayer(Option<Playback>);

impl LocalPlayer {
    /// Success starts loading. Windows may still reject an unsupported codec.
    pub fn open_queue(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        if !(1..=AUDIO_LIMIT).contains(&paths.len()) {
            return Err(AUDIO_COUNT.into());
        }
        let playback = Playback::prepare(paths).map_err(|e| e.to_string())?;
        let volume = self.volume().unwrap_or(Volume {
            percent: 76,
            muted: false,
        });
        playback
            .player
            .SetIsMuted(volume.muted)
            .map_err(|e| e.to_string())?;
        playback
            .player
            .SetVolume(f64::from(volume.percent) / 100.)
            .map_err(|e| e.to_string())?;
        playback.player.Play().map_err(|e| e.to_string())?;
        if playback.failed.load(Ordering::Acquire) {
            return Err("The selected audio could not start.".into());
        }
        // Replace the previous player only after the new request succeeds.
        self.0 = Some(playback);
        Ok(())
    }

    pub fn stop(&mut self) {
        self.0 = None;
    }

    /// Keep local controls isolated until stop, even if a decoder fails.
    pub fn active(&self) -> bool {
        self.0.is_some()
    }

    pub fn failed(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|p| p.failed.load(Ordering::Acquire))
    }

    pub fn control(&mut self, command: Transport) -> bool {
        let Some(local) = &self.0 else { return false };
        let Some(index) = local.index().filter(|i| Some(*i) == local.displayed) else {
            return false;
        };
        if command != Transport::Toggle || local.ended.load(Ordering::Acquire) {
            let target = if command == Transport::Toggle {
                0
            } else if let Some(next) = neighbour(local.titles.len() as u32, index, command) {
                next
            } else {
                return false;
            };
            if local.list.MoveTo(target).is_err() {
                return false;
            }
            local.ended.store(false, Ordering::Release);
            return local.player.Play().is_ok();
        }
        match local
            .session()
            .and_then(|session| session.PlaybackState().ok())
        {
            Some(MediaPlaybackState::Playing) => local.player.Pause().is_ok(),
            Some(MediaPlaybackState::Paused) => local.player.Play().is_ok(),
            _ => false,
        }
    }

    pub fn pause(&self) -> bool {
        self.0
            .as_ref()
            .is_none_or(|audio| audio.player.Pause().is_ok())
    }

    pub fn seek(&self, seconds: u32) -> bool {
        let Some(local) = &self.0 else { return false };
        let Some(session) = local.session() else {
            return false;
        };
        let Ok(state) = session.PlaybackState() else {
            return false;
        };
        let (_, duration, available) = progress(&session, state);
        available
            && seconds <= duration
            && !local.ended.load(Ordering::Acquire)
            && local
                .index()
                .is_some_and(|index| Some(index) == local.displayed)
            && session
                .SetPosition(std::time::Duration::from_secs(seconds.into()).into())
                .is_ok()
    }

    pub fn current(&mut self, media: &Media) -> Option<Track> {
        let local = self.0.as_mut()?;
        local.displayed = None;
        let index = local.index()?;
        let filename = local.titles.get(index as usize)?;
        let session = local.session()?;
        let state = session.PlaybackState().ok()?;
        let (position, duration, can_seek) = progress(&session, state);
        let properties = local
            .list
            .CurrentItem()
            .and_then(|item| item.GetDisplayProperties())
            .ok();
        let metadata = properties.as_ref().and_then(|p| p.MusicProperties().ok());
        let multiple = local.titles.len() > 1;
        let ended = local.ended.load(Ordering::Acquire);
        if local.index() != Some(index) {
            return None;
        }
        let cover = local
            .cover
            .current(index, media, || properties.as_ref()?.Thumbnail().ok());
        local.displayed = Some(index);
        Some(Track {
            title: label(metadata.as_ref().and_then(|p| p.Title().ok()), filename),
            artist: label(metadata.and_then(|p| p.Artist().ok()), "Local audio"),
            source: "Glass".into(),
            playing: !ended && state == MediaPlaybackState::Playing,
            position: if ended { duration } else { position },
            duration,
            can_seek: can_seek && !ended,
            tint: cover.as_ref().map(|entry| entry.1),
            artwork: cover.map(|entry| entry.0),
            can_previous: multiple,
            can_toggle: ended
                || matches!(
                    state,
                    MediaPlaybackState::Playing | MediaPlaybackState::Paused
                ),
            can_next: multiple,
        })
    }

    pub fn volume(&self) -> Option<Volume> {
        let player = &self.0.as_ref()?.player;
        Some(Volume {
            percent: (player.Volume().ok()? * 100.0).round() as u8,
            muted: player.IsMuted().ok()?,
        })
    }

    pub fn set_volume(&self, percent: u8) -> bool {
        percent <= 100
            && self
                .0
                .as_ref()
                .is_some_and(|p| p.player.SetVolume(f64::from(percent) / 100.0).is_ok())
    }

    pub fn toggle_mute(&self) -> bool {
        let (Some(local), Some(level)) = (&self.0, self.volume()) else {
            return false;
        };
        let next = local_mute(level, local.before_mute.get());
        if next.percent != level.percent && !self.set_volume(next.percent) {
            return false;
        }
        if next.muted != level.muted && local.player.SetIsMuted(next.muted).is_err() {
            return false;
        }
        if next.muted {
            local.before_mute.set(Some(level.percent));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_silence_restores_only_on_an_explicit_speaker_action() {
        let silent = Volume {
            percent: 0,
            muted: false,
        };
        assert_eq!(local_mute(silent, None).percent, 65);
        let quiet = local_mute(silent, Some(15));
        assert_eq!(quiet.percent, 15);
        assert!(!quiet.muted);
        let muted = local_mute(quiet, None);
        assert!(muted.muted);
        assert_eq!(local_mute(muted, None), quiet);
    }

    #[test]
    fn queue_wraps_in_both_directions_and_rejects_stale_indices() {
        assert_eq!(neighbour(3, 0, Transport::Previous), Some(2));
        assert_eq!(neighbour(3, 2, Transport::Next), Some(0));
        assert_eq!(neighbour(3, 1, Transport::Next), Some(2));
        assert_eq!(neighbour(3, 0, Transport::Toggle), None);
        for (count, index) in [(0, 0), (1, 0), (3, 3), (3, u32::MAX)] {
            assert_eq!(neighbour(count, index, Transport::Next), None);
        }
        let mut local = LocalPlayer::default();
        assert!(local.open_queue(&[]).is_err());
        assert!(
            local
                .open_queue(&vec![PathBuf::new(); AUDIO_LIMIT + 1])
                .is_err()
        );
        assert!(!local.active());
    }

    #[test]
    fn path_validation_excludes_remote_device_relative_and_stream_names() {
        assert_eq!(drive(Path::new(r"C:\Media\album.mp3")), Some(b'C'));
        for path in [
            r"\\share\folder\song.mp3",
            r"\\?\C:\song.mp3",
            r"C:song.mp3",
            r"C:\..\song.mp3",
            r"C:\song.mp3:other",
            r"C:\NUL.mp3",
            r"C:\com1.wav",
            r"relative.mp3",
        ] {
            assert_eq!(drive(Path::new(path)), None);
        }
    }

    #[test]
    fn image_and_audio_checks_reject_disguised_text_and_foreign_formats() {
        assert!(!picture_header(b"RIFF0000WAVE"));
        assert!(picture_header(b"RIFF0000WEBP"));
        assert_eq!(audio_type(b"RIFF0000WAVE"), Some("audio/wav"));
        assert_eq!(audio_type(b"#EXTM3U\n"), None);
        assert!(FileKind::Audio.accepts(Path::new("Track.MP3")));
        assert!(!FileKind::Audio.accepts(Path::new("List.m3u")));
    }
}
