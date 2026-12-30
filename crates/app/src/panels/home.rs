#[path = "sketch.rs"]
mod sketch;

use crate::{
    settings::Settings,
    widgets::calendar::{DAYS, Date},
};
use glass_platform::{
    alerts::Logo,
    sources::{LocalTime, Track, Volume},
};
use glass_ui::view::{Rect, View};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sketch::{Picture, Sketch};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const HOME_GAP: f32 = 10.;
const HOME_HEADER: f32 = 48.;
const TIMER_HEIGHT: f32 = 52.;
const TAB_HEADER: f32 = 36.;
const SHORTCUT_HEIGHT: f32 = 56.;
const TAB_LIMIT: f32 = SHORTCUT_HEIGHT + 4. * 36.;
const WEEK_HEIGHT: f32 = 29.;
const DAYS_TOP: f32 = 89.;
const AGENDA_GAP: f32 = 12.;
const EVENT_HEIGHT: f32 = 34.;

const TABS: [(&str, &str); 3] = [
    ("stash", "Stash"),
    ("tasks", "To-do"),
    ("notifications", "Notifications"),
];
const FILTERS: [&str; 5] = ["All", "Text", "Pictures", "Files", "Colours"];
const CLIP_LIMIT: usize = 200;
const FULL: &str = "Stash is full. Remove an item to make room.";

#[derive(Default, Clone, Copy, PartialEq)]
enum Field {
    #[default]
    None,
    Minutes(u32),
    Task,
    Event(Date),
    Find,
    Clip,
}

impl Field {
    fn limit(self) -> usize {
        match self {
            Self::None => 0,
            Self::Minutes(_) => 3,
            Self::Task => 180,
            Self::Event(_) => 140,
            Self::Find => 120,
            Self::Clip => 500,
        }
    }

    fn accepts(self, c: char) -> bool {
        !c.is_control() && (!matches!(self, Self::Minutes(_)) || c.is_ascii_digit())
    }
}

#[derive(Serialize, Deserialize)]
struct Task {
    text: String,
    done: bool,
}

struct Clip {
    text: String,
    kept: bool,
    picture: Option<Picture>,
}

impl Clip {
    fn swatch(&self) -> Option<u32> {
        let digits = self.text.strip_prefix('#')?;
        if !matches!(digits.len(), 3 | 6) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let rgb = u32::from_str_radix(digits, 16).ok()?;
        Some(if digits.len() == 3 {
            (((rgb & 0xf00) << 8) | ((rgb & 0xf0) << 4) | (rgb & 0xf)) * 17
        } else {
            rgb
        })
    }

    // The label is inert. Never resolve, open or test a path typed into Stash.
    fn category(&self) -> usize {
        if self.picture.is_some() {
            return 2;
        }
        if self.swatch().is_some() {
            return 4;
        }
        match self.text.as_bytes() {
            [drive, b':', b'/' | b'\\', _, ..] if drive.is_ascii_alphabetic() => 3,
            _ => 1,
        }
    }

    fn badge(&self, v: &mut View, r: Rect) {
        if let Some(rgb) = self.swatch() {
            v.rect(r, r.width * 0.3, rgb, 1.);
            v.outline(r, r.width * 0.3, v.ink, 0.25, 1.);
        } else {
            v.icon(
                r,
                if self.category() == 3 {
                    '\u{e8a5}'
                } else {
                    '\u{e77f}'
                },
                r.height * 0.82,
                v.dim,
            );
        }
    }
}

#[derive(Default)]
struct Scroll {
    viewport: Option<Rect>,
    offset: f32,
    limit: f32,
}

impl Scroll {
    fn fit(&mut self, view: &mut View, viewport: Rect, height: f32) -> Rect {
        self.limit = (height - viewport.height).max(0.);
        self.offset = self.offset.min(self.limit);
        self.viewport = Some(
            view.current_clip()
                .map_or(viewport, |outer| outer.intersection(viewport)),
        );
        view.clip(self.viewport);
        viewport.at(0., -self.offset, viewport.width, height)
    }

    fn wheel(&mut self, delta: f32, x: f32, y: f32) -> bool {
        if !delta.is_finite() || !self.viewport.is_some_and(|r| r.contains(x, y)) {
            return false;
        }
        let old = self.offset;
        self.offset = (old - delta * 39.).clamp(0., self.limit);
        old != self.offset
    }
}

struct Timer {
    length: Duration,
    remaining: Duration,
    started: Option<Instant>,
}

// Elapsed time within a session uses Instant. Wall time is only for the
// interval between a saved checkpoint and the next launch.
fn wall_millis() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis()
        .try_into()
        .ok()
}

impl Timer {
    fn checkpoint(&self, now: u64) -> Value {
        json!({"length":self.length.as_millis(), "left":self.left().as_millis(),
            "running":self.started.is_some(),"saved":now})
    }

    fn restore(saved: &Value, now: u64) -> Option<Self> {
        let length = saved["length"].as_u64()?;
        let left = saved["left"].as_u64()?;
        let running = saved["running"].as_bool()?;
        let at = saved["saved"].as_u64()?;
        if length == 0 || length > 7 * 24 * 60 * 60 * 1000 || left > length {
            return None;
        }
        let elapsed = if running { now.saturating_sub(at) } else { 0 };
        let remaining = left.checked_sub(elapsed)?;
        (remaining > 0).then(|| Self {
            length: Duration::from_millis(length),
            remaining: Duration::from_millis(remaining),
            started: running.then(Instant::now),
        })
    }

    fn left(&self) -> Duration {
        self.started.map_or(self.remaining, |start| {
            self.remaining.saturating_sub(start.elapsed())
        })
    }

    fn pause_or_resume(&mut self) {
        self.remaining = self.left();
        self.started = self.started.is_none().then(Instant::now);
    }
}

struct Notice {
    id: usize,
    text: String,
    source: &'static str,
    icon: Option<Logo>,
}

#[derive(Default)]
struct Stopwatch {
    elapsed: Duration,
    started: Option<Instant>,
    split: Option<Duration>,
    last_tenth: u64,
}

impl Stopwatch {
    fn elapsed(&self, now: Instant) -> Duration {
        self.elapsed
            + self
                .started
                .map_or(Duration::ZERO, |start| now.saturating_duration_since(start))
    }

    fn toggle(&mut self, now: Instant) {
        self.elapsed = self.elapsed(now);
        self.started = self.started.is_none().then_some(now);
    }

    fn label(time: Duration) -> String {
        let s = time.as_secs();
        format!(
            "{:02}:{:02}:{:02}.{}",
            s / 3600,
            s / 60 % 60,
            s % 60,
            time.subsec_millis() / 100
        )
    }
}

#[derive(Default)]
pub struct Home {
    pub seek_preview: Option<u32>,
    pub local_audio: bool,
    timer: Option<Timer>,
    watch: Stopwatch,
    show_watch: bool,
    focus: bool,
    tab: usize,
    field: Field,
    draft: String,
    tasks: Vec<Task>,
    notes: Vec<Notice>,
    next_notice: usize,
    month: Option<Date>,
    calendar_area: Option<(Rect, Date)>,
    wheel_months: f32,
    day: Option<Date>,
    agenda: BTreeMap<String, Vec<String>>,
    clips: Vec<Clip>,
    sketch: Option<Sketch>,
    picture_id: usize,
    filter: usize,
    query: String,
    selected: usize,
    list: Scroll,
    detail: Scroll,
    ink: u8,
}

impl Home {
    pub fn reset_scroll(&mut self) {
        self.calendar_area = None;
        self.wheel_months = 0.;
        self.list = Scroll::default();
        self.detail = Scroll::default();
    }

    pub fn scroll(&mut self, delta: f32, x: f32, y: f32) -> bool {
        if let Some((area, today)) = self.calendar_area
            && area.contains(x, y)
            && delta.is_finite()
            && !self.typing()
        {
            self.wheel_months -= delta.clamp(-12., 12.);
            let step = self.wheel_months.trunc() as i32;
            if step != 0 {
                self.month = Some(self.month.unwrap_or(today).shift(step));
                self.wheel_months -= step as f32;
            }
            return true;
        }
        self.wheel_months = 0.;
        self.list.wheel(delta, x, y) || self.detail.wheel(delta, x, y)
    }

    // The desktop calendar owns the shared agenda. Timer persistence is opt-in.
    pub fn save(&self) -> Value {
        json!({"todo": self.tasks})
    }

    pub(crate) fn save_timer(&self, home: &mut Value) {
        if let Some(timer) = &self.timer
            && let Some(now) = wall_millis()
        {
            home["countdown"] = timer.checkpoint(now);
        }
    }

    pub(crate) fn restore_timer(&mut self, home: &Value) {
        self.timer = home
            .get("countdown")
            .and_then(|saved| Timer::restore(saved, wall_millis()?));
    }

    pub fn restore(&mut self, value: &Value) {
        if let Ok(tasks) = serde_json::from_value::<Vec<Task>>(value["todo"].clone()) {
            self.tasks = tasks;
        }
    }

    pub(super) fn pending_tasks(&self) -> impl Iterator<Item = &str> {
        self.tasks
            .iter()
            .filter(|t| !t.done)
            .map(|t| t.text.as_str())
    }

    pub fn agenda(&self) -> &BTreeMap<String, Vec<String>> {
        &self.agenda
    }

    pub fn set_agenda(&mut self, agenda: &BTreeMap<String, Vec<String>>) {
        if &self.agenda != agenda {
            self.agenda.clone_from(agenda);
        }
    }

    pub fn notify(&mut self, text: &str) {
        self.notify_from("Glass", text);
    }

