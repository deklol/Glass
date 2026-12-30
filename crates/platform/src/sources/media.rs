//! The UI only sees snapshots and queues commands. All Windows media and
//! audio objects stay in a single worker apartment.

use super::audio::{
    Audio, Change, GlowLevels, Mixer, MixerRow, PeakMeter, PlaybackProcess, Volume,
};
use std::{
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackInfo as PlaybackInfo,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Storage::Streams::{
        DataReader, IRandomAccessStreamWithContentType, RandomAccessStreamReference,
    },
    Win32::{
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
            WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
            WICDecodeMetadataCacheOnDemand,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            SystemInformation::GetSystemTimeAsFileTime,
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
    },
    core::{Result, RuntimeType},
};
use windows_future::{AsyncOperationCompletedHandler, IAsyncOperation};

#[derive(Clone, Debug)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub source: String,
    pub playing: bool,
    pub position: u32,
    pub duration: u32,
    pub can_seek: bool,
    pub artwork: Option<Arc<[u8]>>,
    /// Unmixed sRGB cover colour, packed as 0xRRGGBB.
    pub tint: Option<u32>,
    pub can_previous: bool,
    pub can_toggle: bool,
    pub can_next: bool,
}

const SECOND: i64 = 10_000_000;

impl Track {
    fn discord_audio() -> Self {
        Self {
            title: "Discord".into(),
            artist: "App audio".into(),
            source: "Discord".into(),
            playing: false,
            position: 0,
            duration: 0,
            can_seek: false,
            artwork: None,
            tint: None,
            can_previous: false,
            can_toggle: false,
            can_next: false,
        }
    }

    pub fn volume_only(&self) -> bool {
        self.source == "Discord" && !self.can_previous && !self.can_toggle && !self.can_next
    }

    /// WinRT TimeSpan ticks are 100 ns. Reject negative or indefinite spans.
    pub(crate) fn seconds(ticks: i64) -> u32 {
        u32::try_from(ticks / SECOND).unwrap_or_default()
    }
}

#[derive(Clone, Copy)]
struct Timeline {
    start: i64,
    end: i64,
    position: i64,
    updated: i64,
    rate: f64,
    seek: Option<(i64, i64)>,
}

impl Timeline {
    fn read(session: &Session, info: &PlaybackInfo) -> Option<Self> {
        let timeline = session.GetTimelineProperties().ok()?;
        let start = timeline.StartTime().ok()?.Duration;
        let end = timeline.EndTime().ok()?.Duration;
        let status = info.PlaybackStatus().ok()?;
        let rate = if status == Status::Playing {
            info.PlaybackRate()
                .and_then(|speed| speed.Value())
                .unwrap_or(1.)
        } else {
            0.
        };
        let seek = if matches!(status, Status::Playing | Status::Paused)
            && info
                .Controls()
                .and_then(|c| c.IsPlaybackPositionEnabled())
                .unwrap_or(false)
            && let (Ok(min), Ok(max)) = (timeline.MinSeekTime(), timeline.MaxSeekTime())
            && min.Duration < max.Duration
        {
            Some((min.Duration, max.Duration))
        } else {
            None
        };
        Some(Self {
            start,
            end,
            position: timeline.Position().ok()?.Duration,
            updated: timeline
                .LastUpdatedTime()
                .map_or(0, |time| time.UniversalTime),
            rate,
            seek,
        })
    }

    fn duration(self) -> u32 {
        Track::seconds(self.end.saturating_sub(self.start))
    }

    fn elapsed(self, now: i64) -> u32 {
        let age = if self.updated > 0 && now > self.updated && self.rate.is_finite() {
            ((now - self.updated) as f64 * self.rate) as i64
        } else {
            0
        };
        let ticks = self.position.saturating_add(age).saturating_sub(self.start);
        let limit = self.duration();
        Track::seconds(ticks.clamp(0, i64::from(limit) * SECOND))
    }

    fn target(self, seconds: u32) -> Option<i64> {
        let (min, max) = self.seek?;
        let ticks = self.start.checked_add(i64::from(seconds) * SECOND)?;
        (self.duration() > 0 && ticks <= self.end && (min..=max).contains(&ticks)).then_some(ticks)
    }

    fn can_seek(self) -> bool {
        let Some((min, max)) = self.seek else {
            return false;
        };
        self.duration() > 0 && self.start.max(min) < self.end.min(max)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Previous,
    Toggle,
    Next,
}

#[derive(Default)]
struct Snapshot {
    spotify_only: bool,
    updated: Option<Instant>,
    generation: u64,
    route: u64,
    track: Option<Track>,
    capture: Option<Arc<PlaybackProcess>>,
    timeline: Option<Timeline>,
    system: Option<Volume>,
    player: Option<Volume>,
    mixer: Option<Arc<[MixerRow]>>,
    edits: Vec<Edit>,
    peak: Peak,
}

// Slightly below the 34 ms UI cadence to tolerate timer jitter.
const PEAK_PERIOD: Duration = Duration::from_millis(32);

// A publisher can briefly withdraw its session while replacing the track.
// Keep only the face during that gap. Never defer a new player or a mode change.
const TRACK_GAP: Duration = Duration::from_millis(200);

#[derive(Default)]
struct TrackGap(Option<Instant>);

impl TrackGap {
    fn hold(&mut self, old: &Snapshot, new: &Snapshot, observing: bool, now: Instant) -> bool {
        if observing
            && old.spotify_only == new.spotify_only
            && new.track.is_none()
            && old.track.as_ref().is_some_and(|t| t.playing)
            && now < *self.0.get_or_insert(now + TRACK_GAP)
        {
            return true;
        }
        self.0 = None;
        false
    }

