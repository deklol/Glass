mod cards;
pub(crate) mod folders;

use crate::{
    desktop::Desktop,
    settings::{PAGES, WALLPAPERS},
    widgets::calendar::{DAYS, Date},
};
use glass_ui::view::{Key, Rect, View};
use std::{borrow::Cow, sync::Arc};

const ROW: f32 = 50.;
const FOOT: f32 = 66.;
const CHROME: f32 = 2. * 18. + 48. + 12. + FOOT;
const RESULTS: f32 = 380.;
const GUTTER: f32 = 8.;
const CAPTION: f32 = 26.36;
const LETTER: f32 = 29.;
const ENTRY: f32 = 42.;
const TILE: f32 = 89.;

fn calculate(query: &str) -> Option<String> {
    let (i, op) = query
        .char_indices()
        .skip(1)
        .find(|(_, c)| "+-*/".contains(*c))?;
    let number = |part: &str| {
        let part = part.trim();
        let unsigned = part.strip_prefix('-').unwrap_or(part);
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
        let valid = match unsigned.split_once('.') {
            Some((integer, fraction)) => digits(integer) && digits(fraction),
            None => digits(unsigned),
        };
        if !valid {
            return None;
        }
        part.parse::<f64>().ok().filter(|v| v.is_finite())
    };
    let a = number(&query[..i])?;
    let b = number(&query[i + 1..])?;
    let result = match op {
        '+' => a + b,
        '-' => a - b,
        '*' => a * b,
        '/' if b == 0. => return Some("Cannot divide by zero".into()),
        '/' => a / b,
        _ => return None,
    };
    result.is_finite().then(|| {
        if result == 0. {
            "0".into()
        } else {
            result.to_string()
        }
    })
}

fn date_answer(query: &str, today: Date) -> Option<String> {
    let query = query.trim();
    if let Some(value) = query.strip_suffix("today")
        && let Some(date) = value.trim_end().strip_suffix('-')
    {
        let date = Date::parse(date.trim())?;
        let days = date.epoch_days() - today.epoch_days();
        return Some(format!(
            "{days} {}",
            if days.abs() == 1 { "day" } else { "days" }
        ));
    }
    let offset = query.strip_prefix("today")?.trim();
    let date = if offset.is_empty() {
        today
    } else {
        let sign = match offset.as_bytes()[0] {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
        };
        let value = offset[1..].trim();
        if !value.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let days = value.parse::<i32>().ok().filter(|n| *n <= 36_525)?;
        today.add_days(sign * days)?
    };
    Some(format!(
        "{} {} {} {}",
        DAYS[date.weekday()],
        date.day,
        date.month_name(),
        date.year
    ))
}

fn timer_minutes(duration: &str) -> Option<i32> {
    let digits = |s: &str| {
        (s.len() <= 3 && s.bytes().all(|c| c.is_ascii_digit()))
            .then(|| s.parse::<i32>().ok())
            .flatten()
    };
    let (hours, minutes) = if let Some((h, m)) = duration.split_once(':') {
        let m = m.strip_suffix(":00").unwrap_or(m);
        if m.len() != 2 {
            return None;
        }
        (digits(h)?, digits(m)?)
    } else if let Some((h, rest)) = duration.split_once('h') {
        let minutes = if rest.is_empty() {
            0
        } else {
            let m = rest.trim_start();
            digits(m.strip_suffix('m').unwrap_or(m))?
        };
        if let Some((whole, fraction)) = h.split_once('.') {
            if !rest.is_empty() {
                return None;
            }
            let base = if whole.is_empty() {
                0
            } else {
                digits(whole)? * 60
            };
            let numerator = digits(fraction)? * 60;
            let divisor = 10_i32.pow(fraction.len() as u32);
            let total = base + numerator / divisor;
            return (numerator % divisor == 0 && (1..=999).contains(&total)).then_some(total);
        }
        (digits(h)?, minutes)
    } else {
        return digits(duration.strip_suffix('m').unwrap_or(duration));
    };
    let total = hours * 60 + minutes;
    (minutes < 60 && (1..=999).contains(&total)).then_some(total)
}

fn timer(query: &str, default_minutes: i32) -> Option<Row> {
    let minutes = match timer_minutes(query.strip_prefix("timer ")?)? {
        0 => default_minutes.clamp(1, 999),
        n => n,
    };
    Some(Row::action(
        format!("Timer · {minutes} min"),
        format!("home:timer:{minutes}"),
    ))
}

#[derive(Clone, Copy, PartialEq)]
enum Files {
    Off,
    Preview,
    Explorer,
}

impl Files {
    fn for_start(d: &Desktop) -> Self {
        if !d.cfg.enabled("files") {
            Self::Off
        } else if d.overlay {
            Self::Explorer
        } else {
            Self::Preview
        }
    }
}

pub(super) fn matches_query(text: &str, lower: &str) -> bool {
    if lower.is_empty() {
        return true;
    }
    if text.is_ascii() {
        return text
            .as_bytes()
            .windows(lower.len())
            .any(|part| part.eq_ignore_ascii_case(lower.as_bytes()));
    }
    text.to_lowercase().contains(lower)
}

struct Action {
    title: String,
    command: String,
}

// A broad match can have thousands of programs but only a few other actions.
enum Row {
    Program(usize),
    Action(Box<Action>),
}

impl Row {
    fn action(title: String, command: String) -> Self {
        Self::Action(Box::new(Action { title, command }))
    }

    fn title<'a>(&'a self, apps: &'a [String]) -> &'a str {
        match self {
            Self::Program(index) => &apps[*index],
            Self::Action(action) => &action.title,
        }
    }

    fn command(&self) -> Cow<'_, str> {
        match self {
            Self::Program(index) => format!("launch:{index}").into(),
            Self::Action(action) => action.command.as_str().into(),
        }
    }
}