    pub fn windows_alert_with_icon(&mut self, text: &str, icon: Option<Logo>) {
        self.add_notice("Windows", text, icon);
    }

    pub fn notify_from(&mut self, source: &'static str, text: &str) {
        self.add_notice(source, text, None);
    }

    fn add_notice(&mut self, source: &'static str, text: &str, icon: Option<Logo>) {
        self.next_notice = self.next_notice.wrapping_add(1);
        self.notes.insert(
            0,
            Notice {
                id: self.next_notice,
                text: text.chars().take(500).collect(),
                source,
                icon,
            },
        );
        self.notes.truncate(100);
    }

    pub fn clear_windows_alerts(&mut self) {
        self.clear_alerts_from("Windows");
    }

    pub fn clear_alerts_from(&mut self, source: &str) {
        self.notes.retain(|note| note.source != source);
    }

    pub fn focus(&self) -> bool {
        self.focus
    }

    pub fn has_timer(&self) -> bool {
        self.timer.is_some()
    }

    pub(crate) fn watch_running(&self) -> bool {
        self.show_watch && self.watch.started.is_some()
    }

    pub(crate) fn watch_tick(&mut self, now: Instant) -> bool {
        let tenth = (self.watch.elapsed(now).as_millis() / 100) as u64;
        std::mem::replace(&mut self.watch.last_tenth, tenth) != tenth
    }

    pub fn timer(&self) -> Option<(String, f32, bool)> {
        let timer = self.timer.as_ref()?;
        let left = timer.left();
        let label = timecode(left.as_secs_f64().ceil() as u32);
        let elapsed = 1. - left.as_secs_f32() / timer.length.as_secs_f32();
        Some((label, elapsed, timer.started.is_none()))
    }

    pub fn tick(&mut self) -> bool {
        self.timer.take_if(|timer| timer.left().is_zero()).is_some()
    }

    fn start(&mut self, minutes: u32) {
        self.show_watch = false;
        let length = Duration::from_secs(u64::from(minutes.clamp(1, 999)) * 60);
        self.timer = Some(Timer {
            length,
            remaining: length,
            started: Some(Instant::now()),
        });
        self.edit(Field::None);
    }

    pub fn typing(&self) -> bool {
        self.field != Field::None
    }

    pub fn focus_date(&mut self, key: &str) -> bool {
        let Some(date) = Date::parse(key) else {
            return false;
        };
        self.month = Some(date.shift(0));
        self.day = Some(date);
        self.edit(Field::Event(date));
        true
    }

    pub fn active_field(&self) -> Option<String> {
        Some(match self.field {
            Field::None => return None,
            Field::Minutes(default) => format!("home:minutes:{default}"),
            Field::Event(date) => format!("home:event:{}", date.key()),
            Field::Task => "home:task".into(),
            Field::Find => "home:find".into(),
            Field::Clip => "home:newClip".into(),
        })
    }

    pub fn field_text(&self, action: &str) -> Option<&str> {
        if self.active_field()? != action {
            return None;
        }
        Some(if self.field == Field::Find {
            &self.query
        } else {
            &self.draft
        })
    }

    pub fn replace_field(&mut self, action: &str, value: &str) -> bool {
        if self.field_text(action).is_none()
            || value.chars().count() > self.field.limit()
            || !value.chars().all(|c| self.field.accepts(c))
        {
            return false;
        }
        value.clone_into(self.input_text());
        true
    }

    fn input_text(&mut self) -> &mut String {
        if self.field == Field::Find {
            self.selected = 0;
            self.reset_scroll();
            &mut self.query
        } else {
            &mut self.draft
        }
    }

    fn edit(&mut self, field: Field) {
        if self.field != field {
            self.field = field;
            self.draft.clear();
        }
    }

    fn submit(&mut self) {
        let text = self.draft.trim();
        match self.field {
            Field::Minutes(default) => return self.start(text.parse().unwrap_or(default)),
            _ if text.is_empty() => return,
            Field::Task => self.tasks.push(Task {
                text: text.into(),
                done: false,
            }),
            Field::Event(day) => self.agenda.entry(day.key()).or_default().push(text.into()),
            Field::Clip if self.clips.len() < CLIP_LIMIT => {
                self.clips.insert(
                    0,
                    Clip {
                        text: text.into(),
                        kept: false,
                        picture: None,
                    },
                );
                self.query.clear();
                self.selected = 0;
                self.filter = 0;
                self.reset_scroll();
            }
            _ => return,
        }
        self.draft.clear();
    }

    pub fn key(&mut self, c: char) {
        if !self.typing() {
            return;
        }
        if matches!(c, '\r' | '\n') {
            self.submit();
            return;
        }
        let field = self.field;
        let input = self.input_text();
        if c == '\u{8}' {
            input.pop();
        } else if field.accepts(c) && input.chars().count() < field.limit() {
            input.push(c);
        }
    }

    pub fn command(&mut self, action: &str) {
        let Some(action) = action.strip_prefix("home:") else {
            return;
        };
        let (verb, arg) = action.split_once(':').unwrap_or((action, ""));
        let index = arg.parse::<usize>().unwrap_or(usize::MAX);
        match verb {
            "blur" => self.edit(Field::None),
            "minutes" => self.edit(Field::Minutes(arg.parse().unwrap_or(25))),
            "timer" => self.start(arg.parse().unwrap_or(25)),
            "clockMode" => {
                self.show_watch = !self.show_watch;
                self.edit(Field::None);
            }
            "watch" => self.watch.toggle(Instant::now()),
            "split" if self.watch.started.is_some() => {
                self.watch.split = Some(self.watch.elapsed(Instant::now()))
            }
            "resetWatch" if self.watch.started.is_none() => self.watch = Stopwatch::default(),
            "extendTimer" => {
                if let Some(timer) = &mut self.timer {
                    let extra = Duration::from_secs(300);
                    timer.length += extra;
                    timer.remaining += extra;
                }
            }
            "pause" => {
                if let Some(timer) = &mut self.timer {
                    timer.pause_or_resume();
                }
            }
            "stop" => self.timer = None,
            "focus" => self.focus = !self.focus,
            "stash" | "tasks" | "notifications" => {
                self.tab = TABS.iter().position(|(key, _)| *key == verb).unwrap_or(0);
                self.reset_scroll();
                self.edit(Field::None);
            }
            "task" => self.edit(Field::Task),
            "addTask" if self.field == Field::Task => self.submit(),
            "addEvent" if matches!(self.field, Field::Event(_)) => self.submit(),
            "saveClip" if self.field == Field::Clip => self.submit(),
            "done" if index < self.tasks.len() => self.tasks[index].done ^= true,
            "remove" if index < self.tasks.len() => {
                self.tasks.remove(index);
            }
            "dismiss" if let Ok(id) = arg.parse::<usize>() => {
                self.notes.retain(|note| note.id != id);
            }
            "today" => {
                self.month = None;
                self.day = None;
                self.edit(Field::None);
            }
            "month" | "day" | "event" => {
                let Some(date) = Date::parse(arg) else { return };
                match verb {
                    "month" => self.month = Some(date),
                    "day" => self.day = Some(date),
                    _ => return self.edit(Field::Event(date)),
                }
                self.edit(Field::None);
            }
            "deleteEvent" => {
                if let Some((key, index)) = arg.split_once(':')
                    && let Ok(i) = index.parse::<usize>()
                    && let Some(items) = self.agenda.get_mut(key)
                    && i < items.len()
                {
                    items.remove(i);
                    if items.is_empty() {
                        self.agenda.remove(key);
                    }
                }
            }
            "find" => self.edit(Field::Find),
            "clear" => {
                self.reset_scroll();
                self.query.clear();
                self.selected = 0;
                self.edit(Field::Find);
            }
            "sort" if index < FILTERS.len() => {
                self.reset_scroll();
                self.filter = index;
                self.selected = 0;
            }
            "newClip" => self.edit(Field::Clip),
            "annotate" => self.annotate(index),
            "ink" | "clearSketch" | "saveSketch" | "discardSketch" => {
                self.sketch_command(verb, index)
            }
            "clip" | "pick" if index < self.clips.len() => {
                if verb == "clip" {
                    self.query.clear();
                    self.filter = 0;
                }
                self.selected = index;
                self.detail.offset = 0.;
                self.edit(Field::None);
            }
            "keep" if index < self.clips.len() => {
                let mut item = self.clips.remove(index);
                item.kept = !item.kept;
                self.clips.sort_by_key(|clip| !clip.kept);
                self.selected = if item.kept {
                    0
                } else {
                    self.clips.partition_point(|clip| clip.kept)
                };
                self.clips.insert(self.selected, item);
                self.reset_scroll();
            }
            "removeClip" if index < self.clips.len() => {
                self.clips.remove(index);
                self.selected = 0;
                self.reset_scroll();
            }
            "clearClips" => {
                self.clips.clear();
                self.reset_scroll();
                self.sketch = None;
                self.selected = 0;
                self.filter = 0;
                self.query.clear();
                self.edit(Field::None);
            }
            _ => {}
        }
    }
}

fn input(v: &mut View, r: Rect, text: &str, hint: &str, active: bool, action: impl Into<String>) {
    v.rect(r, 10., v.ink, 0.07);
    if active {
        v.outline(r, 10., v.accent, 0.9, 1.);
    }
    let action = action.into();
    v.entry_text(&action, r.inset(8.), text, hint, 13.);
    v.hit(r, action);
}