    fn receive(&self, requests: &Receiver<Request>) -> Option<Request> {
        let Some(end) = self.0 else {
            return requests.recv().ok();
        };
        // Only arm a timeout during the gap. The worker otherwise sleeps.
        match requests.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(request) => Some(request),
            Err(RecvTimeoutError::Timeout) => Some(Request::Refresh),
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Peak {
    requested: Option<Instant>,
    pending: bool,
    levels: Option<GlowLevels>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Channel {
    Master,
    Player,
    App(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Master(u64),
    Player(u64, u64),
    App(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Edit {
    target: Target,
    change: Change,
}

impl Snapshot {
    // Never send a command addressed to the previous item while a metadata
    // notification or a failed Windows read leaves the current item uncertain.
    fn keep_display(&mut self, previous: &mut Self) {
        self.timeline = None;
        if self.spotify_only == previous.spotify_only
            && let Some(mut track) = previous.track.take()
        {
            track.can_toggle = false;
            track.can_previous = false;
            track.can_next = false;
            track.can_seek = false;
            self.track = Some(track);
            self.generation = previous.generation;
        }
    }

    fn apply(&mut self, edit: Edit) -> bool {
        let volume = match edit.target {
            Target::Master(route) if route == self.route => self.system.as_mut(),
            Target::Player(id, route) if id == self.generation && route == self.route => {
                self.player.as_mut()
            }
            Target::App(id) => self
                .mixer
                .as_mut()
                .and_then(|rows| Arc::make_mut(rows).iter_mut().find(|row| row.id == id))
                .map(|row| &mut row.volume),
            _ => None,
        };
        let Some(volume) = volume else { return false };
        match edit.change {
            Change::Level(level) if level <= 100 => volume.percent = level,
            Change::Level(_) => return false,
            Change::Mute(muted) => volume.muted = muted,
        }
        true
    }

    // Slider events can outpace Core Audio. Retain just the latest level and
    // mute intent for each exact target and keep the UI responsive meanwhile.
    fn enqueue(&mut self, edit: Edit) -> bool {
        let prior = self.edits.iter().position(|e| {
            e.target == edit.target
                && std::mem::discriminant(&e.change) == std::mem::discriminant(&edit.change)
        });
        if (prior.is_none() && self.edits.len() >= 32) || !self.apply(edit) {
            return false;
        }
        match prior {
            Some(index) => self.edits[index] = edit,
            None => self.edits.push(edit),
        }
        true
    }
}

enum Request {
    Refresh,
    Peak(Instant, bool),
    CloseApp(u64, u64, Instant),
    Control(u64, Transport, Instant),
    Seek(u64, u32, Instant),
    Cover(RandomAccessStreamReference, Weak<OnceLock<Cover>>),
}

type Cover = (Arc<[u8]>, u32);

/// Keep one result per current item, including a pending or failed decode.
/// The worker only holds a weak reference, so a late result cannot replace
/// the artwork of another item, even after a new queue starts at index zero.
#[derive(Default)]
pub(crate) struct LocalCover {
    index: u32,
    slot: Option<Arc<OnceLock<Cover>>>,
}

impl LocalCover {
    pub(crate) fn current(
        &mut self,
        index: u32,
        media: &Media,
        thumbnail: impl FnOnce() -> Option<RandomAccessStreamReference>,
    ) -> Option<Cover> {
        if self.index != index {
            self.index = index;
            self.slot = None;
        }
        if self.slot.is_none() {
            let reference = thumbnail()?;
            let slot = Arc::new(OnceLock::new());
            media
                .queue
                .send
                .try_send(Request::Cover(reference, Arc::downgrade(&slot)))
                .ok()?;
            self.slot = Some(slot);
        }
        self.slot.as_ref()?.get().cloned()
    }
}

struct Queue {
    send: SyncSender<Request>,
    pending: AtomicBool,
    observe_player: AtomicBool,
    player_changed: AtomicBool,
    spotify_only: AtomicBool,
    failed: AtomicBool,
    // Odd while open. A close/reopen between worker passes must invalidate
    // queued edits and old IDs even when the worker never observed the close.
    mixer_session: AtomicU64,
    mixer_changed: AtomicBool,
}

impl Queue {
    fn new(send: SyncSender<Request>) -> Self {
        Self {
            send,
            pending: AtomicBool::new(false),
            observe_player: AtomicBool::new(true),
            player_changed: AtomicBool::new(false),
            spotify_only: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            mixer_session: AtomicU64::new(0),
            mixer_changed: AtomicBool::new(false),
        }
    }

    fn refresh(&self) {
        if !self.pending.swap(true, Ordering::AcqRel)
            && self.send.try_send(Request::Refresh).is_err()
        {
            self.pending.store(false, Ordering::Release);
        }
    }

    fn publish(&self, previous: &mut Snapshot, next: Snapshot) {
        let changed = previous.spotify_only != next.spotify_only
            || match (&previous.track, &next.track) {
                (None, None) => false,
                (Some(old), Some(new)) => {
                    previous.generation != next.generation
                        || previous.route != next.route
                        || old.source != new.source
                        || old.playing != new.playing
                        || old.can_toggle != new.can_toggle
                        || old.can_seek != new.can_seek
                        || old.can_previous != new.can_previous
                        || old.can_next != new.can_next
                        || previous.capture.as_ref().map(|p| p.pid)
                            != next.capture.as_ref().map(|p| p.pid)
                }
                _ => true,
            };
        *previous = next;
        if changed {
            self.player_changed.store(true, Ordering::Release);
        }
    }
}

pub struct Media {
    queue: Arc<Queue>,
    snapshot: Arc<Mutex<Snapshot>>,
    // Retain the exact player and route shown when a gesture started. The
    // worker can discover another default device before the next UI refresh.
    displayed: Option<(u64, u64)>,
    capture: Option<Arc<PlaybackProcess>>,
}

impl Default for Media {
    fn default() -> Self {
        let (send, receive) = sync_channel(8);
        let queue = Arc::new(Queue::new(send));
        let snapshot = Arc::new(Mutex::new(Snapshot::default()));
        let updates = Arc::clone(&snapshot);
        let weak = Arc::downgrade(&queue);
        // A failed spawn drops the receiver. All commands then report unavailable.
        let _ = thread::Builder::new()
            .name("Glass media".into())
            .spawn(move || {
                // SAFETY: This is a new dedicated MTA. run drops every COM object
                // before the matching uninitialisation on this same thread.
                if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
                    run(receive, weak, &updates);
                    // SAFETY: Paired with this worker's successful RoInitialize.
                    unsafe { RoUninitialize() };
                }
            });
        Self {
            queue,
            snapshot,
            displayed: None,
            capture: None,
        }
    }
}

impl Media {
    /// A disconnected queue can exercise the UI without opening a media session.
    #[cfg(feature = "offscreen-fixtures")]
    pub fn disconnected() -> Self {
        Self {
            queue: Arc::new(Queue::new(sync_channel(1).0)),
            snapshot: Arc::default(),
            displayed: None,
            capture: None,
        }
    }

    /// Player metadata and artwork have a shorter lifetime than the system mixer.
    pub fn observe_player(&mut self, needed: bool) -> bool {
        if self.queue.observe_player.swap(needed, Ordering::AcqRel) == needed {
            return false;
        }
        self.displayed = None;
        self.capture = None;
        self.queue.refresh();
        true
    }

    pub fn spotify_only(&self) -> bool {
        self.queue.spotify_only.load(Ordering::Acquire)
    }

    pub fn select_spotify(&mut self, only: bool) {
        if self.queue.spotify_only.swap(only, Ordering::AcqRel) != only {
            self.displayed = None;
            self.capture = None;
            self.queue.refresh();
        }
    }

    pub fn take_failure(&self) -> bool {
        self.queue.failed.swap(false, Ordering::AcqRel)
    }

    /// Remains set while a gesture or local playback defers the next current().
    pub fn player_changed(&self) -> bool {
        self.queue.player_changed.load(Ordering::Acquire)
    }

    fn read(&self) -> Option<std::sync::MutexGuard<'_, Snapshot>> {
        let snapshot = self.snapshot.lock().ok()?;
        if snapshot
            .updated
            .is_none_or(|time| time.elapsed() >= Duration::from_secs(1))
        {
            self.queue.refresh();
        }
        Some(snapshot)
    }

    /// Request an update if due and return the last completed observation.
    pub fn current(&mut self) -> Option<Track> {
        self.displayed = None;
        self.capture = None;
        let state = self.read()?;
        // Acknowledge under the same lock as publish so a newer update survives.
        self.queue.player_changed.store(false, Ordering::Release);
        if state.spotify_only != self.spotify_only() {
            return None;
        }
        let target = (state.generation, state.route);
        let mut track = state.track.clone();
        let capture = state
            .capture
            .as_ref()
            .filter(|p| track.as_ref().is_some_and(|t| t.playing) && p.live())
            .cloned();
        let timeline = state.timeline;
        drop(state);
        self.displayed = track.as_ref().map(|_| target);
        self.capture = capture;
        if let (Some(track), Some(timeline)) = (&mut track, timeline) {
            // SAFETY: This returns a value using the same UTC epoch and units
            // as WinRT LastUpdatedTime. No player call occurs on this thread.
            let now = unsafe { GetSystemTimeAsFileTime() };
            track.position = timeline
                .elapsed((i64::from(now.dwHighDateTime) << 32) | i64::from(now.dwLowDateTime));
        }
        track
    }

    /// The pinned audio process belongs to the same snapshot as current().
    /// Unmapped playback must stay isolated, never switch to the mixed output.
    pub fn playing_process(&self) -> Option<u32> {
        self.capture.as_ref().map(|p| p.pid)
    }

    /// Queue the final thumb position. A new session or track invalidates it.
    pub fn seek(&self, seconds: u32) -> bool {
        let Some(state) = self.read() else {
            return false;
        };
        self.displayed
            .is_some_and(|(generation, _)| generation == state.generation)
            && state.track.as_ref().is_some_and(|track| track.can_seek)
            && state
                .timeline
                .and_then(|time| time.target(seconds))
                .is_some()
            && self
                .queue
                .send
                .try_send(Request::Seek(state.generation, seconds, Instant::now()))
                .is_ok()
    }

    /// True means queued for the displayed session. Confirm via subsequent state.
    pub fn control(&self, command: Transport) -> bool {
        let Some(state) = self.read() else {
            return false;
        };
        self.displayed
            .is_some_and(|(generation, _)| generation == state.generation)
            && state.track.as_ref().is_some_and(|track| match command {
                Transport::Previous => track.can_previous,
                Transport::Toggle => track.can_toggle,
                Transport::Next => track.can_next,
            })
            && self
                .queue
                .send
                .try_send(Request::Control(state.generation, command, Instant::now()))
                .is_ok()
    }

    pub fn system_volume(&self) -> Option<Volume> {
        self.read()?.system
    }

    pub fn player_volume(&self) -> Option<Volume> {
        let state = self.read()?;
        if self.displayed != Some((state.generation, state.route)) {
            return None;
        }
        state.player
    }

    /// The previous non-Discord peak, without waiting for COM.
    pub fn sample_peak(&self) -> Option<f32> {
        self.sample_levels(true)?.media
    }

    /// Both bars share one bounded request to the existing audio worker.
    pub fn sample_levels(&self, include_media: bool) -> Option<GlowLevels> {
        let mut state = self.snapshot.try_lock().ok()?;
        let sample = &mut state.peak;
        let now = Instant::now();
        let age = sample
            .requested
            .map_or(Duration::MAX, |time| now.duration_since(time));
        if age > Duration::from_millis(400) {
            sample.levels = None;
        }
        if !sample.pending
            && age >= PEAK_PERIOD
            && self
                .queue
                .send
                .try_send(Request::Peak(now, include_media))
                .is_ok()
        {
            sample.pending = true;
            sample.requested = Some(now);
        }
        sample.levels
    }

    pub fn show_mixer(&self, open: bool) {
        if self.queue.mixer_session.load(Ordering::Acquire) % 2 != u64::from(open)
            && let Ok(mut state) = self.snapshot.lock()
        {
            self.queue.mixer_session.fetch_add(1, Ordering::AcqRel);
            state.mixer = None;
            state
                .edits
                .retain(|edit| !matches!(edit.target, Target::App(_)));
            self.queue.refresh();
        }
    }

    pub fn take_mixer_update(&self) -> bool {
        self.queue.mixer_changed.swap(false, Ordering::AcqRel)
    }

    pub fn mixer_rows(&self) -> Option<Arc<[MixerRow]>> {
        self.read()?.mixer.clone()
    }

    pub fn force_close_app(&self, id: u64) -> bool {
        let session = self.queue.mixer_session.load(Ordering::Acquire);
        session % 2 == 1
            && self
                .mixer_rows()
                .is_some_and(|rows| rows.iter().any(|row| row.id == id && row.can_close))
            && self
                .queue
                .send
                .try_send(Request::CloseApp(session, id, Instant::now()))
                .is_ok()
    }

    pub fn set_app_volume(&self, id: u64, percent: u8) -> bool {
        self.edit_volume(Channel::App(id), Change::Level(percent))
    }

    pub fn mute_app(&self, id: u64, muted: bool) -> bool {
        self.edit_volume(Channel::App(id), Change::Mute(muted))
    }

    fn edit_volume(&self, channel: Channel, change: Change) -> bool {
        let Ok(mut state) = self.snapshot.lock() else {
            return false;
        };
        let target = match channel {
            Channel::App(id) => Target::App(id),
            Channel::Player if self.displayed == Some((state.generation, state.route)) => {
                Target::Player(state.generation, state.route)
            }
            Channel::Master => Target::Master(state.route),
            Channel::Player => return false,
        };
        if !state.enqueue(Edit { target, change }) {
            return false;
        }
        drop(state);
        self.queue.refresh();
        true
    }

    pub fn set_system_volume(&self, percent: u8) -> bool {
        self.edit_volume(Channel::Master, Change::Level(percent))
    }

    pub fn set_player_volume(&self, percent: u8) -> bool {
        self.edit_volume(Channel::Player, Change::Level(percent))
    }

    pub fn mute_system(&self, muted: bool) -> bool {
        self.edit_volume(Channel::Master, Change::Mute(muted))
    }

    pub fn mute_player(&self, muted: bool) -> bool {
        self.edit_volume(Channel::Player, Change::Mute(muted))
    }
}

// Keep a stalled publisher off the UI thread and bound outstanding work.
// The completion handler signals only. The MTA reads its own result.
fn wait<T: RuntimeType + 'static>(operation: Result<IAsyncOperation<T>>) -> Option<T> {
    let operation = operation.ok()?;
    let (send, receive) = sync_channel(1);
    let handler = AsyncOperationCompletedHandler::new(move |_, _| {
        let _ = send.try_send(());
        Ok(())
    });
    if operation.SetCompleted(&handler).is_err()
        || receive.recv_timeout(Duration::from_secs(2)).is_err()
    {
        let _ = operation.Cancel();
        return None;
    }
    operation.GetResults().ok()
}

const MAX_COVER_BYTES: u64 = 4 * 1024 * 1024;

fn artwork(open: Result<IAsyncOperation<IRandomAccessStreamWithContentType>>) -> Option<Arc<[u8]>> {
    let stream = wait(open)?;
    let size = stream.Size().ok()?;
    if !(1..=MAX_COVER_BYTES).contains(&size) {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    if wait(reader.LoadAsync(size as u32))? != size as u32 {
        return None;
    }
    let mut bytes = crate::files::image_buffer(size as usize);
    reader.ReadBytes(Arc::get_mut(&mut bytes)?).ok()?;
    Some(bytes)
}

// Give saturated details more influence than neutral borders. Straight alpha
// keeps hidden RGB in transparent pixels out of the result.
fn tint(rgba: &[u8]) -> Option<u32> {
    let mut sum = [0u64; 3];
    let mut weight = 0u64;
    for &[r, g, b, a] in rgba.as_chunks::<4>().0 {
        let chroma = r.max(g).max(b) - r.min(g).min(b);
        let w = u64::from(a) * (32 + u64::from(chroma));
        weight += w;
        for (total, channel) in sum.iter_mut().zip([r, g, b]) {
            *total += u64::from(channel) * w;
        }
    }
    if weight == 0 {
        return None;
    }
    let [r, g, b] = sum.map(|n| ((n + weight / 2) / weight) as u8);
    Some(u32::from_be_bytes([0, r, g, b]))
}

fn cover_tint(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || bytes.len() > MAX_COVER_BYTES as usize {
        return None;
    }
    const SIDE: u32 = 12;
    let mut rgba = [0u8; (SIDE * SIDE * 4) as usize];
    // SAFETY: Run on the media MTA. The stream borrows bytes until the
    // synchronous copy finishes. Validate source dimensions before scaling
    // and limit the RGBA copy to the bounded stack buffer.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height).ok()?;
        if width == 0
            || height == 0
            || width.max(height) > 8192
            || width.saturating_mul(height) > 16_777_216
        {
            return None;
        }
        let (w, h) = (width.min(SIDE), height.min(SIDE));
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, w, h, WICBitmapInterpolationModeFant)
            .ok()?;
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        let pixels = &mut rgba[..(4 * w * h) as usize];
        converter.CopyPixels(std::ptr::null(), 4 * w, pixels).ok()?;
        tint(pixels)
    }
}

struct Player {
    session: Session,
    changes: Option<i64>,
    playback: Option<i64>,
    dirty: Arc<AtomicBool>,
    metadata: Option<Track>,
    timeline: Option<Timeline>,
}

impl Player {
    fn new(session: Session, queue: &Weak<Queue>) -> Self {
        let dirty = Arc::new(AtomicBool::new(true));
        let invalidate = dirty.clone();
        let updates = queue.clone();
        let changes = session
            .MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                invalidate.store(true, Ordering::Release);
                if let Some(q) = updates.upgrade() {
                    q.refresh();
                }
                Ok(())
            }))
            .ok();
        let updates = queue.clone();
        let playback = session
            .PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                if let Some(q) = updates.upgrade() {
                    q.refresh();
                }
                Ok(())
            }))
            .ok();
        Self {
            session,
            changes,
            playback,
            dirty,
            metadata: None,
            timeline: None,
        }
    }

    fn track(&mut self, changed: bool) -> Option<(Track, Status)> {
        if changed || self.changes.is_none() || self.metadata.is_none() {
            let previous = self.metadata.take();
            let properties = wait(self.session.TryGetMediaPropertiesAsync())?;
            let mut artwork = artwork(
                properties
                    .Thumbnail()
                    .and_then(|image| image.OpenReadAsync()),
            );
            // Preserve the allocation too, so the painter can reuse its bitmap.
            let tint = if let Some(old) = previous.filter(|old| old.artwork == artwork) {
                artwork = old.artwork;
                old.tint
            } else {
                artwork.as_deref().and_then(cover_tint)
            };
            self.metadata = Some(Track {
                title: properties.Title().ok()?.to_string_lossy(),
                artist: properties
                    .Artist()
                    .ok()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_default(),
                source: self.session.SourceAppUserModelId().ok()?.to_string_lossy(),
                playing: false,
                position: 0,
                duration: 0,
                can_seek: false,
                artwork: artwork.filter(|_| tint.is_some()),
                tint,
                can_previous: false,
                can_next: false,
                can_toggle: false,
            });
        }
        let info = self.session.GetPlaybackInfo().ok()?;
        let status = info.PlaybackStatus().ok()?;
        if status == Status::Closed {
            return None;
        }
        let mut track = self.metadata.clone()?;
        track.playing = status == Status::Playing;
        self.timeline = Timeline::read(&self.session, &info);
        if let Some(timeline) = self.timeline {
            track.duration = timeline.duration();
            track.can_seek = self.changes.is_some() && timeline.can_seek();
        }
        if let Ok(controls) = info.Controls() {
            track.can_previous = controls.IsPreviousEnabled().unwrap_or(false);
            track.can_next = controls.IsNextEnabled().unwrap_or(false);
            track.can_toggle = controls.IsPlayPauseToggleEnabled().unwrap_or(false)
                || if track.playing {
                    controls.IsPauseEnabled()
                } else {
                    controls.IsPlayEnabled()
                }
                .unwrap_or(false);
        }
        Some((track, status))
    }

    fn seek(&self, seconds: u32) -> Option<bool> {
        let info = self.session.GetPlaybackInfo().ok()?;
        let current = Timeline::read(&self.session, &info)?;
        let target = current.target(seconds)?;
        if self.changes.is_none() || self.dirty.load(Ordering::Acquire) || !current.can_seek() {
            return None;
        }
        wait(self.session.TryChangePlaybackPositionAsync(target))
    }

    fn control(&self, command: Transport) -> Option<bool> {
        let info = self.session.GetPlaybackInfo().ok()?;
        let controls = info.Controls().ok()?;
        let status = info.PlaybackStatus().ok()?;
        if status == Status::Closed || self.dirty.load(Ordering::Acquire) {
            return None;
        }
        let playing = status == Status::Playing;
        let action = match command {
            Transport::Previous if controls.IsPreviousEnabled().ok()? => {
                self.session.TrySkipPreviousAsync()
            }
            Transport::Next if controls.IsNextEnabled().ok()? => self.session.TrySkipNextAsync(),
            Transport::Toggle if controls.IsPlayPauseToggleEnabled().ok()? => {
                self.session.TryTogglePlayPauseAsync()
            }
            Transport::Toggle if playing && controls.IsPauseEnabled().ok()? => {
                self.session.TryPauseAsync()
            }
            Transport::Toggle if !playing && controls.IsPlayEnabled().ok()? => {
                self.session.TryPlayAsync()
            }
            _ => return None,
        };
        wait(action)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(token) = self.changes {
            let _ = self.session.RemoveMediaPropertiesChanged(token);
        }
        if let Some(token) = self.playback {
            let _ = self.session.RemovePlaybackInfoChanged(token);
        }
    }
}