fn search<'a>(
    q: &'a str,
    apps: &'a [String],
    files: Files,
    default_minutes: i32,
) -> impl Iterator<Item = Row> + 'a {
    let answer = calculate(q).map(|answer| {
        let action = format!("answer:{answer}");
        Row::action(answer, action)
    });
    let programs = apps
        .iter()
        .enumerate()
        .filter(move |(_, name)| {
            matches_query(name, q)
                || matches!(q, "cmd" | "cmd.exe") && name.eq_ignore_ascii_case("Command Prompt")
                || q == "powershell.exe" && name.eq_ignore_ascii_case("Windows PowerShell")
        })
        .map(|(i, _)| Row::Program(i));
    let pictures = WALLPAPERS
        .iter()
        .filter(move |_| files == Files::Preview)
        .map(|name| (format!("{name}.jpg"), name))
        .filter(move |(file, _)| matches_query(file, q))
        .map(|(file, name)| Row::action(file, format!("picture:{name}")));
    const PREFIX: &str = "settings ";
    let mut label = PREFIX.to_owned();
    let pages = PAGES
        .into_iter()
        .filter(move |page| {
            label.truncate(PREFIX.len());
            label.push_str(page);
            matches_query(&label, q)
        })
        .map(|page| Row::action(page.into(), format!("settings:{page}")));
    answer
        .into_iter()
        .chain(timer(q, default_minutes))
        .chain(programs)
        .chain(pictures)
        .chain(pages)
        .chain(
            (files == Files::Explorer && !q.trim().is_empty())
                .then(|| Row::action("Search files in Explorer".into(), "searchFiles".into())),
        )
}

#[derive(Default)]
pub(crate) struct Search {
    query: String,
    options: Option<(Files, i32, bool)>,
    today: Option<Date>,
    rows: Vec<Row>,
    alphabet: Option<Alphabet>,
    pub(crate) pin_slots: Option<Arc<[usize]>>,
    folder_rows: Option<Vec<usize>>,
    list_height: f32,
    highlighted: Option<usize>,
}

// Only catalogue indices survive between frames. Appending a browsed executable
// can break alphabetical order, but launch and menu actions must keep their IDs.
struct Alphabet {
    indices: Vec<usize>,
    sections: Vec<Section>,
}

struct Section {
    label: char,
    first: usize,
    top: f32,
}

fn initial(name: &str) -> char {
    name.trim_start()
        .chars()
        .next()
        .filter(|c| c.is_alphabetic())
        .and_then(|c| c.to_uppercase().next())
        .unwrap_or('#')
}

impl Alphabet {
    fn new(apps: &[String]) -> Self {
        let mut indices: Vec<_> = (0..apps.len()).collect();
        let folded = |i: usize| apps[i].trim_start().chars().flat_map(char::to_lowercase);
        indices.sort_unstable_by(|&a, &b| {
            initial(&apps[a])
                .cmp(&initial(&apps[b]))
                .then_with(|| folded(a).cmp(folded(b)))
                .then_with(|| a.cmp(&b))
        });
        let mut sections = Vec::<Section>::new();
        for (i, &index) in indices.iter().enumerate() {
            let letter = initial(&apps[index]);
            if sections.last().is_none_or(|prior| prior.label != letter) {
                sections.push(Section {
                    label: letter,
                    first: i,
                    top: sections.len() as f32 * LETTER + i as f32 * ENTRY,
                });
            }
        }
        Self { indices, sections }
    }

    fn top(&self, index: usize) -> f32 {
        let headers = self.sections.partition_point(|s| s.first <= index);
        index as f32 * ENTRY + headers as f32 * LETTER
    }
}

impl Search {
    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn command(&self, selected: usize) -> Option<String> {
        self.rows
            .get(selected)
            .map(|row| row.command().into_owned())
    }
}

// Desktop::set_apps discards the indices even if the replacement has the same length.
pub(crate) fn prepare_search(d: &mut Desktop) {
    if !d.start_page.root() {
        folders::prepare(d);
        return;
    }
    let query = d.query.trim();
    if query.is_empty() {
        if d.cfg.text("startView") == "List" && d.cfg.enabled("allApps") && !d.apps.is_empty() {
            if d.start_search.alphabet.is_none() {
                d.start_search = Search {
                    alphabet: Some(Alphabet::new(&d.apps)),
                    ..Default::default()
                };
            }
        } else if d.start_search.alphabet.is_some() || d.start_search.options.is_some() {
            d.start_search = Search::default();
        }
        if d.cfg.enabled("showPinned") && d.start_search.pin_slots.is_none() {
            d.start_search.pin_slots = Some(folders::slots(d).into());
        }
        return;
    }
    let options = (Files::for_start(d), d.cfg.number("focus"), d.overlay);
    let today = Date::new(d.time.year, d.time.month, d.time.day);
    let cache = &mut d.start_search;
    cache.alphabet = None;
    cache.highlighted = None;
    if cache.query == query && cache.options == Some(options) && cache.today == today {
        return;
    }
    cache.today = today;
    query.clone_into(&mut cache.query);
    cache.options = Some(options);
    cache.rows.clear();
    let lower = query.to_lowercase();
    if let Some(answer) = today.and_then(|date| date_answer(&lower, date)) {
        let command = format!("answer:{answer}");
        cache.rows.push(Row::action(answer, command));
    }
    let aliases = if d.overlay && !d.apps.is_empty() {
        glass_platform::catalog::executable_matches(query, &d.apps)
    } else {
        Vec::new()
    };
    cache.rows.extend(aliases.iter().copied().map(Row::Program));
    if d.overlay && lower.len() >= 2 {
        cache.rows.extend(
            super::menu::START_TOOLS
                .iter()
                .filter(|(name, _, _)| {
                    matches_query(name, &lower) && d.apps.position(name).is_none()
                })
                .map(|&(name, _, cmd)| Row::action(name.into(), cmd.into())),
        );
    }
    cache.rows.extend(
        search(&lower, &d.apps, options.0, options.1)
            .filter(|row| !matches!(row, Row::Program(i) if aliases.binary_search(i).is_ok())),
    );
}

pub(crate) fn app_menu(d: &mut Desktop) -> bool {
    prepare_search(d);
    let Some(&Row::Program(index)) = d.start_search.rows.get(d.selected) else {
        return false;
    };
    open_app_menu(d, index)
}