fn timecode(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn timeline(v: &mut View, area: Rect, position: u32, duration: u32, seekable: bool) {
    use super::player::{PROGRESS_FILL, PROGRESS_INK};
    let rail = area.at(0., area.height / 2. - 2., area.width, 4.);
    let Some(progress) = super::player::progress_rail(v, rail, position, duration) else {
        return;
    };
    if seekable {
        let thumb = rail.at(progress - 7.5, -5.5, 15., 15.);
        v.rect(thumb, 7.5, PROGRESS_FILL, 1.);
        v.outline(thumb.inset(0.5), 7., PROGRESS_INK, 0.38, 1.);
        v.hit(area, "seek");
    }
}

pub(super) fn tab_strip<'a>(
    v: &mut View,
    r: Rect,
    owner: &str,
    tabs: impl Iterator<Item = (&'a str, &'a str, bool)> + Clone,
) {
    v.rect(r, 11., 0, 2. / 15.);
    let step = (r.width - 4.) / tabs.clone().count().max(1) as f32;
    for (i, (key, title, selected)) in tabs.enumerate() {
        let button = r.at(3. + i as f32 * step, 3., step - 2., r.height - 6.);
        let action = format!("{owner}:{key}");
        if v.collect_access {
            v.labels.insert(action.clone(), title.into());
            v.checked.insert(action.clone(), selected);
        }
        let face = v.button_face(button, &action, false);
        let t = v.fade(&action, selected);
        super::preferences::segment_face(v, face, t, true);
        v.center(face, title, 12.5, v.ink, false);
        v.button_hit(button, action, 9.);
    }
}

impl Home {
    fn summary_height(track: Option<&Track>) -> f32 {
        if track.is_some() { 106. } else { 56. }
    }

    pub(super) fn player_height(track: Option<&Track>) -> f32 {
        if track.is_some() { 116. } else { 69. }
    }

    pub(super) fn player(
        &self,
        v: &mut View,
        r: Rect,
        track: Option<&Track>,
        settings: &Settings,
    ) -> Rect {
        self.player_card(v, r, track, settings, false)
    }

    fn player_card(
        &self,
        v: &mut View,
        r: Rect,
        track: Option<&Track>,
        settings: &Settings,
        compact: bool,
    ) -> Rect {
        let w = r.width;
        let folder = w - if self.local_audio { 84. } else { 44. };
        if let Some(rgb) = track
            .and_then(|t| t.tint)
            .filter(|_| settings.enabled("album"))
        {
            v.gradient(r, 18., rgb, 0.26, 0.07);
        } else {
            v.rect(
                r,
                18.,
                0xffffff,
                if v.light_surface() {
                    4. / 15.
                } else {
                    13. / 255.
                },
            );
        }
        if v.collect_access {
            v.labels
                .insert("loadAudio".into(), "Choose local audio".into());
            v.labels
                .insert("stopAudio".into(), "Stop local audio".into());
        }
        let tools_y = if track.is_some() {
            if compact { 20. } else { 14. }
        } else {
            (r.height - 32.) / 2.
        };
        v.tool(r.at(folder, tools_y, 32., 32.), '\u{e8b7}', "loadAudio");
        if self.local_audio {
            v.tool(r.at(w - 44., tools_y, 32., 32.), '\u{e711}', "stopAudio");
        }
        let Some(track) = track else {
            v.icon(r.at(11., 0., 36., r.height), '\u{e8d6}', 21., v.dim);
            v.text(
                r.at(54., 0., folder - 62., r.height),
                if self.local_audio {
                    "Local audio"
                } else {
                    "No active media"
                },
                13.,
                v.dim,
                false,
            );
            return r.at(5., 5., folder - 10., r.height - 10.);
        };

        let side = if compact {
            48.
        } else {
            (w - 220.).clamp(48., 92.)
        };
        let cover = r.at(
            12.,
            if compact { 12. } else { (r.height - side) / 2. },
            side,
            side,
        );
        let summary = if compact {
            r.at(6., 6., folder - 12., 58.)
        } else {
            cover
        };
        if compact {
            v.button_face(summary, "player", false);
        }
        super::player::media_image(v, cover, track, settings);
        let x = side + 26.;
        let room = w - x - 12.;
        let (title, artist) = super::player::metadata(track);
        let text_width = folder - x - 8.;
        let top = if compact { 15. } else { 10. };
        v.media_title(r.at(x, top, text_width, 21.), title, 14.5);
        v.scrolling_text(
            r.at(x, top + 21., text_width, 18.),
            artist,
            12.5,
            v.dim,
            false,
        );

        if track.volume_only() {
            return summary;
        }
        if compact {
            let controls = r.at(12., 64., w - 24., 32.);
            self.summary_controls(v, controls, track, settings);
            return summary;
        }
        let y = if track.duration > 0 { 74. } else { 50. };
        let left = x + (room - 128.) / 2.;
        let label_width = (left - x - 4.).max(0.);
        let position = super::player::media_position(track, self.seek_preview);
        if track.duration > 0 {
            timeline(
                v,
                r.at(x, 50., room, 22.),
                position,
                track.duration,
                track.can_seek,
            );
            v.text(
                r.at(x, y, label_width, 32.),
                timecode(position.min(track.duration)),
                11.,
                v.dim,
                false,
            );
            let total = timecode(track.duration);
            let width =
                (glass_platform::text_width(&total, 11., false).ceil() + 2.).min(label_width);
            v.text(
                r.at(w - 12. - width, y, width, 32.),
                total,
                11.,
                v.dim,
                false,
            );
        }
        super::player::transport_row(
            v,
            r.at(left, y, 32., 32.),
            48.,
            track,
            self.seek_preview,
            settings.enabled("mediaProgress"),
        );
        cover
    }

    fn summary_controls(&self, v: &mut View, row: Rect, track: &Track, settings: &Settings) {
        let timed = track.duration > 0;
        let left = if timed { 0. } else { (row.width - 112.) * 0.5 };
        super::player::transport_row(
            v,
            row.at(left, 0., 32., 32.),
            40.,
            track,
            self.seek_preview,
            settings.enabled("mediaProgress"),
        );
        if !timed {
            return;
        }
        let position = super::player::media_position(track, self.seek_preview).min(track.duration);
        // Fixed slots keep the rail and its seek target still when digits change.
        let slot = if track.duration >= 6000 { 56. } else { 38. };
        let start = 120.;
        let end = row.width - slot;
        v.center(
            row.at(start, 0., slot, row.height),
            timecode(position),
            11.5,
            v.dim,
            false,
        );
        let rail = row.at(start + slot + 10., 0., end - start - slot - 20., row.height);
        timeline(v, rail, position, track.duration, track.can_seek);
        v.center(
            row.at(end, 0., slot, row.height),
            timecode(track.duration),
            11.5,
            v.dim,
            false,
        );
    }

    fn tab_height(&self, tab: usize) -> f32 {
        match tab {
            0 => SHORTCUT_HEIGHT + self.clips.len().min(4) as f32 * 36.,
            1 => 40. + self.tasks.len().max(1) as f32 * 39.,
            _ => self.notes.len().max(1) as f32 * 39.,
        }
    }

    fn active_tab(&self, settings: &Settings) -> Option<usize> {
        if settings.enabled(TABS[self.tab].0) {
            Some(self.tab)
        } else {
            TABS.iter().position(|(key, _)| settings.enabled(key))
        }
    }

    fn weeks(&self, today: Date, monday: bool) -> usize {
        let first = self.month.unwrap_or(today).shift(0);
        let leading = (first.weekday() + usize::from(!monday)) % 7;
        (leading + first.length() as usize).div_ceil(7)
    }

    pub(super) fn height(
        &self,
        settings: &Settings,
        track: Option<&Track>,
        now: &LocalTime,
    ) -> f32 {
        let mut height = 36. + HOME_HEADER;
        if settings.enabled("media") {
            height += HOME_GAP + Self::summary_height(track);
        } else if self.local_audio {
            height += HOME_GAP + 32.;
        }
        if settings.enabled("timer") {
            height += HOME_GAP + TIMER_HEIGHT;
        }
        if let Some(tab) = self.active_tab(settings) {
            height += HOME_GAP + TAB_HEADER + 6. + self.tab_height(tab).min(TAB_LIMIT);
        }
        if settings.enabled("calendar") {
            height += self.month_height(settings, now);
        }
        height
    }

    fn month_height(&self, settings: &Settings, now: &LocalTime) -> f32 {
        if let Some(today) = Date::new(now.year, now.month, now.day) {
            let rows = self.weeks(today, settings.enabled("monday"));
            let selected = self.day.unwrap_or(today);
            let events = self.agenda.get(&selected.key()).map_or(0, Vec::len);
            let lines = events.max(usize::from(Self::holiday(settings, selected).is_some()));
            DAYS_TOP + rows as f32 * WEEK_HEIGHT + AGENDA_GAP + lines as f32 * EVENT_HEIGHT + 36.
        } else {
            0.
        }
    }

    pub(super) fn calendar_height(&self, settings: &Settings, now: &LocalTime) -> f32 {
        36. + 36. + self.month_height(settings, now)
    }

    pub(super) fn calendar_panel(
        &mut self,
        v: &mut View,
        r: Rect,
        settings: &Settings,
        now: &LocalTime,
    ) -> f32 {
        let body = r.inset(18.);
        let w = body.width;
        let today = Date::new(now.year, now.month, now.day);
        let title = today.map_or_else(
            || "Calendar".to_owned(),
            |day| format!("{}, {} {}", DAYS[day.weekday()], day.day, day.month_name()),
        );
        v.text(body.at(0., 0., w - 84., 36.), title, 17., v.ink, true);
        v.tool(body.at(w - 70., 2., 32., 32.), '\u{e80f}', "home");
        v.tool(body.at(w - 32., 2., 32., 32.), '\u{e711}', "close");
        self.calendar_area = None;
        72. + today.map_or(0., |day| {
            self.month_view(v, body.at(0., 36., w, 0.), settings, day)
        })
    }