pub fn is_spotify(source: &str) -> bool {
    [
        "Spotify",
        "Spotify.exe",
        "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
    ]
    .iter()
    .any(|id| source.eq_ignore_ascii_case(id))
}

fn priority(source: &str, playing: bool, current: bool) -> (u8, bool) {
    let rank = if !playing {
        0
    } else if is_spotify(source) {
        3
    } else if super::audio::browser_executable(source).is_some() {
        2
    } else {
        1
    };
    (rank, current)
}

fn owns_playback(status: Status) -> bool {
    matches!(status, Status::Playing | Status::Paused | Status::Changing)
}

// A Windows "current" change can be caused by focus alone. Only a new
// Playing edge can take ownership from a playing or paused session.
struct SessionOrder<'a, T> {
    owner: Option<&'a T>,
    playing: &'a [T],
    spotify_only: bool,
}

impl<T: Eq> SessionOrder<'_, T> {
    fn rank(
        &self,
        session: &T,
        source: &str,
        status: Status,
        current: bool,
    ) -> Option<(bool, bool, (u8, bool))> {
        if status == Status::Closed || self.spotify_only && !is_spotify(source) {
            return None;
        }
        let playing = status == Status::Playing;
        let started = playing && !self.playing.contains(session);
        let retained = self.owner == Some(session) && owns_playback(status);
        Some((started, retained, priority(source, playing, current)))
    }
}