fn open_app_menu(d: &mut Desktop, index: usize) -> bool {
    let key = format!("launch:{index}");
    let mut hits = d
        .actions
        .iter()
        .skip(d.focus_base)
        .filter(|hit| hit.action == key);
    // Search also has an Open button. In the list, pinned copies come first.
    let target = if d.start_search.alphabet.is_some() {
        hits.next_back()
    } else {
        hits.next()
    };
    let Some(anchor) = target.map(|hit| hit.rect) else {
        return false;
    };
    d.menu_scroll = 0.;
    d.focus = None;
    d.menu = Some((key, anchor.x + anchor.width, anchor.y));
    true
}

pub(crate) fn navigate_list(d: &mut Desktop, key: Key) -> bool {
    if !d.start_page.root() {
        return folders::navigate(d, key);
    }
    if !d.query.trim().is_empty() || !matches!(key, Key::Up | Key::Down | Key::Enter | Key::Right) {
        return false;
    }
    prepare_search(d);
    let Some(alphabet) = &d.start_search.alphabet else {
        return false;
    };
    let current = d.start_search.highlighted;
    if matches!(key, Key::Enter | Key::Right) {
        let Some(i) = current else { return false };
        let index = alphabet.indices[i];
        if key == Key::Right {
            return open_app_menu(d, index);
        }
        d.command(&format!("launch:{index}"));
        return true;
    }
    let last = alphabet.indices.len() - 1;
    let selected = match (current, key) {
        (Some(i), Key::Up) => i.saturating_sub(1),
        (Some(i), _) => (i + 1).min(last),
        (None, Key::Up) => last,
        _ => 0,
    };
    let mut top = alphabet.top(selected);
    List::new(d).layout(list_screen(d, d.size.0), |title, offset, _, _, _| {
        if title == "All apps" {
            top += offset + CAPTION;
        }
    });
    let viewport = d.start_search.list_height.max(ENTRY);
    let min = (top + ENTRY - viewport).max(0.);
    let max = if selected == 0 {
        min
    } else {
        (top - LETTER).max(min)
    };
    d.scroll = d.scroll.clamp(min, max);
    d.start_search.highlighted = Some(selected);
    true
}

fn indices(apps: &crate::desktop::AppNames, names: &[String], limit: usize) -> Vec<usize> {
    let mut items = Vec::new();
    for name in names {
        if items.len() == limit {
            break;
        }
        if let Some(i) = apps.position(name)
            && !items.contains(&i)
        {
            items.push(i);
        }
    }
    items
}

fn columns(screen: f32) -> usize {
    if screen <= 680. { 4 } else { 6 }
}

pub(crate) fn show_all(d: &mut Desktop) {
    let list = List::new(d);
    if list.cards && list.all != 0 {
        d.scroll = (cards::height(list.pinned.len()) + 16.).min(d.max_scroll);
        d.start_search.highlighted = None;
    }
}

struct List {
    cards: bool,
    pinned: Arc<[usize]>,
    recent: Vec<usize>,
    all: usize,
    alphabet_height: Option<f32>,
}

impl List {
    fn new(d: &Desktop) -> Self {
        Self {
            cards: cards::enabled(d),
            pinned: if d.cfg.enabled("showPinned") {
                d.start_search
                    .pin_slots
                    .clone()
                    .unwrap_or_else(|| folders::slots(d).into())
            } else {
                Arc::default()
            },
            recent: indices(
                &d.apps,
                &d.pins.recent,
                if d.cfg.enabled("recent") {
                    if cards::enabled(d) { 9 } else { 4 }
                } else {
                    0
                },
            ),
            all: if d.cfg.enabled("allApps") {
                d.apps.len()
            } else {
                0
            },
            alphabet_height: d
                .start_search
                .alphabet
                .as_ref()
                .map(|a| a.top(a.indices.len())),
        }
    }

    // Share the caption, row and gap measurements between placement and drawing.
    fn layout(
        &self,
        screen: f32,
        mut section: impl FnMut(&str, f32, usize, usize, &[usize]),
    ) -> f32 {
        let mut height = if self.cards {
            cards::height(self.pinned.len())
        } else {
            0.
        };
        for (title, count, indices) in [
            ("Pinned", self.pinned.len(), self.pinned.as_ref()),
            ("Recent", self.recent.len(), self.recent.as_slice()),
            ("All apps", self.all, &[][..]),
        ] {
            if count == 0 || self.cards && title != "All apps" {
                continue;
            }
            height += if height == 0. { 3. } else { 16. };
            let recent = title == "Recent";
            let cols = if recent { 2 } else { columns(screen) };
            section(title, height, count, cols, indices);
            if title == "All apps"
                && let Some(full_height) = self.alphabet_height
            {
                height += CAPTION + full_height;
                continue;
            }
            let rows = count.div_ceil(cols) as f32;
            height += CAPTION
                + if recent {
                    rows * (ROW + 3.) - 3.
                } else {
                    rows * TILE
                };
        }
        height
    }
}

fn nominal_width(d: &Desktop) -> f32 {
    let search = d.start_page.root() && !d.query.trim().is_empty();
    match d.cfg.text("startSize") {
        "Compact" => {
            if search {
                680.
            } else {
                496.
            }
        }
        "Large" => {
            if search {
                920.
            } else {
                784.
            }
        }
        _ => {
            if search {
                800.
            } else {
                640.
            }
        }
    }
}

fn list_screen(d: &Desktop, screen: f32) -> f32 {
    if d.cfg.text("startSize") == "Compact" {
        screen.min(680.)
    } else {
        screen
    }
}

fn height_limits(d: &Desktop) -> (f32, f32) {
    match d.cfg.text("startSize") {
        "Compact" => (390., 310.),
        "Large" => (675., 510.),
        _ if cards::enabled(d) => (cards::height(8), RESULTS),
        _ => (535., RESULTS),
    }
}

pub fn size(d: &Desktop, screen: f32) -> (f32, f32) {
    let query = d.query.trim();
    let height = if !d.start_page.root() {
        folders::height(d)
    } else if query.is_empty() {
        List::new(d)
            .layout(list_screen(d, screen), |_, _, _, _, _| {})
            .min(height_limits(d).0)
    } else if d.start_search.rows.is_empty() {
        78.
    } else {
        height_limits(d).1
    };
    (nominal_width(d), (CHROME + height).ceil())
}