    pub fn draw(
        &mut self,
        v: &mut View,
        r: Rect,
        settings: &Settings,
        track: Option<&Track>,
        volume: Option<Volume>,
        now: &LocalTime,
    ) -> f32 {
        let body = r.inset(18.);
        self.list.viewport = None;
        self.detail.viewport = None;
        let w = body.width;
        let today = Date::new(now.year, now.month, now.day);
        let date = today.map_or_else(
            || "Date unavailable".to_string(),
            |day| format!("{}, {} {}", DAYS[day.weekday()], day.day, day.month_name()),
        );
        let clock = crate::bar::clock(now, settings.text("clock"));
        let clock_width = glass_platform::text_width(&clock, 30., true).ceil() + 2.;
        let left = clock_width + 28.;
        let room = w - left - 42.;
        v.text(
            body.at(0., 0., clock_width, HOME_HEADER),
            clock,
            30.,
            v.ink,
            true,
        );
        v.rect(body.at(clock_width + 13., 8., 1., 32.), 0., v.ink, 0.15);
        v.text(
            body.at(left, 2., room, 23.),
            super::player::greeting(now.hour, settings.text("name")),
            15.,
            v.ink,
            true,
        );
        v.text(body.at(left, 25., room, 19.), date, 12.5, v.dim, false);
        let settings_button = body.at(w - 34., 7., 34., 34.);
        v.rect(settings_button, 11., v.ink, 0.055);
        v.tool(settings_button, '\u{e713}', "settings:Home panel");
        let mut y = HOME_HEADER;
        if settings.enabled("media") {
            let height = Self::summary_height(track);
            let card = body.at(0., y + HOME_GAP, w, height);
            let summary = self.player_card(v, card, track, settings, true);
            v.button_hit(summary, "player", 13.);
            if track.is_some_and(Track::volume_only) {
                super::player::volume_control(v, card.at(12., 64., w - 24., 32.), volume);
            }
            y += height + HOME_GAP;
        } else if self.local_audio {
            v.button(
                body.at(0., y + HOME_GAP, w, 32.),
                "Stop local audio",
                "stopAudio",
                false,
            );
            y += HOME_GAP + 32.;
        }
        if settings.enabled("timer") {
            self.timer_card(
                v,
                body.at(0., y + HOME_GAP, w, TIMER_HEIGHT),
                settings.number("focus") as u32,
            );
            y += HOME_GAP + TIMER_HEIGHT;
        }
        if let Some(active) = self.active_tab(settings) {
            if self.tab != active {
                self.tab = active;
                self.reset_scroll();
            }
            let tabs = TABS
                .iter()
                .enumerate()
                .filter(|(_, (key, _))| settings.enabled(key));
            tab_strip(
                v,
                body.at(0., y + HOME_GAP, w, TAB_HEADER),
                "home",
                tabs.map(|(tab, &(key, title))| (key, title, tab == active)),
            );
            y += HOME_GAP + TAB_HEADER + 6.;
            y += self.tab_body(
                v,
                body.at(0., y, w, 0.),
                active,
                glass_platform::guardian::supervised_desktop(),
            );
        }
        self.calendar_area = None;
        if settings.enabled("calendar")
            && let Some(today) = today
        {
            y += self.month_view(v, body.at(0., y, w, 0.), settings, today);
        }
        y + 36.
    }

    fn month_view(&mut self, v: &mut View, body: Rect, settings: &Settings, today: Date) -> f32 {
        let area = body.at(
            0.,
            24.,
            body.width,
            DAYS_TOP - 24. + self.weeks(today, settings.enabled("monday")) as f32 * WEEK_HEIGHT,
        );
        self.calendar_area = Some((
            v.current_clip()
                .map_or(area, |clip| clip.intersection(area)),
            today,
        ));
        let holiday = Self::holiday(settings, self.day.unwrap_or(today));
        self.calendar(v, body, today, settings.enabled("monday"), holiday)
    }