// Compare the exact session, never its app ID. Two browser sessions can
// advertise the same source. Commit observed playback only after validation.
fn selected_session(
    manager: &Manager,
    order: &SessionOrder<'_, Session>,
    observed: &mut Vec<Session>,
) -> Result<Option<Session>> {
    observed.clear();
    let current = manager.GetCurrentSession().ok();
    let sessions = manager.GetSessions()?;
    let mut best = None;
    for index in 0..sessions.Size()? {
        let session = sessions.GetAt(index)?;
        let info = session
            .SourceAppUserModelId()
            .and_then(|source| Ok((source, session.GetPlaybackInfo()?.PlaybackStatus()?)));
        let (source, status) = match info {
            Ok(info) => info,
            Err(error) if order.owner == Some(&session) => return Err(error),
            Err(_) => {
                if order.playing.contains(&session) {
                    observed.push(session);
                }
                continue;
            }
        };
        let Some(rank) = order.rank(
            &session,
            &source.to_string_lossy(),
            status,
            Some(&session) == current.as_ref(),
        ) else {
            continue;
        };
        if status == Status::Playing
            || status == Status::Changing && order.playing.contains(&session)
        {
            observed.push(session.clone());
        }
        if best.as_ref().is_none_or(|(old, _)| rank > *old) {
            best = Some((rank, session));
        }
    }
    Ok(best.map(|(_, session)| session))
}