fn reveal(index: usize, viewport: f32, scroll: f32) -> f32 {
    let top = index as f32 * ROW;
    scroll.clamp((top + ROW - viewport).max(0.).min(top), top)
}

pub fn scroll_to_selected(d: &Desktop) -> f32 {
    let margin = match d.panel_rect("apps") {
        None => 90.,
        Some(anchor) if d.cfg.enabled("floating") => 36. + anchor.height,
        Some(_) => 20.,
    };
    let height = height_limits(d)
        .1
        .min(super::page_height(d, nominal_width(d), margin) - CHROME);
    reveal(d.selected, height, d.scroll)
}

fn field(d: &Desktop, v: &mut View, r: Rect) {
    let empty = d.query.is_empty();
    let hint = if let Some(hint) = d.start_page.hint() {
        hint
    } else if d.cfg.enabled("files") {
        "Search apps, files and settings"
    } else {
        "Search apps and settings"
    };
    let light = v.light_surface();
    let metro = d.cfg.text("theme") == "Metro";
    let radius = if metro { 9. } else { 16. };
    let strength = match (metro, light) {
        (true, true) => 0.58,
        (true, false) => 0.135,
        (false, true) => 0.267,
        _ => 0.051,
    };
    v.rect(r, radius, 0xffffff, strength);
    if !metro {
        v.outline(r.inset(0.5), radius - 0.5, v.ink, 0.15, 1.);
    }
    if d.focus.is_none() {
        v.clip(Some(r.at(0., r.height - 2., r.width, 2.)));
        v.outline(r.inset(1.), radius - 1., v.accent_text(), 1., 2.);
        v.clip(None);
    }
    v.icon(
        r.at(13., 0., 17., r.height),
        if matches!(
            d.start_page,
            folders::Page::New(_) | folders::Page::Rename(_)
        ) {
            '\u{E70F}'
        } else {
            '\u{E721}'
        },
        17.,
        v.accent_text(),
    );
    let text = r.at(42., 0., r.width - if empty { 55. } else { 99. }, r.height);
    v.hit(text, "query");
    v.entry_text("query", text, &d.query, hint, 15.);
    if !empty {
        v.tool(r.at(r.width - 45., 8., 32., 32.), '\u{E711}', "clear");
    }
}

fn app_tile(d: &Desktop, v: &mut View, tile: Rect, clip: Rect, section: &str, index: usize) {
    let key = format!("{section}:{index}");
    let over = v.over(tile.intersection(clip));
    let hover = v.fade(&key, over);
    let lift = v.transition(&key, over, v.smooth_ms());
    let r = v.press_rect(tile, &key, 0.968);
    v.rect(
        r,
        13.,
        0xffffff,
        hover * if v.light_surface() { 0.56 } else { 0.11 },
    );
    let side = 37. * r.height / tile.height;
    let top = (r.height - side - 23.) / 2.;
    let icon = r.at((r.width - side) / 2., top - 3. * lift, side, side);
    if section == "Pinned" && d.cfg.text("theme") == "Metro" {
        let pad = 4. * r.height / tile.height;
        let plate = icon.inset(-pad);
        v.rect(plate, 10., v.accent, 0.16 + 0.08 * hover);
        v.gradient(plate, 10., 0xffffff, 0.16, 0.);
    }
    let (name, action) = if section == "Pinned" {
        if over {
            folders::drop_hint(d, v, tile, index);
        }
        let name = folders::pin_icon(d, v, icon, index);
        let action = format!("startPin:{index}");
        if v.collect_access {
            v.labels.insert(action.clone(), format!("Open {name}"));
        }
        (name, action)
    } else {
        let name = d.apps[index].as_str();
        v.app_icon(icon, -(index as isize) - 1, name);
        (name, format!("launch:{index}"))
    };
    v.center(
        r.at(4., top + side + 7., r.width - 8., 16.),
        name,
        12.,
        v.ink,
        false,
    );
    v.button_hit(tile, action, 13.);
}

fn recent(d: &Desktop, v: &mut View, tile: Rect, index: usize) {
    let name = &d.apps[index];
    let window = d.windows.iter().find(|w| w.matches_app(name));
    let title = window.map_or(name.as_str(), |w| w.title.as_str());
    let icon = window.map_or_else(|| (-(index as isize) - 1).into(), |w| d.apps.window_icon(w));
    let cmd = format!("launch:{index}");
    let r = v.button_face(tile, &cmd, false);
    v.app_icon(r.at(10., (r.height - 26.) / 2., 26., 26.), icon, name);
    v.text(r.at(47., 8., r.width - 57., 18.), name, 13., v.ink, false);
    v.text(
        r.at(47., 26., r.width - 57., 16.),
        title,
        11.5,
        v.dim,
        false,
    );
    v.button_hit(tile, cmd, 10.);
}

fn app_list(d: &Desktop, v: &mut View, body: Rect, list: &List) {
    if list.cards && d.scroll < cards::height(list.pinned.len()) {
        cards::draw(d, v, body, list);
    }
    list.layout(
        list_screen(d, d.size.0),
        |title, top, count, cols, indices| {
            let y = top - d.scroll;
            v.text(
                body.at(6., y, body.width - 12., 18.36),
                title,
                13.5,
                v.ink,
                true,
            );
            if title == "All apps"
                && let Some(alphabet) = &d.start_search.alphabet
            {
                alphabetical_rows(d, v, body, y + CAPTION, alphabet);
                return;
            }
            let is_recent = title == "Recent";
            let gap = if is_recent { 3. } else { 0. };
            let w = (body.width - gap * (cols - 1) as f32) / cols as f32;
            let h = if is_recent { ROW } else { TILE };
            let first_row = ((-y - CAPTION) / (h + gap)).floor().max(0.) as usize;
            for i in first_row * cols..count {
                let tile = body.at(
                    (i % cols) as f32 * (w + gap),
                    y + CAPTION + (i / cols) as f32 * (h + gap),
                    w,
                    h,
                );
                if tile.y >= body.y + body.height {
                    break;
                }
                let index = indices.get(i).copied().unwrap_or(i);
                if is_recent {
                    recent(d, v, tile, index);
                } else {
                    app_tile(d, v, tile, body, title, index);
                }
            }
        },
    );
}