    fn holiday(settings: &Settings, date: Date) -> Option<&'static str> {
        let desktop = settings.extra("desktops");
        if desktop.and_then(|d| d["holidays"].as_bool()) == Some(false) {
            return None;
        }
        let region = desktop
            .and_then(|d| d["region"].as_u64())
            .unwrap_or(0)
            .min(2);
        date.holiday(region as u8)
    }

    fn timer_card(&self, v: &mut View, r: Rect, minutes: u32) {
        let w = r.width;
        v.rect(r, 15., v.ink, 0.05);
        if v.collect_access {
            v.labels.insert(
                "home:clockMode".into(),
                if self.show_watch {
                    "Show timer"
                } else {
                    "Show stopwatch"
                }
                .into(),
            );
        }
        let watch = self.show_watch;
        let mode = r.at(6., 8., if watch { 36. } else { 82. }, 36.);
        let face = v.button_face(mode, "home:clockMode", false);
        v.icon(
            face.at(0., 0., 36., face.height),
            if watch { '\u{e823}' } else { '\u{e916}' },
            16.,
            v.accent_text(),
        );
        if !watch {
            v.text(
                face.at(34., 0., 48., face.height),
                "Timer",
                13.,
                v.ink,
                true,
            );
        }
        v.button_hit(mode, "home:clockMode", 10.);
        if self.show_watch {
            let running = self.watch.started.is_some();
            let label = if running {
                "Pause"
            } else if self.watch.elapsed.is_zero() {
                "Start"
            } else {
                "Resume"
            };
            v.text(
                r.at(
                    46.,
                    if self.watch.split.is_some() { 2. } else { 10. },
                    w - 220.,
                    32.,
                ),
                Stopwatch::label(self.watch.elapsed(Instant::now())),
                17.,
                v.ink,
                true,
            );
            if let Some(split) = self.watch.split {
                v.text(
                    r.at(46., 29., w - 220., 18.),
                    format!("Split  {}", Stopwatch::label(split)),
                    11.,
                    v.dim,
                    false,
                );
            }
            if running {
                v.button(r.at(w - 164., 10., 72., 32.), "Split", "home:split", false);
            } else if !self.watch.elapsed.is_zero() {
                v.button(
                    r.at(w - 164., 10., 72., 32.),
                    "Reset",
                    "home:resetWatch",
                    false,
                );
            }
            v.button(r.at(w - 84., 10., 74., 32.), label, "home:watch", true);
            return;
        }
        if let Some((text, _, paused)) = self.timer() {
            v.text(r.at(92., 0., 76., TIMER_HEIGHT), text, 17., v.ink, true);
            v.text(
                r.at(172., 0., w - 336., TIMER_HEIGHT),
                if paused {
                    "Paused"
                } else if self.focus {
                    "Focus"
                } else {
                    "Running"
                },
                12.,
                v.dim,
                false,
            );
            if v.collect_access {
                v.labels.insert(
                    "home:pause".into(),
                    if paused {
                        "Resume timer"
                    } else {
                        "Pause timer"
                    }
                    .into(),
                );
                v.labels.insert("home:stop".into(), "Cancel timer".into());
            }
            v.button(
                r.at(w - 158., 10., 70., 32.),
                "+5 min",
                "home:extendTimer",
                false,
            );
            v.tool(
                r.at(w - 80., 10., 32., 32.),
                if paused { '\u{e768}' } else { '\u{e769}' },
                "home:pause",
            );
            v.tool(r.at(w - 44., 10., 32., 32.), '\u{e711}', "home:stop");
        } else {
            let editing = matches!(self.field, Field::Minutes(_));
            let value = if editing { self.draft.as_str() } else { "" };
            let selected = value.parse().unwrap_or(minutes);
            input(
                v,
                r.at(90., 9., 52., 34.),
                value,
                &minutes.to_string(),
                editing,
                format!("home:minutes:{minutes}"),
            );
            v.text(r.at(149., 0., 35., TIMER_HEIGHT), "min", 13., v.dim, false);
            let focus = r.at(w - 198., 8., 104., 36.);
            let face = v.button_face(focus, "home:focus", false);
            v.text(
                face.at(8., 0., 45., face.height),
                "Focus",
                13.,
                v.ink,
                false,
            );
            v.toggle(face.at(55., 7., 39., 22.), "home:focus", self.focus, true);
            if v.collect_access {
                v.labels.insert("home:focus".into(), "Focus".into());
                v.checked.insert("home:focus".into(), self.focus);
            }
            v.button_hit(focus, "home:focus", 10.);
            v.button(
                r.at(w - 84., 9., 74., 34.),
                "Start",
                format!("home:timer:{selected}"),
                true,
            );
        }
    }

    fn tab_body(&mut self, v: &mut View, r: Rect, tab: usize, desktop: bool) -> f32 {
        let w = r.width;
        let height = self.tab_height(tab);
        let outer = v.current_clip();
        let bounds = r.at(0., 0., w, height.min(TAB_LIMIT));
        let r = self.list.fit(v, bounds, height);
        let visible = |y: f32| r.y + y + 39. > bounds.y && r.y + y < bounds.y + bounds.height;
        let mut y = 0.;
        match tab {
            0 => {
                let capture = if desktop {
                    ("Snip", "system:snip")
                } else {
                    ("Try snip", "sampleShot")
                };
                let shortcuts = [
                    ('\u{e8b7}', "Open Stash", "clips"),
                    ('\u{e77f}', "Clipboard", "history"),
                    ('\u{e91b}', "Add picture", "importPicture"),
                    ('\u{e722}', capture.0, capture.1),
                ];
                let step = w / shortcuts.len() as f32;
                for (i, (icon, title, action)) in shortcuts.into_iter().enumerate() {
                    let hit = r.at(i as f32 * step, 0., step, SHORTCUT_HEIGHT);
                    let face = v.button_face(hit, action, false);
                    v.icon(face.at(0., 4., face.width, 26.), icon, 17., v.accent_text());
                    v.center(face.at(0., 30., face.width, 20.), title, 12., v.ink, false);
                    if v.collect_access {
                        v.labels.insert(
                            action.into(),
                            match action {
                                "history" => "Clipboard history",
                                "system:snip" => "Open Snipping Tool",
                                _ => title,
                            }
                            .into(),
                        );
                    }
                    v.button_hit(hit, action, 10.);
                }
                y += SHORTCUT_HEIGHT;
                for (index, clip) in self.clips.iter().take(4).enumerate() {
                    clip_row(
                        v,
                        r.at(0., y, w, 36.),
                        clip,
                        format!("home:clip:{index}"),
                        false,
                    );
                    y += 36.;
                }
            }
            1 => {
                self.entry(
                    v,
                    r.at(0., y, w, 36.),
                    Field::Task,
                    "Add a task",
                    "home:task",
                    "home:addTask",
                );
                y += 40.;
                if self.tasks.is_empty() {
                    v.center(r.at(0., y, w, 40.), "No tasks yet", 13., v.dim, false);
                }
                for (i, task) in self.tasks.iter().enumerate() {
                    if !visible(y) {
                        y += 39.;
                        continue;
                    }
                    let row = r.at(0., y, w - 36., 39.);
                    let action = format!("home:done:{i}");
                    let face = v.button_face(row, &action, false);
                    let check = face.at(9., 11., 17., 17.);
                    if task.done {
                        v.rect(check, 5., v.accent, 1.);
                        v.icon(
                            check,
                            '\u{e73e}',
                            11.,
                            glass_ui::style::readable(v.ink, v.accent),
                        );
                    } else {
                        v.outline(check, 5., v.dim, 0.75, 1.25);
                    }
                    if v.collect_access {
                        v.checked.insert(action.clone(), task.done);
                        v.labels.insert(action.clone(), task.text.clone());
                    }
                    v.text(
                        face.at(40., 0., face.width - 44., face.height),
                        &task.text,
                        13.,
                        if task.done { v.dim } else { v.ink },
                        false,
                    );
                    if task.done {
                        let length = glass_platform::text_width(&task.text, 13., false)
                            .min(face.width - 44.);
                        v.rect(face.at(40., face.height * 0.5, length, 1.), 0., v.dim, 0.8);
                    }
                    v.button_hit(row, action, 10.);
                    v.tool(
                        r.at(w - 32., y + 3., 32., 32.),
                        '\u{e711}',
                        format!("home:remove:{i}"),
                    );
                    y += 39.;
                }
            }
            _ => {
                if self.notes.is_empty() {
                    v.center(
                        r.at(0., y, w, 40.),
                        "You’re all caught up",
                        13.,
                        v.dim,
                        false,
                    );
                }
                for note in &self.notes {
                    if !visible(y) {
                        y += 39.;
                        continue;
                    }
                    let icon = r.at(0., y, 32., 39.);
                    match note.source {
                        "Windows" if let Some(bytes) = note.icon.as_ref().and_then(Logo::image) => {
                            v.image(icon.at(5.5, 9., 21., 21.), bytes.clone());
                        }
                        "Windows" => v.windows_mark(icon.at(7., 10., 18., 18.)),
                        "Timer" => v.icon(icon, '\u{e916}', 17., v.accent),
                        _ => v.icon(icon, '\u{ea8f}', 17., v.accent),
                    }
                    v.text(
                        r.at(40., y, w - 78., 39.),
                        note.text.as_str(),
                        13.,
                        v.ink,
                        false,
                    );
                    let action = format!("home:dismiss:{}", note.id);
                    if v.collect_access {
                        v.labels
                            .insert(action.clone(), format!("Dismiss · {}", note.text));
                    }
                    v.tool(r.at(w - 32., y + 3., 32., 32.), '\u{e711}', action);
                    y += 39.;
                }
            }
        }
        v.clip(outer);
        bounds.height
    }

    fn entry(&self, v: &mut View, r: Rect, field: Field, hint: &str, action: &str, submit: &str) {
        let active = self.field == field;
        let value = if active { self.draft.as_str() } else { "" };
        let ready = !value.trim().is_empty();
        v.rect(r, 11., v.ink, 0.065);
        if active {
            v.outline(r, 11., v.accent, 0.85, 1.);
        }
        if v.collect_access {
            v.labels.insert(
                submit.into(),
                match field {
                    Field::Event(_) => "Add event",
                    Field::Task => "Add task",
                    _ => "Add to Stash",
                }
                .into(),
            );
        }
        let field = r.at(0., 0., r.width - 36., r.height);
        v.entry_text(action, field.inset(9.), value, hint, 13.);
        v.hit(field, action);
        let add = r.at(r.width - 34., 2., 32., 32.);
        let face = v.button_face(add, submit, ready);
        v.icon(face, '\u{e710}', 14., v.accent_text());
        v.button_hit(add, submit, 9.);
    }

    fn calendar(
        &self,
        v: &mut View,
        r: Rect,
        today: Date,
        monday: bool,
        holiday: Option<&str>,
    ) -> f32 {
        let first = self.month.unwrap_or(today).shift(0);
        let selected = self.day.unwrap_or(today);
        let w = r.width;
        v.rect(r.at(0., 12., w, 1.), 0., v.ink, 0.11);
        v.text(
            r.at(0., 24., w - 151., 32.),
            format!("{} {}", first.month_name(), first.year),
            15.,
            v.ink,
            true,
        );
        let today_button = r.at(w - 140., 24., 64., 32.);
        v.rect(today_button, 10., v.accent, 0.1);
        let face = v.button_face(today_button, "home:today", false);
        v.center(face, "Today", 12.5, v.accent_text(), true);
        v.button_hit(today_button, "home:today", 10.);
        for (x, offset, glyph) in [(w - 68., -1, '\u{e76b}'), (w - 32., 1, '\u{e76c}')] {
            v.tool(
                r.at(x, 24., 32., 32.),
                glyph,
                format!("home:month:{}", first.shift(offset).key()),
            );
        }
        let width = w / 7.;
        let muted = glass_ui::style::readable(glass_ui::style::mix(v.base, v.ink, 0.58), v.base);
        let on_accent = glass_ui::style::readable(0x161614, v.accent);
        for i in 0..7 {
            let weekday = (i + if monday { 0 } else { 6 }) % 7;
            v.center(
                r.at(i as f32 * width, 60., width, 29.),
                &DAYS[weekday][..3],
                11.5,
                muted,
                true,
            );
        }
        let rows = self.weeks(today, monday);
        for i in 0..rows * 7 {
            let date = first.cell(i as i32, monday);
            let key = date.key();
            let cell = r.at(
                (i % 7) as f32 * width,
                DAYS_TOP + (i / 7) as f32 * WEEK_HEIGHT,
                width,
                WEEK_HEIGHT,
            );
            let badge = cell.at(width / 2. - 14., 0., 28., 28.);
            let action = format!("home:day:{key}");
            let hover = v.fade(&action, v.over(cell));
            if date == today {
                v.rect(badge, 14., v.accent, 1.);
            } else {
                v.rect(badge, 14., v.ink, hover * 0.1);
                if date == selected {
                    v.outline(badge, 14., v.accent, 1., 1.5);
                }
            }
            if self
                .agenda
                .get(&key)
                .is_some_and(|events| !events.is_empty())
            {
                v.rect(
                    badge.at(12., 23., 4., 4.),
                    2.,
                    if date == today {
                        on_accent
                    } else {
                        v.accent_text()
                    },
                    1.,
                );
            }
            let colour = if date == today {
                on_accent
            } else if date.month == first.month {
                v.ink
            } else {
                muted
            };
            v.center(
                cell,
                date.day.to_string(),
                13.,
                colour,
                date == today || date == selected,
            );
            if v.collect_access {
                v.labels.insert(
                    action.clone(),
                    format!(
                        "{}, {} {} {}",
                        DAYS[date.weekday()],
                        date.day,
                        date.month_name(),
                        date.year
                    ),
                );
                v.checked.insert(action.clone(), date == selected);
            }
            v.button_hit(cell, action, 14.);
        }
        let key = selected.key();
        let mut y = DAYS_TOP + rows as f32 * WEEK_HEIGHT + AGENDA_GAP;
        let events = self.agenda.get(&key).filter(|list| !list.is_empty());
        if let Some(events) = events {
            for (i, text) in events.iter().enumerate() {
                v.rect(r.at(6., y + 14., 6., 6.), 3., v.accent, 1.);
                v.text(r.at(22., y, w - 62., 34.), text, 13., v.ink, false);
                v.tool(
                    r.at(w - 32., y, 32., 32.),
                    '\u{e711}',
                    format!("home:deleteEvent:{key}:{i}"),
                );
                y += EVENT_HEIGHT;
            }
        } else if let Some(status) = holiday {
            v.center(r.at(0., y, w, 34.), status, 12., v.dim, false);
            y += EVENT_HEIGHT;
        }
        let hint = format!(
            "Add event for {}, {} {}",
            DAYS[selected.weekday()],
            selected.day,
            selected.month_name()
        );
        if v.collect_access {
            let empty = events.is_none() && holiday.is_none();
            let label = if empty {
                format!("{hint} · No events")
            } else {
                hint.clone()
            };
            v.labels.insert(format!("home:event:{key}"), label);
        }
        self.entry(
            v,
            r.at(0., y, w, 36.),
            Field::Event(selected),
            &hint,
            &format!("home:event:{key}"),
            "home:addEvent",
        );
        y + 36.
    }

    pub fn stash(&mut self, v: &mut View, r: Rect) -> f32 {
        let body = r.inset(18.);
        let outer = v.current_clip();
        let w = body.width;
        let history_width = if w > 380. { 150. } else { 76. };
        input(
            v,
            body.at(0., 0., w - 46. - history_width, 38.),
            &self.query,
            "Find in Stash",
            self.field == Field::Find,
            "home:find",
        );
        v.tool(
            body.at(w - 40. - history_width, 3., 32., 32.),
            '\u{e711}',
            "home:clear",
        );
        v.button(
            body.at(w - history_width, 3., history_width, 32.),
            if w > 380. {
                "Clipboard history"
            } else {
                "History"
            },
            "history",
            false,
        );
        let tab_width = w / FILTERS.len() as f32;
        for (i, name) in FILTERS.iter().enumerate() {
            v.button(
                body.at(i as f32 * tab_width, 50., tab_width, 34.),
                *name,
                format!("home:sort:{i}"),
                self.filter == i,
            );
        }

        let query = self.query.to_lowercase();
        let matches = self.clips.iter().enumerate().filter(|(_, clip)| {
            (self.filter == 0 || self.filter == clip.category())
                && (query.is_empty() || clip.text.to_lowercase().contains(&query))
        });
        let chosen = matches
            .clone()
            .find(|(i, _)| *i == self.selected)
            .or_else(|| matches.clone().next());
        let width = (w - 14.) * 1.3 / 2.3;
        let detail_width = w - width - 14.;
        let columns = ((detail_width - 32.) / 7.5).max(1.) as usize;
        let lines = chosen.map_or(0, |(_, clip)| clip.text.chars().count().div_ceil(columns));
        let height = (body.height - 145.).clamp(180., 380.);
        let detail = body.at(width + 14., 92., detail_width, height);
        v.rect(detail, 15., v.ink, 0.05);
        self.detail.viewport = None;
        if let Some((index, clip)) = chosen {
            self.selected = index;
            let photo_h = if clip.picture.is_some() {
                (detail.width - 24.).clamp(0., 320.) * 9. / 16.
            } else {
                44.
            };
            let content_h = 104. + photo_h + lines as f32 * 18.;
            let detail = self.detail.fit(v, detail, content_h.max(height));
            let mut center = detail.width / 2.;
            let mut y = 40. + photo_h;
            if let Some(picture) = &clip.picture {
                let width = photo_h * 16. / 9.;
                picture.draw(v, detail.at(center - width / 2., 24., width, photo_h));
                center -= 20.;
                v.tool(
                    detail.at(center + 44., detail.height - 48., 32., 32.),
                    '\u{ed63}',
                    format!("annotate:{index}"),
                );
            } else {
                clip.badge(v, detail.at(center - 21., 24., 42., 42.));
            }
            let mut text = clip.text.as_str();
            while !text.is_empty() {
                let end = text
                    .char_indices()
                    .nth(columns)
                    .map_or(text.len(), |(index, _)| index);
                v.center(
                    detail.at(16., y, detail.width - 32., 18.),
                    &text[..end],
                    13.,
                    v.ink,
                    false,
                );
                text = &text[end..];
                y += 18.;
            }
            v.tool(
                detail.at(center - 36., detail.height - 48., 32., 32.),
                if clip.kept { '\u{e77a}' } else { '\u{e718}' },
                format!("home:keep:{index}"),
            );
            v.tool(
                detail.at(center + 4., detail.height - 48., 32., 32.),
                '\u{e74d}',
                format!("home:removeClip:{index}"),
            );
        } else {
            v.center(
                body.at(0., 92., width, 54.),
                if self.clips.is_empty() {
                    "Stash is empty"
                } else {
                    "No matches"
                },
                13.,
                v.dim,
                false,
            );
            let hint = match self.filter {
                2 => "Use the picture button to import an image.",
                3 => "Enter a file path as a label. Glass won't open it.",
                4 => "Enter a colour such as #FCB483.",
                _ => "Items stay in this session only.",
            };
            v.center(detail.inset(8.), hint, 12., v.dim, false);
        }
        v.clip(outer);
        let viewport = body.at(0., 92., width, height);
        let list = self
            .list
            .fit(v, viewport, matches.clone().count() as f32 * 39.);
        let mut y = 0.;
        for (index, clip) in matches {
            if list.y + y > viewport.y + height {
                break;
            }
            if list.y + y + 38. <= viewport.y {
                y += 39.;
                continue;
            }
            let selected = chosen.is_some_and(|(i, _)| i == index);
            clip_row(
                v,
                list.at(0., y, width, 38.),
                clip,
                format!("home:pick:{index}"),
                selected,
            );
            y += 39.;
        }
        v.clip(outer);
        y = 92. + height + 14.;
        if self.clips.len() >= CLIP_LIMIT {
            v.center(body.at(0., y, w, 36.), FULL, 13., v.dim, false);
            return y + 72.;
        }
        self.entry(
            v,
            body.at(0., y, w - 38., 36.),
            Field::Clip,
            "Add text, a file path or a hex colour",
            "home:newClip",
            "home:saveClip",
        );
        v.tool(
            body.at(w - 32., y + 2., 32., 32.),
            '\u{e91b}',
            "importPicture",
        );
        y + 72.
    }
}