fn run(receive: Receiver<Request>, queue: Weak<Queue>, updates: &Mutex<Snapshot>) {
    let mut manager: Option<Manager> = None;
    let mut subscription = None;
    let mut player: Option<Player> = None;
    let mut playing = Vec::new();
    let mut observed = Vec::new();
    let mut generation = 0u64;
    let mut route = 0u64;
    let mut audio = Audio::default();
    let mut meter: Option<(Instant, Option<PeakMeter>)> = None;
    let mut mixer = Mixer::default();
    let mut mixer_session = 0;
    let mut gap = TrackGap::default();
    while let Some(request) = gap.receive(&receive) {
        let Some(active) = queue.upgrade() else { break };
        if let Request::Peak(sent, include_media) = request {
            let mut levels = None;
            if sent.elapsed() <= PEAK_PERIOD * 2 {
                if meter
                    .as_ref()
                    .is_none_or(|(time, _)| time.elapsed() >= Duration::from_secs(1))
                {
                    meter = Some((sent, PeakMeter::open()));
                }
                if let Some((_, Some(meter))) = &meter {
                    levels = Some(meter.levels(include_media));
                }
            }
            let Ok(mut snapshot) = updates.lock() else {
                break;
            };
            if snapshot.peak.requested == Some(sent) {
                snapshot.peak.pending = false;
                snapshot.peak.levels = levels;
            }
            continue;
        }
        // Do not retain a session list after a switch to process analysis or hidden bars.
        if meter
            .as_ref()
            .is_some_and(|(opened, _)| opened.elapsed() >= Duration::from_secs(1))
        {
            meter = None;
        }
        if let Request::Cover(image, slot) = request {
            if slot.strong_count() > 0
                && let Some(bytes) = artwork(image.OpenReadAsync())
                && let Some(tint) = cover_tint(&bytes)
                && let Some(result) = slot.upgrade()
            {
                let _ = result.set((bytes, tint));
            }
            continue;
        }
        if matches!(request, Request::Refresh) {
            active.pending.store(false, Ordering::Release);
        }
        let spotify_only = active.spotify_only.load(Ordering::Acquire);
        let observe_player = active.observe_player.load(Ordering::Acquire);
        if !observe_player {
            if let (Some(service), Some(token)) = (manager.take(), subscription.take()) {
                let _ = service.RemoveCurrentSessionChanged(token);
            }
        } else if manager.is_none()
            && let Some(service) = wait(Manager::RequestAsync())
        {
            let updates = queue.clone();
            subscription = service
                .CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                    if let Some(q) = updates.upgrade() {
                        q.refresh();
                    }
                    Ok(())
                }))
                .ok();
            manager = Some(service);
        }
        let mut selected = |owner: Option<&Session>| {
            let Some(service) = &manager else {
                observed.clear();
                return Ok(None);
            };
            let order = SessionOrder {
                owner,
                playing: &playing,
                spotify_only,
            };
            selected_session(service, &order, &mut observed)
        };
        let owner = player.as_ref().map(|p| &p.session);
        let selection = selected(owner);
        let failed = selection.is_err();
        let switched = selection.as_ref().is_ok_and(|next| owner != next.as_ref());
        if switched && let Ok(next) = selection {
            player = next.map(|session| Player::new(session, &queue));
        }
        // Consume the invalidation before dispatch. A notification received
        // while a command is in flight must remain pending for the next pass.
        let changed = !failed
            && player
                .as_ref()
                .is_some_and(|p| p.dirty.swap(false, Ordering::AcqRel));
        if switched || changed || failed {
            generation = generation.wrapping_add(1);
        }

        let accepted = match request {
            Request::Refresh => true,
            Request::CloseApp(session, id, queued) => mixer.force_close(id, || {
                session == mixer_session
                    && session % 2 == 1
                    && active.mixer_session.load(Ordering::Acquire) == session
                    && queued.elapsed() < Duration::from_secs(2)
            }),
            Request::Control(id, command, queued)
                if id == generation && queued.elapsed() < Duration::from_secs(2) =>
            {
                player.as_ref().and_then(|p| p.control(command)) == Some(true)
            }
            Request::Seek(id, seconds, queued)
                if id == generation && queued.elapsed() < Duration::from_secs(2) =>
            {
                player.as_ref().and_then(|p| p.seek(seconds)) == Some(true)
            }
            _ => false,
        };
        if !accepted {
            active.failed.store(true, Ordering::Release);
        }
        let session = active.mixer_session.load(Ordering::Acquire);
        if mixer_session != session {
            mixer.clear();
            mixer_session = session;
        }
        let mixer_open =
            || session % 2 == 1 && active.mixer_session.load(Ordering::Acquire) == session;
        let Ok(edits) = updates.lock().map(|s| s.edits.clone()) else {
            break;
        };
        for edit in &edits {
            let ok = match edit.target {
                Target::Master(device) if device == route => audio.change_system(edit.change),
                Target::Player(id, device) if id == generation && device == route => {
                    audio.change_player(edit.change)
                }
                Target::App(id) if mixer_open() => mixer.change(id, edit.change),
                Target::App(_) => continue,
                _ => false,
            };
            if !ok {
                active.failed.store(true, Ordering::Release);
            }
        }

        // Recheck after asynchronous metadata and artwork. A stale reply must
        // neither publish an old player nor trigger an unbounded retry loop.
        let playback = player
            .as_mut()
            .filter(|_| !failed)
            .and_then(|p| p.track(changed));
        let stable = !failed
            && player.as_ref().is_none_or(|p| {
                playback.is_some()
                    && selected(Some(&p.session)).is_ok_and(|s| s.as_ref() == Some(&p.session))
                    && !p.dirty.load(Ordering::Acquire)
            });
        if stable {
            std::mem::swap(&mut playing, &mut observed);
        } else if !failed {
            generation = generation.wrapping_add(1);
        }
        observed.clear();
        let prefer_discord = observe_player
            && !spotify_only
            && stable
            && playback
                .as_ref()
                .is_none_or(|(_, status)| !owns_playback(*status));
        let mut track = playback.filter(|_| stable).map(|(track, _)| track);
        if audio.refresh(track.as_ref().map(|t| t.source.as_str()), prefer_discord) {
            route = route.wrapping_add(1);
        }
        let discord = prefer_discord && audio.player_source() == Some("Discord");
        if discord {
            track = Some(Track::discord_audio());
        }
        if stable {
            crate::catalog::prepare_media_icon(track.as_ref().map(|track| track.source.as_str()));
        }
        let rows = if mixer_open() {
            mixer.rows().map(Arc::from)
        } else {
            None
        };
        let capture = audio
            .take_capture()
            .filter(|_| track.as_ref().is_some_and(|t| t.playing));
        let mut state = Snapshot {
            mixer: rows,
            edits: Vec::new(),
            spotify_only,
            updated: Some(Instant::now()),
            generation,
            route,
            capture: capture.map(Arc::new),
            track,
            timeline: if discord {
                None
            } else {
                player.as_ref().and_then(|p| p.timeline)
            },
            system: audio.system_volume(),
            player: audio.player_volume(),
            peak: Peak::default(),
        };
        let Ok(mut snapshot) = updates.lock() else {
            break;
        };
        if !stable {
            // Metadata invalidation has its own wake-up. Never retry a failed
            // Windows read in a loop on an already expired gap deadline.
            gap.0 = None;
            state.keep_display(&mut snapshot);
        } else if gap.hold(&snapshot, &state, observe_player, Instant::now()) {
            state.keep_display(&mut snapshot);
        }
        state.peak = snapshot.peak;
        if mixer_open() {
            active.mixer_changed.store(true, Ordering::Release);
        } else {
            state.mixer = None;
        }
        for &edit in &snapshot.edits {
            if !edits.contains(&edit) && !state.enqueue(edit) {
                active.failed.store(true, Ordering::Release);
            }
        }
        active.publish(&mut snapshot, state);
    }
    crate::catalog::prepare_media_icon(None);
    if let (Some(service), Some(token)) = (manager, subscription) {
        let _ = service.RemoveCurrentSessionChanged(token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn winner(
        order: &SessionOrder<'_, u8>,
        current: u8,
        rows: &[(u8, &str, Status)],
    ) -> Option<u8> {
        rows.iter()
            .filter_map(|&(id, app, status)| {
                order
                    .rank(&id, app, status, id == current)
                    .map(|rank| (rank, id))
            })
            .max_by_key(|(rank, _)| *rank)
            .map(|(_, id)| id)
    }

    #[test]
    fn pause_keeps_the_exact_owner_even_if_a_background_player_remains_active() {
        let order = SessionOrder {
            owner: Some(&1),
            playing: &[1, 2],
            spotify_only: false,
        };
        let video = (1, "Firefox.exe", Status::Paused);
        let music = (2, "Spotify.exe", Status::Playing);
        let tab = (3, "Firefox.exe", Status::Paused);
        assert_eq!(winner(&order, 2, &[music, video, tab]), Some(1));
        assert_eq!(winner(&order, 3, &[tab, video]), Some(1));
        let mut paused = SessionOrder {
            playing: &[],
            ..order
        };
        let idle = (2, "Spotify.exe", Status::Paused);
        assert_eq!(winner(&paused, 2, &[idle, tab, video]), Some(1));
        assert_eq!(winner(&paused, 1, &[video, music]), Some(2));
        assert_eq!(
            winner(&paused, 1, &[video, (3, "Firefox.exe", Status::Playing)]),
            Some(3)
        );
        paused.spotify_only = true;
        assert_eq!(winner(&paused, 1, &[video, idle]), Some(2));
        assert_eq!(winner(&paused, 1, &[video]), None);
        assert!(owns_playback(Status::Paused));
        assert!(!owns_playback(Status::Stopped));
    }

    #[test]
    fn a_new_start_wins_and_survives_the_post_metadata_check() {
        let cold = SessionOrder {
            owner: None,
            playing: &[],
            spotify_only: false,
        };
        let spotify = (1, "Spotify", Status::Playing);
        let movie = (2, "vlc.exe", Status::Playing);
        let both = [spotify, movie];
        assert_eq!(winner(&cold, 2, &both), Some(1));
        let started = SessionOrder {
            owner: Some(&1),
            playing: &[1],
            ..cold
        };
        assert_eq!(winner(&started, 1, &both), Some(2));
        let probe = SessionOrder {
            owner: Some(&2),
            ..started
        };
        assert_eq!(winner(&probe, 1, &both), Some(2));
        let stable = SessionOrder {
            playing: &[1, 2],
            ..probe
        };
        assert_eq!(winner(&stable, 1, &both), Some(2));
        assert_eq!(
            winner(&stable, 2, &[spotify, (2, "vlc.exe", Status::Closed)]),
            Some(1)
        );
        assert_eq!(winner(&stable, 2, &[spotify]), Some(1));
        assert_eq!(winner(&stable, 2, &[]), None);
    }

    #[test]
    fn track_gap_never_extends_or_holds_back_a_new_source() {
        let now = Instant::now();
        let mut gap = TrackGap::default();
        let mut song = Track::discord_audio();
        song.source = "Spotify.exe".into();
        song.playing = true;
        song.can_toggle = true;
        let mut old = Snapshot {
            track: Some(song),
            ..Default::default()
        };
        let mut absent = Snapshot::default();
        assert!(gap.hold(&old, &absent, true, now));
        absent.keep_display(&mut old);
        assert!(!absent.track.as_ref().unwrap().can_toggle);
        let empty = Snapshot::default();
        assert!(gap.hold(&absent, &empty, true, now + TRACK_GAP / 2));
        assert!(!gap.hold(&absent, &empty, true, now + TRACK_GAP));
        assert!(gap.0.is_none());
        let other = Snapshot {
            track: Some(Track::discord_audio()),
            ..Default::default()
        };
        assert!(gap.hold(&absent, &empty, true, now));
        assert!(!gap.hold(&absent, &other, true, now));
        assert!(gap.0.is_none());
        assert!(!gap.hold(&absent, &empty, false, now));
        assert!(!gap.hold(
            &absent,
            &Snapshot {
                spotify_only: true,
                ..Default::default()
            },
            true,
            now
        ));
        let (tx, rx) = sync_channel(1);
        gap.0 = Some(now);
        assert!(matches!(gap.receive(&rx), Some(Request::Refresh)));
        drop(tx);
        assert!(gap.receive(&rx).is_none());
    }

    #[test]
    fn invalidated_metadata_keeps_only_the_previous_display_and_respects_mode_changes() {
        let mut track = Track::discord_audio();
        track.source = "Firefox.exe".into();
        track.title = "Paused video".into();
        track.can_toggle = true;
        track.can_seek = true;
        let mut old = Snapshot {
            generation: 5,
            track: Some(track),
            ..Default::default()
        };
        let mut held = Snapshot {
            generation: 6,
            ..Default::default()
        };
        held.keep_display(&mut old);
        let display = held.track.as_ref().unwrap();
        assert_eq!(display.title, "Paused video");
        assert!(!display.can_toggle && !display.can_seek);
        assert_eq!(held.generation, 5);
        let mut locked = Snapshot {
            spotify_only: true,
            ..Default::default()
        };
        locked.keep_display(&mut held);
        assert!(locked.track.is_none());
    }

    #[test]
    fn playing_spotify_then_browsers_take_precedence_over_windows_default() {
        let spotify = priority("Spotify.exe", true, false);
        let browser = priority("Firefox.exe", true, false);
        let other = priority("Other.exe", true, true);
        assert!(spotify > browser && browser > other);
        assert!(other > priority("Spotify.exe", false, true));
        assert!(priority("Chrome", true, true) > browser);
        let discord = Track::discord_audio();
        assert!(discord.volume_only() && !discord.playing && !discord.can_seek);
    }

    #[test]
    #[ignore = "Requires an actively playing Windows media session. Reads routing only."]
    fn trial_verify_playing_process_without_audio_or_metadata() -> Result<()> {
        // SAFETY: This test thread owns its apartment. Drop all borrowed
        // Windows interfaces before balancing successful initialisation.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        let route = (|| {
            let order = SessionOrder {
                owner: None,
                playing: &[],
                spotify_only: false,
            };
            let session =
                selected_session(&wait(Manager::RequestAsync())?, &order, &mut Vec::new())
                    .ok()??;
            if session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()? != Status::Playing {
                return None;
            }
            let source = session.SourceAppUserModelId().ok()?.to_string_lossy();
            let mut audio = Audio::default();
            audio.refresh(Some(&source), false);
            Some(audio.take_capture().is_some_and(|p| p.live()))
        })();
        // SAFETY: The closure has dropped all media and endpoint interfaces.
        unsafe { RoUninitialize() };
        assert!(
            route.expect("No playing Windows media session"),
            "No verified process"
        );
        Ok(())
    }

    #[test]
    fn player_demand_releases_target_and_wakes_only_on_transitions() {
        let (send, receive) = sync_channel(1);
        let mut media = Media {
            queue: Arc::new(Queue::new(send)),
            snapshot: Arc::default(),
            displayed: Some((7, 8)),
            capture: None,
        };
        for needed in [false, true] {
            assert!(media.observe_player(needed));
            assert!(media.displayed.is_none());
            assert!(matches!(receive.try_recv(), Ok(Request::Refresh)));
            media.queue.pending.store(false, Ordering::Release);
            assert!(!media.observe_player(needed));
            assert!(receive.try_recv().is_err());
        }
    }

    #[test]
    fn player_updates_survive_deferred_reads_and_ignore_position_changes() {
        let (send, _receive) = sync_channel(1);
        let mut media = Media {
            queue: Arc::new(Queue::new(send)),
            snapshot: Arc::default(),
            displayed: None,
            capture: None,
        };
        let sample = |source: &str, playing, pid: Option<u32>, position| {
            let mut track = Track::discord_audio();
            track.source = source.into();
            track.playing = playing;
            track.position = position;
            Snapshot {
                updated: Some(Instant::now()),
                track: Some(track),
                capture: pid.map(|id| Arc::new(PlaybackProcess::simulated(id, false))),
                ..Default::default()
            }
        };
        assert!(!media.player_changed());
        {
            let mut state = media.snapshot.lock().unwrap();
            media
                .queue
                .publish(&mut state, sample("Firefox", true, Some(7), 1));
            assert!(media.player_changed());
            media
                .queue
                .publish(&mut state, sample("Firefox", true, Some(7), 2));
            assert!(media.player_changed());
        }
        assert_eq!(media.current().unwrap().position, 2);
        assert!(!media.player_changed());
        media.queue.publish(
            &mut media.snapshot.lock().unwrap(),
            sample("Firefox", true, Some(7), 3),
        );
        assert!(!media.player_changed());
        for next in [
            sample("Firefox", true, Some(8), 3),
            sample("Firefox", true, None, 3),
            sample("Firefox", false, None, 3),
            sample("Spotify", false, None, 3),
            Snapshot::default(),
        ] {
            media
                .queue
                .publish(&mut media.snapshot.lock().unwrap(), next);
            assert!(media.player_changed());
            let _ = media.current();
            assert!(!media.player_changed());
        }
    }

    #[test]
    fn capture_follows_the_displayed_player_and_route_without_locking() {
        let (send, _receive) = sync_channel(1);
        let mut track = Track::discord_audio();
        track.source = "Firefox.exe".into();
        track.playing = true;
        let mut media = Media {
            queue: Arc::new(Queue::new(send)),
            snapshot: Arc::new(Mutex::new(Snapshot {
                updated: Some(Instant::now()),
                track: Some(track),
                capture: Some(Arc::new(PlaybackProcess::simulated(7, false))),
                ..Default::default()
            })),
            displayed: None,
            capture: None,
        };
        assert_eq!(media.playing_process(), None);
        assert!(media.current().unwrap().playing);
        {
            let mut state = media.snapshot.lock().unwrap();
            state.route += 1;
            state.capture = Some(Arc::new(PlaybackProcess::simulated(8, false)));
            assert_eq!(media.playing_process(), Some(7));
        }
        assert!(media.current().unwrap().playing);
        assert_eq!(media.playing_process(), Some(8));
        media
            .snapshot
            .lock()
            .unwrap()
            .track
            .as_mut()
            .unwrap()
            .playing = false;
        assert!(!media.current().unwrap().playing);
        assert_eq!(media.playing_process(), None);
        {
            let mut state = media.snapshot.lock().unwrap();
            state.generation += 1;
            state.track.as_mut().unwrap().playing = true;
            state.capture = Some(Arc::new(PlaybackProcess::simulated(9, true)));
        }
        assert!(media.current().unwrap().playing);
        assert_eq!(media.playing_process(), None);
        media.select_spotify(true);
        assert!(media.current().is_none());
        assert_eq!(media.displayed, None);
    }

    #[test]
    fn output_sampling_is_independent_of_media_and_never_backlogs() {
        let (send, receive) = sync_channel(4);
        let media = Media {
            queue: Arc::new(Queue::new(send)),
            snapshot: Arc::default(),
            displayed: None,
            capture: None,
        };
        assert_eq!(media.sample_peak(), None);
        assert!(matches!(receive.try_recv(), Ok(Request::Peak(_, true))));
        for _ in 0..10 {
            assert_eq!(media.sample_peak(), None);
        }
        assert!(receive.try_recv().is_err());
        {
            let mut state = media.snapshot.lock().unwrap();
            state.peak.pending = false;
            state.peak.levels = Some(GlowLevels {
                media: Some(0.65),
                discord: Some(0.2),
            });
            state.peak.requested = Some(Instant::now());
        }
        assert_eq!(media.sample_peak(), Some(0.65));
        assert_eq!(media.sample_levels(true).unwrap().discord, Some(0.2));
        media.snapshot.lock().unwrap().peak.requested =
            Some(Instant::now() - Duration::from_secs(1));
        assert_eq!(media.sample_levels(false), None);
        assert!(matches!(receive.try_recv(), Ok(Request::Peak(_, false))));
        assert!(!media.set_player_volume(10));
    }

    #[test]
    fn local_artwork_reuses_one_result_and_drops_stale_publishers() {
        let (send, _receive) = sync_channel(1);
        let media = Media {
            queue: Arc::new(Queue::new(send)),
            snapshot: Arc::default(),
            displayed: None,
            capture: None,
        };
        let mut cover = LocalCover {
            index: 1,
            slot: Some(Arc::default()),
        };
        let publisher = Arc::downgrade(cover.slot.as_ref().unwrap());
        assert!(
            cover
                .current(1, &media, || panic!("duplicate read"))
                .is_none()
        );
        let bytes: Arc<[u8]> = Arc::from([1, 2, 3]);
        publisher
            .upgrade()
            .unwrap()
            .set((bytes.clone(), 0x123456))
            .unwrap();
        let (reused, color) = cover
            .current(1, &media, || panic!("duplicate read"))
            .unwrap();
        assert!(Arc::ptr_eq(&reused, &bytes));
        assert_eq!(color, 0x123456);
        assert!(cover.current(2, &media, || None).is_none());
        assert!(publisher.upgrade().is_none());
        assert!(cover.current(1, &media, || None).is_none());
    }

    #[test]
    fn force_close_only_queues_an_eligible_current_session() {
        let (send, receive) = sync_channel(2);
        let media = Media {
            queue: Arc::new(Queue::new(send)),
            snapshot: Arc::default(),
            displayed: None,
            capture: None,
        };
        assert!(!media.force_close_app(7));
        media.show_mixer(true);
        assert!(matches!(receive.try_recv(), Ok(Request::Refresh)));
        let mut row = MixerRow {
            id: 7,
            name: "App".into(),
            icon: None,
            can_close: false,
            volume: Volume {
                percent: 45,
                muted: false,
            },
        };
        media.snapshot.lock().unwrap().mixer = Some(Arc::from([row.clone()]));
        assert!(!media.force_close_app(7));
        row.can_close = true;
        media.snapshot.lock().unwrap().mixer = Some(Arc::from([row]));
        assert!(!media.force_close_app(8));
        assert!(media.force_close_app(7));
        media.show_mixer(false);
        assert!(
            matches!(receive.try_recv(), Ok(Request::CloseApp(session, 7, _)) if session != media.queue.mixer_session.load(Ordering::Acquire))
        );
    }

    #[test]
    fn close_and_immediate_reopen_drop_stale_app_edits_but_keep_master_requests() {
        let (send, _receive) = sync_channel(1);
        let media = Media {
            queue: Arc::new(Queue::new(send)),
            snapshot: Arc::default(),
            displayed: None,
            capture: None,
        };
        media.show_mixer(true);
        let session = media.queue.mixer_session.load(Ordering::Acquire);
        let volume = Volume {
            percent: 40,
            muted: false,
        };
        {
            let mut state = media.snapshot.lock().unwrap();
            state.mixer = Some(Arc::from([MixerRow {
                id: 1,
                name: "App".into(),
                icon: None,
                can_close: false,
                volume,
            }]));
            state.system = Some(volume);
        }
        assert!(media.set_app_volume(1, 30));
        assert!(media.mute_app(1, true));
        assert!(media.set_system_volume(50));
        media.show_mixer(false);
        media.show_mixer(true);
        assert_ne!(media.queue.mixer_session.load(Ordering::Acquire), session);
        assert!(media.mixer_rows().is_none());
        assert!(!media.set_app_volume(1, 60));
        assert!(!media.mute_app(1, true));
        assert!(!media.set_player_volume(70));
        let state = media.snapshot.lock().unwrap();
        assert_eq!(state.edits.len(), 1);
        assert_eq!(state.edits[0].target, Target::Master(0));
        assert_eq!(state.system.unwrap().percent, 50);
    }

    #[test]
    fn a_drag_cannot_follow_the_player_to_an_unseen_audio_route() {
        let (send, _receive) = sync_channel(1);
        let media = Media {
            queue: Arc::new(Queue::new(send)),
            snapshot: Arc::new(Mutex::new(Snapshot {
                generation: 3,
                route: 8,
                player: Some(Volume {
                    percent: 52,
                    muted: false,
                }),
                ..Default::default()
            })),
            displayed: Some((3, 7)),
            capture: None,
        };
        assert!(media.player_volume().is_none());
        assert!(!media.set_player_volume(0));
        assert!(!media.mute_player(true));
        let state = media.snapshot.lock().unwrap();
        assert_eq!(
            state.player.unwrap(),
            Volume {
                percent: 52,
                muted: false
            }
        );
        assert!(state.edits.is_empty());
    }

    #[test]
    fn long_drags_coalesce_without_crossing_session_or_device_boundaries() {
        let original = Volume {
            percent: 70,
            muted: false,
        };
        let mut s = Snapshot {
            system: Some(original),
            player: Some(original),
            route: 4,
            generation: 9,
            mixer: Some(
                vec![MixerRow {
                    id: 17,
                    name: "Player".into(),
                    icon: None,
                    can_close: false,
                    volume: original,
                }]
                .into(),
            ),
            ..Default::default()
        };
        for level in 0..=100 {
            assert!(s.enqueue(Edit {
                target: Target::App(17),
                change: Change::Level(level)
            }));
        }
        assert!(s.enqueue(Edit {
            target: Target::App(17),
            change: Change::Mute(true)
        }));
        assert_eq!(s.edits.len(), 2);
        assert_eq!(
            s.mixer.as_ref().unwrap()[0].volume,
            Volume {
                percent: 100,
                muted: true
            }
        );
        for target in [
            Target::App(18),
            Target::Master(5),
            Target::Player(8, 4),
            Target::Player(9, 3),
        ] {
            assert!(!s.enqueue(Edit {
                target,
                change: Change::Level(3)
            }));
        }
        assert_eq!(s.system, Some(original));
        assert_eq!(s.player, Some(original));
    }

    #[test]
    fn spotify_filter_uses_exact_source_ids_only() {
        for name in [
            "SPOTIFY.EXE",
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
        ] {
            assert!(is_spotify(name));
        }
        for name in ["Spotify - Firefox", "Firefox.exe", "Spotify.exe.tmp", ""] {
            assert!(!is_spotify(name));
        }
    }

    #[test]
    fn cover_colour_preserves_rgb_and_ignores_transparent_pixels() {
        assert_eq!(tint(&[]), None);
        assert_eq!(tint(&[255, 0, 0, 0]), None);
        assert_eq!(tint(&[0x1a, 0x70, 0xe4, 255, 255, 0, 0, 0]), Some(0x1a70e4));
    }

    #[test]
    fn cover_colour_weights_opacity_and_favours_saturated_detail() {
        assert_eq!(tint(&[255, 0, 0, 255, 0, 0, 255, 128]), Some(0xaa0055));
        let mix = tint(&[255, 0, 0, 255, 255, 255, 255, 255]).unwrap();
        assert_eq!(mix, 0xff1a1a);
    }

    fn timeline() -> Timeline {
        Timeline {
            start: 30 * SECOND,
            end: 90 * SECOND,
            position: 45 * SECOND,
            updated: 10 * SECOND,
            rate: 1.5,
            seek: Some((32 * SECOND, 84 * SECOND)),
        }
    }

    #[test]
    fn predicts_elapsed_seconds_only_during_playback_and_bounds_the_result() {
        let mut time = timeline();
        assert_eq!(time.duration(), 60);
        assert_eq!(time.elapsed(12 * SECOND), 18);
        assert_eq!(time.elapsed(9 * SECOND), 15);
        assert_eq!(time.elapsed(i64::MAX), 60);
        time.rate = 0.;
        assert_eq!(time.elapsed(12 * SECOND), 15);
    }

    #[test]
    fn seeks_relative_to_start_within_the_publishers_range() {
        let mut time = timeline();
        assert!(time.can_seek());
        assert_eq!(time.target(1), None);
        assert_eq!(time.target(2), Some(32 * SECOND));
        assert_eq!(time.target(54), Some(84 * SECOND));
        assert_eq!(time.target(55), None);
        time.seek = None;
        assert!(!time.can_seek());
        assert_eq!(time.target(15), None);
    }

    #[test]
    fn indefinite_and_invalid_durations_are_unavailable() {
        for end in [i64::MIN, 0, i64::MAX] {
            let time = Timeline { end, ..timeline() };
            assert_eq!(time.duration(), 0);
            assert_eq!(time.elapsed(i64::MAX), 0);
            assert_eq!(time.target(3), None);
            assert!(!time.can_seek());
        }
    }
}