fn alphabetical_rows(d: &Desktop, v: &mut View, body: Rect, offset: f32, alphabet: &Alphabet) {
    let sections = &alphabet.sections;
    // Locate the visible letter without walking earlier sections or app rows.
    let low = sections.partition_point(|s| s.top < -offset);
    for group in low.saturating_sub(1)..sections.len() {
        let Section { label, first, top } = sections[group];
        let y = offset + top;
        if y >= body.height {
            break;
        }
        if y + LETTER > 0. {
            v.center(
                body.at(9., y, 29., LETTER),
                label.to_string(),
                13.,
                v.accent_text(),
                true,
            );
            v.rect(
                body.at(48., y + 14., (body.width - 56.).max(0.), 1.),
                0.,
                v.ink,
                0.1,
            );
        }
        let rows_top = y + LETTER;
        let end = sections
            .get(group + 1)
            .map_or(alphabet.indices.len(), |s| s.first);
        let skip = (-rows_top / ENTRY).floor().max(0.) as usize;
        for i in first + skip..end {
            let y = rows_top + (i - first) as f32 * ENTRY;
            if y >= body.height {
                return;
            }
            let index = alphabet.indices[i];
            result_row(
                v,
                body.at(0., y, body.width, ENTRY),
                &d.apps[index],
                Row::Program(index).command(),
                d.start_search.highlighted == Some(i),
            );
        }
    }
}

fn result_row(v: &mut View, row: Rect, name: &str, action: Cow<'_, str>, selected: bool) {
    let r = v.button_face(row, &action, selected);
    result_icon(v, r.at(10., (r.height - 27.) / 2., 27., 27.), name, &action);
    v.text(
        r.at(48., 0., (r.width - 58.).max(0.), r.height),
        name,
        13.,
        v.ink,
        false,
    );
    v.button_hit(row, action, 10.);
}

fn app_index(cmd: &str) -> Option<usize> {
    cmd.strip_prefix("launch:")?.parse().ok()
}

fn result_icon(v: &mut View, r: Rect, name: &str, cmd: &str) {
    if let Some(index) = app_index(cmd) {
        v.app_icon(r, -(index as isize) - 1, name);
    } else {
        let glyph = match cmd.split(':').next() {
            Some("answer") => '\u{E8EF}',
            Some("home") => '\u{E787}',
            Some("picture") => '\u{EB9F}',
            Some("searchFiles") => '\u{E8B7}',
            _ => '\u{E713}',
        };
        v.icon(r, glyph, r.height * 0.86, v.accent_text());
    }
}

fn option(v: &mut View, row: Rect, label: &str, action: &str, glyph: char) {
    let r = v.button_face(row, action, false);
    let inset = if row.width < 145. { 5. } else { 11. };
    v.icon(r.at(inset, 0., 14., r.height), glyph, 14., v.ink);
    let x = 14. + 2. * inset;
    v.text(
        r.at(x, 0., r.width - x - inset, r.height),
        label,
        13.,
        v.ink,
        false,
    );
    v.button_hit(row, action, 10.);
}

fn detail(d: &Desktop, v: &mut View, card: Rect, title: &str, cmd: &str) {
    v.rect(
        card,
        15.,
        0xffffff,
        if v.light_surface() { 0.267 } else { 0.051 },
    );
    let app = app_index(cmd);
    let rows = if app.is_some() { 3. } else { 1. };
    let header = (card.height - rows * 38.).min(112.);
    let top = (card.height - header - rows * 38.) / 2.;
    let side = (header - 36.).clamp(20., 56.);
    if let Some(image) = cmd
        .strip_prefix("picture:")
        .and_then(|name| d.wallpaper_option(name))
    {
        let width = (side * 1.55).min(card.width - 8.);
        v.photo(
            card.at((card.width - width) / 2., top, width, side),
            image.clone(),
            9.,
            1.,
            0.5,
        );
    } else {
        result_icon(
            v,
            card.at((card.width - side) / 2., top, side, side),
            title,
            cmd,
        );
    }
    v.center(
        card.at(8., top + (header + side - 26.) / 2., card.width - 16., 26.),
        title,
        19.,
        v.ink,
        true,
    );
    let inset = if card.width < 185. { 4. } else { 16. };
    let row = card.at(inset, top + header, card.width - 2. * inset, 38.);
    if cmd.starts_with("answer:") {
        option(
            v,
            row,
            "Copy result",
            &cmd.replacen("answer:", "copyAnswer:", 1),
            '\u{E8C8}',
        );
    } else {
        option(v, row, "Open", cmd, '\u{E76C}');
    }
    if let Some(index) = app {
        for (i, (action, label, pins)) in [
            ("pinStart", "Start", &d.pins.start),
            ("pin", "the bar", &d.pins.bar),
        ]
        .into_iter()
        .enumerate()
        {
            let (verb, glyph) = if pins.iter().any(|n| n.eq_ignore_ascii_case(title)) {
                ("Unpin from", '\u{E77A}')
            } else {
                ("Pin to", '\u{E718}')
            };
            option(
                v,
                row.at(0., (i + 1) as f32 * 38., row.width, 38.),
                &format!("{verb} {label}"),
                &format!("{action}:{index}"),
                glyph,
            );
        }
    }
}

fn scrollbar(v: &mut View, area: Rect, scroll: f32, max: f32) {
    if max <= 0. {
        return;
    }
    let height = (area.height * area.height / (area.height + max)).max(12.);
    v.rect(
        area.at(
            area.width - 5.,
            (area.height - height) * scroll / max,
            4.,
            height,
        ),
        2.,
        v.ink,
        0.16,
    );
}