fn clip_row(v: &mut View, r: Rect, clip: &Clip, action: String, selected: bool) {
    let hit = r;
    let r = v.button_face(r, &action, selected);
    if let Some(picture) = &clip.picture {
        picture.draw(v, r.at(3., (r.height - 18.) / 2., 32., 18.));
    } else {
        clip.badge(v, r.at(9., (r.height - 20.) * 0.5, 20., 20.));
    }
    v.text(
        r.at(38., 0., r.width - 66., r.height),
        &clip.text,
        13.,
        v.ink,
        false,
    );
    if clip.kept {
        v.icon(
            r.at(r.width - 27., 0., 24., r.height),
            '\u{e718}',
            13.,
            v.accent,
        );
    }
    v.button_hit(hit, action, 11.);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_resume_subtracts_only_running_time_and_never_adds_time() {
        let mut saved = json!({"length":60000,"left":45000,"running":true,"saved":10000});
        let resumed = Timer::restore(&saved, 15000).unwrap();
        assert_eq!(resumed.remaining, Duration::from_secs(40));
        assert!(resumed.started.is_some());
        assert!(Timer::restore(&saved, 55000).is_none());
        assert!(Timer::restore(&saved, u64::MAX).is_none());
        assert_eq!(
            Timer::restore(&saved, 1).unwrap().remaining,
            Duration::from_secs(45)
        );
        saved["running"] = json!(false);
        let paused = Timer::restore(&saved, 9999999).unwrap();
        assert_eq!(paused.left(), Duration::from_secs(45));
        assert!(paused.started.is_none());
        assert_eq!(paused.checkpoint(10000), saved);
        saved["left"] = json!(61000);
        assert!(Timer::restore(&saved, 10000).is_none());
        assert!(Timer::restore(&Value::Null, 10000).is_none());
        let mut home = Home::default();
        home.command("home:timer:25");
        assert!(home.save().get("countdown").is_none());
        let mut stored = home.save();
        home.save_timer(&mut stored);
        let mut restored = Home::default();
        restored.restore_timer(&stored);
        assert!(restored.has_timer());
        restored.command("home:stop");
        let mut cleared = restored.save();
        restored.save_timer(&mut cleared);
        assert!(cleared.get("countdown").is_none());
    }

    #[test]
    fn stopwatch_keeps_elapsed_time_across_pauses_and_focus_extensions() {
        let mut home = Home::default();
        let start = Instant::now();
        home.command("home:timer:25");
        home.command("home:clockMode");
        home.watch.toggle(start);
        home.command("home:resetWatch");
        assert!(home.watch_running());
        assert!(!home.watch_tick(start + Duration::from_millis(73)));
        assert!(home.watch_tick(start + Duration::from_millis(101)));
        assert!(!home.watch_tick(start + Duration::from_millis(179)));
        home.watch.toggle(start + Duration::from_millis(1270));
        home.command("home:extendTimer");
        let timer = home.timer.as_ref().unwrap();
        assert_eq!(timer.length, Duration::from_secs(1800));
        assert_eq!(timer.remaining, timer.length);
        let resume = start + Duration::from_secs(60);
        home.watch.toggle(resume);
        home.watch.toggle(resume + Duration::from_millis(860));
        assert_eq!(Stopwatch::label(home.watch.elapsed), "00:00:02.1");
        home.command("home:resetWatch");
        assert!(home.watch.elapsed.is_zero());
        assert!(home.timer.is_some());
    }

    #[test]
    fn stash_only_offers_wallpaper_samples_in_preview() {
        for desktop in [false, true] {
            let rect = Rect::new(0., 0., 420., 180.);
            let mut view = View::new(420., 180., (-1., -1.), false);
            view.layer("stash", rect);
            Home::default().tab_body(&mut view, rect, 0, desktop);
            let has = |action| view.hits.iter().any(|hit| hit.action == action);
            assert_eq!(has("system:snip"), desktop);
            assert_eq!(has("sampleShot"), !desktop);
            assert!(has("history") && has("importPicture"));
        }
    }

    #[test]
    fn revocation_removes_only_session_alerts() {
        let mut home = Home::default();
        home.notify_from("Timer", "Timer expired");
        home.windows_alert_with_icon("New notification · Editor", Some(Logo::default()));
        assert_eq!(home.notes[0].source, "Windows");
        assert!(home.notes[0].icon.is_some());
        home.clear_windows_alerts();
        assert_eq!(home.notes.len(), 1);
        assert_eq!(home.notes[0].text, "Timer expired");
        assert_eq!(home.notes[0].source, "Timer");
        assert!(home.notes[0].icon.is_none());
    }

    #[test]
    fn a_new_notice_does_not_retarget_the_previous_dismiss_button() {
        let mut home = Home::default();
        home.windows_alert_with_icon("First", None);
        let action = format!("home:dismiss:{}", home.notes[0].id);
        home.notify("Another");
        home.command(&action);
        home.command(&action);
        assert_eq!(home.notes.len(), 1);
        assert_eq!(home.notes[0].text, "Another");
        home.command(&format!("home:dismiss:{}", home.notes[0].id));
        assert!(home.notes.is_empty());
    }

    #[test]
    fn active_fields_guard_unicode_limits_and_calendar_destination() {
        let mut home = Home::default();
        home.command("home:minutes:25");
        assert!(home.replace_field("home:minutes:25", "999"));
        assert!(!home.replace_field("home:minutes:25", "1000"));
        assert!(!home.replace_field("home:minutes:25", "-2"));
        assert_eq!(home.field_text("home:minutes:25"), Some("999"));
        assert!(!home.focus_date("2027-02-29"));
        assert!(home.focus_date("2028-02-29"));
        assert_eq!(
            home.active_field().as_deref(),
            Some("home:event:2028-02-29")
        );
        assert!(!home.replace_field("home:event:2028-02-28", "Stale"));
        assert!(!home.replace_field("home:event:2028-02-29", "two\nlines"));
        let value = "🧪".repeat(140);
        assert!(home.replace_field("home:event:2028-02-29", &value));
        home.key('x');
        home.key('\r');
        assert_eq!(home.agenda()["2028-02-29"], [value]);
        home.command("home:blur");
        assert!(home.active_field().is_none());
        assert!(!home.replace_field("home:event:2028-02-29", "Stale"));
    }

    fn enter(home: &mut Home, action: &str, text: &str) {
        home.command(action);
        for c in text.chars() {
            home.key(c);
        }
        home.key('\r');
    }

    #[test]
    fn seek_progress_and_thumb_match_the_white_play_button() {
        use glass_ui::view::Paint;
        for base in [0x161619, 0xf7f7f7] {
            let mut v = View::new(240., 30., (-1., -1.), false);
            v.base = base;
            v.accent = 0xffcc00;
            timeline(&mut v, Rect::new(10., 0., 200., 30.), 25, 100, true);
            let items = &v.layers[0].items;
            for rect in [Rect::new(10., 13., 50., 4.), Rect::new(52.5, 7.5, 15., 15.)] {
                assert!(
                    items.iter().any(|item| item.rect == rect
                        && matches!(item.paint, Paint::Fill(_, 0xffffff, 1.)))
                );
            }
        }
    }

    #[test]
    fn timeline_only_accepts_seeks_with_a_known_duration_and_permission() {
        let mut view = View::new(420., 93., (0., 0.), false);
        let row = Rect::new(11., 62., 398., 20.);
        timeline(&mut view, row, 61, 0, true);
        timeline(&mut view, row, 61, 120, false);
        assert!(view.hits.is_empty());
        timeline(&mut view, row, 150, 120, true);
        assert_eq!(view.hits[0].action, "seek");
        assert!(view.hits[0].rect.contains(210., 72.));
        assert_eq!(timecode(3605), "60:05");
    }

    fn fixture_time() -> LocalTime {
        LocalTime {
            year: 2026,
            month: 12,
            day: 30,
            hour: 9,
            minute: 47,
            second: 0,
        }
    }

    fn fixture_track() -> Track {
        Track {
            title: "The shape of sound".into(),
            artist: "Morning radio".into(),
            source: "Spotify.exe".into(),
            position: 101,
            duration: 238,
            can_seek: true,
            playing: true,
            artwork: None,
            tint: Some(0x137956),
            can_previous: true,
            can_next: true,
            can_toggle: true,
        }
    }

    #[test]
    #[ignore = "offscreen Home panel with synthetic account and media"]
    fn render_home_panel() {
        let now = fixture_time();
        let cases = [
            ("Dark", "stash"),
            ("Light", "tasks"),
            ("Afterglow", "notifications"),
        ];
        let mut v = View::new(1400., 768., (-1., -1.), false);
        let mut bottom = 0_f32;
        for (i, (theme, tab)) in cases.into_iter().enumerate() {
            let mut settings = Settings::default();
            settings.set_text("theme", theme);
            settings.set_text("name", "Alex");
            let mut home = Home::default();
            home.command(&format!("home:{tab}"));
            let track = (tab != "notifications").then(fixture_track);
            if tab == "tasks" {
                enter(&mut home, "home:task", "Review the prototype");
                home.command("home:timer:25");
                home.command("home:pause");
                home.agenda
                    .insert("2026-12-30".into(), vec!["Design review".into()]);
            }
            if tab == "notifications" {
                home.notify("Timer complete");
                home.command("home:clockMode");
            }
            let height = home.height(&settings, track.as_ref(), &now);
            bottom = bottom.max(height);
            crate::settings::colours::apply(&settings, &mut v);
            let bounds = Rect::new(i as f32 * 472., 0., 456., height);
            v.rect(bounds, 24., v.base, 1.);
            v.outline(bounds.inset(0.5), 24., v.ink, 0.14, 1.);
            assert_eq!(
                height,
                home.draw(&mut v, bounds, &settings, track.as_ref(), None, &now)
            );
        }
        assert_eq!(v.layers.len(), 1);
        let pixels =
            glass_platform::render_fixture(&v.layers[0].items, 1400, bottom as u32).unwrap();
        assert_eq!(pixels.len(), 1400 * bottom as usize * 4);
        if let Some(path) = std::env::var_os("GLASS_HOME_FIXTURES") {
            std::fs::write(std::path::Path::new(&path).join("home-panels.bgra"), pixels).unwrap();
        }
    }

    #[test]
    fn home_sections_fit_with_distinct_controls_across_themes() {
        use crate::settings::{Kind, PAGES};
        let mut settings = Settings::default();
        let page = PAGES.iter().position(|&p| p == "Appearance").unwrap();
        let row = settings
            .rows(page)
            .into_iter()
            .find(|r| r.key == "theme")
            .unwrap();
        let Kind::Choice(themes) = row.kind else {
            panic!("missing theme picker")
        };
        let mut home = Home::default();
        let mut now = fixture_time();
        let mut track = fixture_track();
        track.title = "Long title ".repeat(18);
        track.artist = "Artist ".repeat(32);
        home.local_audio = true;
        for &theme in themes {
            settings.set_text("theme", theme);
            settings.set_text("clock", "12 h seconds");
            for &(tab, _) in &TABS {
                home.command(&format!("home:{tab}"));
                for (year, month, day) in
                    [(2026, 8, 1), (2027, 2, 18), (2028, 2, 29), (2026, 12, 25)]
                {
                    (now.year, now.month, now.day) = (year, month, day);
                    let h = home.height(&settings, Some(&track), &now);
                    let mut v = View::new(456., h, (-1., -1.), true);
                    crate::settings::colours::apply(&settings, &mut v);
                    let bounds = Rect::new(0., 0., 456., h);
                    v.collect_access = true;
                    v.title_speed = Some(24.);
                    let drawn = home.draw(&mut v, bounds, &settings, Some(&track), None, &now);
                    assert_eq!(h, drawn, "{theme} {tab}");
                    for (i, hit) in v.hits.iter().enumerate() {
                        let r = hit.rect;
                        assert!(
                            r.x >= 0.
                                && r.y >= 0.
                                && r.x + r.width <= bounds.width + 0.01
                                && r.y + r.height <= h,
                            "{theme} {}",
                            hit.action
                        );
                        for other in &v.hits[..i] {
                            let overlap = r.intersection(other.rect);
                            assert!(
                                overlap.height <= 0.01 || overlap.width <= 0.01,
                                "{theme} {tab} {} overlaps {}",
                                hit.action,
                                other.action
                            );
                        }
                    }
                    for cmd in [
                        "player",
                        "loadAudio",
                        "stopAudio",
                        "play",
                        "next",
                        "prev",
                        "seek",
                        "home:focus",
                        "home:today",
                        "home:addEvent",
                    ] {
                        assert_eq!(
                            v.hits.iter().filter(|h| h.action == cmd).count(),
                            1,
                            "{theme} {cmd}"
                        );
                    }
                    assert_eq!(v.checked.get("home:focus"), Some(&false));
                }
            }
        }
    }

    #[test]
    fn home_player_respects_volume_only_and_live_sources() {
        let home_settings = Settings::default();
        let now = fixture_time();
        let mut home = Home::default();
        let mut track = fixture_track();
        track.duration = 0;
        track.can_seek = false;
        for voice in [false, true] {
            if voice {
                track.source = "Discord".into();
                track.can_toggle = false;
                track.can_previous = false;
                track.can_next = false;
            }
            let height = home.height(&home_settings, Some(&track), &now);
            let mut v = View::new(456., height, (-1., -1.), false);
            let volume = Volume {
                percent: 42,
                muted: false,
            };
            home.draw(
                &mut v,
                Rect::new(0., 0., 456., height),
                &home_settings,
                Some(&track),
                Some(volume),
                &now,
            );
            let has = |cmd| v.hits.iter().any(|h| h.action == cmd);
            assert!(has("player") && !has("seek"));
            assert_eq!(has("play"), !voice);
            assert_eq!(has("appLevel"), voice);
            assert_eq!(has("playerMute"), voice);
        }
    }

    #[test]
    fn home_height_tracks_visible_sections_calendar_weeks_and_events() {
        let now = LocalTime {
            year: 2026,
            month: 12,
            day: 26,
            hour: 12,
            minute: 34,
            second: 0,
        };
        let mut settings = Settings::default();
        let mut home = Home::default();
        home.agenda
            .insert("2026-12-26".into(), vec!["One".into(), "Two".into()]);
        for key in [
            "media",
            "monday",
            "notifications",
            "stash",
            "tasks",
            "timer",
            "calendar",
        ] {
            let h = home.height(&settings, None, &now);
            let mut view = View::new(456., h, (-1., -1.), false);
            assert_eq!(
                h,
                home.draw(
                    &mut view,
                    Rect::new(0., 0., 456., h),
                    &settings,
                    None,
                    None,
                    &now
                )
            );
            settings.toggle(key);
        }
    }

    #[test]
    fn untimed_player_keeps_home_link_clear_of_available_controls() {
        use glass_ui::view::Paint;
        let track = Track {
            title: "Live stream".into(),
            artist: String::new(),
            source: "Firefox.exe".into(),
            position: 0,
            duration: 0,
            can_seek: false,
            playing: false,
            artwork: None,
            tint: None,
            can_previous: false,
            can_next: true,
            can_toggle: true,
        };
        assert_eq!(Home::player_height(Some(&track)), 116.);
        let mut view = View::new(420., 116., (0., 0.), false);
        let summary = Home::default().player(
            &mut view,
            Rect::new(0., 0., 420., 116.),
            Some(&track),
            &Settings::default(),
        );
        assert_eq!(summary, Rect::new(12., 12., 92., 92.));
        assert!(summary.contains(30., 24.));
        assert!(
            view.hits
                .iter()
                .all(|h| h.rect.x > summary.x + summary.width)
        );
        assert_eq!(
            view.hits
                .iter()
                .map(|h| h.action.as_str())
                .collect::<Vec<_>>(),
            ["loadAudio", "play", "next"]
        );
        assert!(
            view.layers[0].items.iter().any(|item| {
                matches!(&item.paint, Paint::Text {value, ..} if value == "Firefox")
            })
        );
        assert!(
            view.layers[0]
                .items
                .iter()
                .any(|item| matches!(item.paint, Paint::Fill(16., 0xffffff, 1.)))
        );
        let long_artist = Track {
            artist: "\u{1f3b5}".repeat(150),
            ..track
        };
        let mut view = View::new(420., 116., (0., 0.), true);
        view.title_speed = Some(24.);
        view.layer("player", Rect::new(0., 0., 420., 116.));
        Home::default().player(
            &mut view,
            Rect::new(0., 0., 420., 116.),
            Some(&long_artist),
            &Settings::default(),
        );
        let labels = &view.layers[0].titles;
        assert_eq!(labels.len(), 2);
        assert_eq!(labels[1].text.chars().count(), 128);
    }

    #[test]
    fn drag_preview_wins_over_the_session_position_until_release() {
        use glass_ui::view::Paint;
        let track = Track {
            title: "Track".into(),
            artist: String::new(),
            source: "Player".into(),
            position: 10,
            duration: 120,
            can_seek: true,
            playing: true,
            artwork: None,
            tint: Some(0x2064ef),
            can_previous: false,
            can_next: false,
            can_toggle: true,
        };
        let mut home = Home::default();
        for (preview, expected) in [(Some(65), "1:05"), (None, "0:10")] {
            home.seek_preview = preview;
            let height = Home::player_height(Some(&track));
            assert_eq!(height, 116.);
            let mut view = View::new(420., height, (0., 0.), false);
            home.player(
                &mut view,
                Rect::new(0., 0., 420., height),
                Some(&track),
                &Settings::default(),
            );
            assert!(matches!(
                view.layers[0].items[0].paint,
                Paint::Gradient(18., 0x2064ef, 0.26, 0.07)
            ));
            assert!(view.layers[0].items.iter().any(|item| {
                matches!(&item.paint, Paint::Text {value, ..} if value == expected)
            }));
        }
    }

    #[test]
    fn local_audio_can_be_released_while_metadata_is_missing() {
        let home = Home {
            local_audio: true,
            ..Home::default()
        };
        let mut view = View::new(420., 69., (0., 0.), false);
        home.player(
            &mut view,
            Rect::new(0., 0., 420., 69.),
            None,
            &Settings::default(),
        );
        assert!(view.hits.iter().any(|h| h.action == "stopAudio"));
        assert!(!view.hits.iter().any(|h| h.action == "seek"));
    }

    #[test]
    fn countdown_pauses_and_expires_once() {
        let mut home = Home::default();
        enter(&mut home, "home:minutes:25", "9\u{8}2");
        home.command("home:pause");
        assert_eq!(
            home.timer.as_ref().unwrap().length,
            Duration::from_secs(120)
        );
        assert!(home.timer().unwrap().2);
        home.command("home:pause");
        assert!(!home.timer().unwrap().2);
        home.timer.as_mut().unwrap().remaining = Duration::ZERO;
        assert!(home.tick());
        assert!(!home.tick());
        assert!(home.timer().is_none());
    }

    #[test]
    fn tasks_persist_without_session_content_and_agenda_is_shared() {
        let mut home = Home::default();
        enter(&mut home, "home:task", "   ");
        enter(&mut home, "home:task", " task ");
        home.command("home:done:0");
        enter(&mut home, "home:event:2028-02-29", "meeting");
        enter(&mut home, "home:newClip", "local only");
        home.notify("temporary");
        let mut restored = Home::default();
        restored.restore(&home.save());
        restored.set_agenda(home.agenda());
        assert_eq!(restored.tasks.len(), 1);
        assert_eq!(restored.tasks[0].text, "task");
        assert!(restored.tasks[0].done);
        assert!(restored.notes.is_empty() && restored.clips.is_empty());
        assert_eq!(restored.agenda()["2028-02-29"], ["meeting"]);
        restored.command("home:deleteEvent:2028-02-29:0");
        assert!(restored.agenda().is_empty());
    }

    #[test]
    fn typed_paths_and_colours_are_inert_session_labels() {
        let mut home = Home::default();
        enter(&mut home, "home:newClip", "#0Ba");
        enter(&mut home, "home:newClip", r"X:\Example\report.txt");
        enter(&mut home, "home:newClip", "plain words");
        assert_eq!(home.clips[2].swatch(), Some(0x00bbaa));
        assert_eq!(home.clips[1].category(), 3);
        assert_eq!(home.clips[0].category(), 1);
        let mut view = View::new(760., 560., (0., 0.), false);
        home.command("home:sort:4");
        home.stash(&mut view, Rect::new(0., 0., 760., 560.));
        assert!(view.hits.iter().any(|hit| hit.action == "home:pick:2"));
        assert!(view.hits.iter().any(|hit| hit.action == "history"));
        assert!(!view.hits.iter().any(|hit| hit.action == "home:pick:1"));
        assert_eq!(home.save(), Home::default().save());
    }

    #[test]
    fn calendar_wheel_accumulates_inside_grid_and_preserves_the_chosen_day() {
        let today = Date::new(2026, 12, 29).unwrap();
        let mut home = Home {
            calendar_area: Some((Rect::new(0., 0., 300., 200.), today)),
            day: Some(today),
            ..Home::default()
        };
        assert!(!home.scroll(-1., 5., 240.));
        assert!(home.scroll(-0.5, 5., 80.));
        assert_eq!(home.month, None);
        assert!(home.scroll(-0.5, 5., 80.));
        assert_eq!(home.month, Date::new(2027, 1, 1));
        assert!(home.scroll(1., 5., 80.));
        assert_eq!(home.month, Date::new(2026, 12, 1));
        assert_eq!(home.day, Some(today));
        home.reset_scroll();
        assert!(!home.scroll(-1., 5., 80.));
    }

    #[test]
    fn stash_results_scroll_separately_from_details_and_entry() {
        let mut home = Home::default();
        for i in 0..30 {
            enter(&mut home, "home:newClip", &format!("Entry {i}"));
        }
        let mut view = View::new(760., 560., (0., 0.), false);
        let area = Rect::new(0., 0., 760., 560.);
        view.clip(Some(area));
        assert!(home.stash(&mut view, area) <= area.height);
        assert_eq!(view.current_clip(), Some(area));
        assert!(home.scroll(-1., 40., 160.));
        assert!(!home.scroll(-1., 40., 30.));
        assert!(home.list.offset > 0.);
        assert_eq!(home.detail.offset, 0.);
        home.command("home:sort:2");
        assert_eq!(home.list.offset, 0.);
    }

    #[test]
    fn filtering_keeps_original_clip_indices_and_limits_text() {
        let mut home = Home::default();
        enter(&mut home, "home:newClip", "First");
        enter(&mut home, "home:newClip", &"x".repeat(501));
        assert_eq!(home.clips[0].text.len(), 500);
        enter(&mut home, "home:find", "FIRST");
        let mut view = View::new(760., 600., (0., 0.), false);
        home.stash(&mut view, Rect::new(0., 0., 760., 600.));
        assert!(view.hits.iter().any(|hit| hit.action == "home:keep:1"));
        home.command("home:keep:1");
        assert_eq!(home.clips[0].text, "First");
        home.command("home:clearClips");
        assert!(home.clips.is_empty());
    }
}