fn search_list(d: &mut Desktop, v: &mut View, body: Rect) {
    let items = &d.start_search.rows;
    d.selected = d.selected.min(items.len().saturating_sub(1));
    d.max_scroll = (items.len() as f32 * ROW - body.height).max(0.);
    d.scroll = d.scroll.clamp(0., d.max_scroll);
    let Some(selected) = items.get(d.selected) else {
        v.center(body, "No matching apps or settings", 13., v.dim, false);
        return;
    };
    let w = (body.width - 14.) * 1.3 / 2.3;
    let list = body.at(0., 0., w, body.height);
    v.clip(Some(list));
    for (i, item) in items
        .iter()
        .enumerate()
        .skip((d.scroll / ROW).floor() as usize)
    {
        let row = list.at(0., i as f32 * ROW - d.scroll, w - GUTTER, ROW);
        if row.y >= list.y + list.height {
            break;
        }
        let name = item.title(&d.apps);
        let action = item.command();
        result_row(v, row, name, action, i == d.selected);
    }
    scrollbar(v, list, d.scroll, d.max_scroll);
    let card = body.at(w + 14., 0., body.width - w - 14., body.height);
    v.clip(Some(card));
    detail(d, v, card, selected.title(&d.apps), &selected.command());
    v.clip(None);
}

fn account_name<'a>(nickname: &'a str, windows: Option<&'a str>) -> &'a str {
    let nickname = nickname.trim();
    if nickname.is_empty() {
        windows.unwrap_or("Your account")
    } else {
        nickname
    }
}

fn footer(d: &Desktop, v: &mut View, body: Rect) {
    let band = body.at(-18., body.height - 56., body.width + 36., 74.);
    let base = glass_ui::style::mix(v.base, v.ink, if v.light_surface() { 0.065 } else { 0.055 });
    let radius = v.layers.last().map_or(16., |l| l.radius).min(30.);
    v.rect(band, radius, base, 1.);
    v.rect(band.at(0., 0., band.width, 32.), 0., base, 1.);
    v.rect(band.at(0., 0., band.width, 1.), 0., v.ink, 0.10);
    let foot = band.inset(15.);
    let windows = d.overlay.then(glass_platform::session::user_name).flatten();
    let nickname = d.cfg.text("name");
    let name = account_name(nickname, windows);
    let profile = if d.overlay {
        "system:account"
    } else {
        "settings:General"
    };
    let tools = [
        ('\u{E8B7}', "explorer", "File Explorer"),
        ('\u{E7F4}', "system:display", "Display settings"),
        ('\u{E713}', "settings:General", "Glass settings"),
        ('\u{E708}', "quick", "Quick settings"),
        ('\u{E7E8}', "power", "Power"),
    ];
    let wide = foot.width >= 442.;
    let controls = if wide { 198. } else { 116. };
    let user = foot.at(0., 0., (foot.width - controls - 6.).max(1.), 44.);
    if v.collect_access {
        v.labels.insert(profile.into(), format!("Account · {name}"));
    }
    let face = v.button_face(user, profile, false);
    let avatar = face.at(4., 2., 40., 40.);
    v.rect(avatar, 20., v.accent, 0.24);
    v.outline(avatar.inset(0.5), 20., v.accent, 0.8, 1.);
    if windows.is_none() && nickname.trim().is_empty() {
        v.icon(avatar, '\u{E77B}', 18., v.ink);
    } else if let Some(initial) = name.chars().next() {
        v.center(avatar, initial.to_uppercase().to_string(), 17., v.ink, true);
    }
    v.text(
        face.at(56., 2., face.width - 60., 17.),
        super::player::greeting(d.time.hour, ""),
        12.,
        v.dim,
        false,
    );
    v.text(
        face.at(56., 19., face.width - 60., 23.),
        name,
        16.,
        v.ink,
        true,
    );
    v.button_hit(user, profile, 10.);
    let row = foot.at(foot.width - controls, 1., controls, 42.);
    v.rect(row, 12., v.ink, 0.055);
    v.outline(row.inset(0.5), 12., v.ink, 0.08, 1.);
    for (i, (glyph, cmd, label)) in tools
        .into_iter()
        .filter(|(_, cmd, _)| wide || !matches!(*cmd, "system:display" | "quick"))
        .enumerate()
    {
        if v.collect_access {
            v.labels.insert(cmd.into(), label.into());
        }
        v.tool(
            row.at(5. + i as f32 * if wide { 39. } else { 37. }, 5., 32., 32.),
            glyph,
            cmd,
        );
    }
}

pub fn draw(d: &mut Desktop, v: &mut View, r: Rect) {
    if !d.start_page.root() {
        folders::draw(d, v, r.inset(18.));
        return;
    }
    let body = r.inset(18.);
    let metro = d.cfg.text("theme") == "Metro";
    let height = r.height - CHROME;
    field(
        d,
        v,
        body.at(0., if metro { height + 12. } else { 0. }, body.width, 48.),
    );
    let list = body.at(0., if metro { 0. } else { 60. }, body.width, height);
    if d.query.trim().is_empty() {
        d.start_search.list_height = list.height;
        let apps = List::new(d);
        let height = apps.layout(list_screen(d, d.size.0), |_, _, _, _, _| {});
        d.max_scroll = (height - list.height).max(0.);
        d.scroll = d.scroll.clamp(0., d.max_scroll);
        v.clip(Some(list));
        app_list(
            d,
            v,
            list.at(0., 0., list.width - GUTTER, list.height),
            &apps,
        );
        scrollbar(v, list, d.scroll, d.max_scroll);
        v.clip(None);
    } else {
        search_list(d, v, list);
    }
    footer(d, v, body);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_arch = "x86_64")]
    const _: () = assert!(size_of::<Row>() <= 2 * size_of::<usize>());

    #[test]
    fn app_matching_keeps_unicode_and_empty_query_semantics() {
        for title in ["Firefox", "Änderung", "地図", "İstanbul"] {
            for q in ["", "fire", "refox", "änder", "地图", "i̇", "not installed"] {
                assert_eq!(matches_query(title, q), title.to_lowercase().contains(q));
            }
        }
    }

    #[test]
    fn arithmetic_accepts_only_two_numbers() {
        assert_eq!(calculate("-3.5 * -2").as_deref(), Some("7"));
        assert_eq!(
            calculate("42 / 0").as_deref(),
            Some("Cannot divide by zero")
        );
        for query in ["2+3+4", "1 + app", "3e2+1", ".5 * 4", "1 + +2", "2. + 3"] {
            assert_eq!(calculate(query), None);
        }
    }

    #[test]
    fn date_search_handles_leap_days_and_never_evaluates_commands() {
        let today = Date::new(2024, 2, 28).unwrap();
        for (query, expected) in [
            ("today + 1", "Thursday 29 February 2024"),
            ("today+2", "Friday 1 March 2024"),
            ("today - 28", "Wednesday 31 January 2024"),
            ("2025-02-28 - today", "366 days"),
            ("2024-02-27-today", "-1 day"),
        ] {
            assert_eq!(date_answer(query, today).as_deref(), Some(expected));
        }
        for invalid in [
            "2025-02-29 - today",
            "today +-2",
            "today+99999999",
            "today +",
            "today + 1 && exit",
        ] {
            assert_eq!(date_answer(invalid, today), None);
        }
    }

    #[test]
    fn terminal_aliases_select_an_existing_entry_without_parsing_commands() {
        let apps = [
            "Other".into(),
            "Command Prompt".into(),
            "Windows PowerShell".into(),
        ];
        for (term, index) in [("cmd", 1), ("cmd.exe", 1), ("powershell.exe", 2)] {
            assert_eq!(
                search(term, &apps, Files::Off, 25)
                    .next()
                    .unwrap()
                    .command(),
                format!("launch:{index}")
            );
        }
        assert!(search("cmd /c", &apps, Files::Off, 25).next().is_none());
        assert!(search("cmd", &apps[..1], Files::Off, 25).next().is_none());
    }

    #[test]
    fn timer_precedes_matching_apps_and_respects_default() {
        let apps = ["Timer 003".into()];
        let mut found = search("timer 003", &apps, Files::Off, 25);
        assert_eq!(found.next().unwrap().command(), "home:timer:3");
        assert_eq!(found.next().unwrap().command(), "launch:0");
        assert_eq!(timer("timer 0", 30).unwrap().command(), "home:timer:30");
        for (duration, minutes) in [
            ("1:30", 90),
            ("1:30:00", 90),
            ("1.5h", 90),
            ("1h 30m", 90),
            ("1h30", 90),
            ("2h", 120),
            (".5h", 30),
            ("45m", 45),
        ] {
            assert_eq!(timer_minutes(duration), Some(minutes));
        }
        for bad in [
            "30s", "1:75", "1h60", "1:5", "123h", ".0001h", "1hm", "1h+5",
        ] {
            assert_eq!(timer_minutes(bad), None);
        }
        for query in ["timer +2", "timer ", "timer  1", "timer 1234"] {
            assert!(timer(query, 25).is_none());
        }
    }

    #[test]
    fn filtering_preserves_catalog_indices_and_respects_picture_privacy() {
        let apps = ["Calendar".into(), "Local App".into()];
        assert_eq!(
            search("local", &apps, Files::Off, 25)
                .next()
                .unwrap()
                .command(),
            "launch:1"
        );
        assert_eq!(
            search(".jpg", &apps, Files::Preview, 25).count(),
            WALLPAPERS.len()
        );
        assert_eq!(search(".jpg", &apps, Files::Off, 25).count(), 0);
        assert_eq!(
            search("settings", &apps, Files::Off, 25).count(),
            PAGES.len()
        );
        assert_eq!(search("local", &apps[..1], Files::Off, 25).count(), 0);
        let desktop: Vec<_> = search(".jpg", &apps, Files::Explorer, 25).collect();
        assert_eq!(desktop.len(), 1);
        assert_eq!(desktop[0].title(&apps), "Search files in Explorer");
        assert_eq!(desktop[0].command(), "searchFiles");
    }

    #[test]
    fn search_tracks_catalogue_replacement_and_disposes_of_closed_queries() {
        let mut d = Desktop::new();
        d.open("start");
        d.overlay = false;
        d.set_apps(vec!["Other".into(), "Editor".into()]);
        d.query = "  EDIT  ".into();
        prepare_search(&mut d);
        assert!(matches!(&d.start_search.rows[..], [Row::Program(1)]));
        assert_eq!(d.start_search.rows[0].title(&d.apps), "Editor");
        d.set_apps(vec!["Edit photos".into(), "Other".into()]);
        prepare_search(&mut d);
        assert!(matches!(&d.start_search.rows[..], [Row::Program(0)]));
        assert_eq!(d.start_search.rows[0].title(&d.apps), "Edit photos");
        d.set_apps(Vec::new());
        prepare_search(&mut d);
        assert_eq!(size(&d, 1200.), (800., CHROME + 78.));
        d.query = "2+3".into();
        prepare_search(&mut d);
        assert_eq!(size(&d, 1200.), (800., CHROME + RESULTS));
        assert_eq!(d.start_search.command(0).as_deref(), Some("answer:5"));
        d.open("");
        assert!(d.start_search.rows.is_empty() && d.start_search.query.is_empty());
    }

    #[test]
    fn unchanged_query_respects_file_permissions_and_timer_settings() {
        let mut d = Desktop::new();
        d.open("start");
        d.overlay = false;
        d.query = ".jpg".into();
        prepare_search(&mut d);
        assert_eq!(d.start_search.len(), WALLPAPERS.len());
        d.overlay = true;
        prepare_search(&mut d);
        assert_eq!(d.start_search.command(0).as_deref(), Some("searchFiles"));
        d.cfg.toggle("files");
        prepare_search(&mut d);
        assert!(d.start_search.rows.is_empty());
        d.query = "timer 0".into();
        for minutes in [25, 45] {
            d.cfg.set_number("focus", minutes);
            prepare_search(&mut d);
            assert_eq!(
                d.start_search.command(0),
                Some(format!("home:timer:{minutes}"))
            );
        }
    }

    #[test]
    fn navigation_refreshes_before_the_next_draw_and_clamps_to_remaining_results() {
        use glass_ui::view::{Event, Key};

        let mut d = Desktop::new();
        d.open("start");
        d.overlay = false;
        d.size = (1920., 1080.);
        d.set_apps((0..12).map(|i| format!("Tool {i}")).collect());
        d.query = "tool".into();
        for _ in 0..14 {
            d.input(Event::Key(Key::Down, false, false));
        }
        assert_eq!(d.selected, 11);
        assert_eq!(d.scroll, 12. * ROW - RESULTS);
        assert_eq!(
            d.start_search.command(d.selected).as_deref(),
            Some("launch:11")
        );
        d.set_apps(vec!["Tool 0".into()]);
        d.input(Event::Key(Key::Up, false, false));
        assert_eq!((d.selected, d.scroll), (0, 0.));
        d.query = "5-3".into();
        d.input(Event::Key(Key::Enter, false, false));
        assert_eq!(d.notice.as_ref().unwrap().0, "Result · 2");
    }

    #[test]
    fn profile_prefers_the_users_alias_then_the_windows_account() {
        assert_eq!(account_name("  Dee  ", Some("Account")), "Dee");
        assert_eq!(account_name("  ", Some("Account")), "Account");
        assert_eq!(account_name("", None), "Your account");
    }

    #[test]
    fn recent_preserves_order_ignoring_duplicates_and_missing_targets() {
        let apps = ["A", "B", "C", "D", "E"].map(str::to_owned).to_vec().into();
        let names = ["B", "A", "B", "Removed", "C", "E", "D"].map(str::to_owned);
        assert_eq!(indices(&apps, &names, 4), vec![1, 0, 2, 4]);
        assert!(indices(&apps, &names, 0).is_empty());
    }

    #[test]
    fn alphabetical_sections_keep_launcher_indices_and_group_symbols() {
        let apps = [
            "Zoo",
            "access",
            "Änderung",
            "3D",
            "Apple",
            "地图",
            " ACCESS",
        ]
        .map(str::to_owned);
        let a = Alphabet::new(&apps);
        assert_eq!(a.indices, [3, 1, 6, 4, 0, 2, 5]);
        assert_eq!(
            a.sections.iter().map(|s| s.label).collect::<String>(),
            "#AZÄ地"
        );
        for group in &a.sections {
            assert_eq!(a.top(group.first), group.top + LETTER);
        }
        assert_eq!(a.top(a.indices.len()), 7. * ENTRY + 5. * LETTER);
    }

    #[test]
    fn list_view_respects_section_options_and_invalidates_cached_ids() {
        let mut d = Desktop::new();
        d.overlay = false;
        d.open("start");
        d.set_apps(vec!["Beta".into(), "Alpha".into()]);
        d.pins.start = vec!["Beta".into()];
        d.pins.recent = vec!["Alpha".into()];
        assert_eq!(nominal_width(&d), 640.);
        assert!(!navigate_list(&mut d, Key::Down));
        d.cfg.set_text("startView", "List");
        prepare_search(&mut d);
        let list = List::new(&d);
        assert_eq!(list.pinned.as_ref(), [0]);
        assert_eq!(list.recent, [1]);
        d.cfg.toggle("showPinned");
        assert!(List::new(&d).pinned.is_empty());
        assert_eq!(d.pins.start, ["Beta"]);
        assert!(navigate_list(&mut d, Key::Down));
        let a = d.start_search.alphabet.as_ref().unwrap();
        assert_eq!(a.indices[d.start_search.highlighted.unwrap()], 1);
        d.set_apps(vec!["Alpha".into(), "Beta".into()]);
        prepare_search(&mut d);
        assert_eq!(d.start_search.alphabet.as_ref().unwrap().indices, [0, 1]);
        assert!(d.start_search.highlighted.is_none());
        d.query = "beta".into();
        prepare_search(&mut d);
        assert_eq!(d.start_search.command(0).as_deref(), Some("launch:1"));
        assert!(d.start_search.alphabet.is_none());
        d.query.clear();
        d.cfg.toggle("allApps");
        assert!(!navigate_list(&mut d, Key::Down));
        assert!(d.start_search.alphabet.is_none());
        for (name, width) in [("Compact", 496.), ("Standard", 640.), ("Large", 784.)] {
            d.cfg.set_text("startSize", name);
            assert_eq!(nominal_width(&d), width);
        }
    }

    #[test]
    #[ignore = "offscreen Start list with synthetic catalogue and Windows text metrics"]
    fn trial_start_list_clips_visible_apps_and_keyboard_targets_the_right_catalogue_id() {
        let mut d = Desktop::new();
        d.overlay = false;
        d.open("start");
        d.cfg.set_text("startView", "List");
        d.cfg.set_text("startSize", "Compact");
        d.set_apps((0..1000).rev().map(|i| format!("Program {i:04}")).collect());
        d.size = (480., 650.);
        let render =
            |d: &mut Desktop| {
                prepare_search(d);
                let bounds = Rect::new(0., 0., 360., 480.);
                let mut v = View::new(360., 480., (-1., -1.), false);
                v.layer("start", bounds);
                draw(d, &mut v, bounds);
                let apps: Vec<_> = v
                    .hits
                    .iter()
                    .filter(|h| h.action.starts_with("launch:"))
                    .collect();
                assert!(apps.len() < 12);
                assert!(apps.iter().all(
                    |h| h.rect.y >= 78. && h.rect.y + h.rect.height <= 480. - FOOT - 18. + 0.01
                ));
                d.actions = v.hits;
            };
        render(&mut d);
        assert!(d.actions.iter().any(|h| h.action == "launch:999"));
        assert!(navigate_list(&mut d, Key::Up));
        render(&mut d);
        assert!(navigate_list(&mut d, Key::Right));
        assert_eq!(d.menu.as_ref().unwrap().0, "launch:0");
    }

    #[test]
    fn narrow_layout_wraps_tiles_and_arrows_scroll_only_when_needed() {
        let list = List {
            pinned: Arc::default(),
            recent: vec![],
            all: 6,
            alphabet_height: None,
            cards: false,
        };
        let height = |screen| list.layout(screen, |_, _, _, _, _| {});
        assert!((height(680.) - height(681.) - 89.).abs() < 0.001);
        assert_eq!(reveal(7, 380., 0.), 20.);
        assert_eq!(reveal(6, 380., 20.), 20.);
        assert_eq!(reveal(0, 380., 20.), 0.);
    }
}
