use crate::{
    desktop::Desktop,
    settings::{PAGES, WALLPAPERS},
};
use glass_ui::view::{Rect, View};
use std::borrow::Cow;

const ROW: f32 = 50.;
const FOOT: f32 = 6. + 1. + 10. + 36.;
const CHROME: f32 = 2. * 18. + 48. + 12. + FOOT;
const RESULTS: f32 = 380.;
const GUTTER: f32 = 8.;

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

fn timer(query: &str, default_minutes: i32) -> Option<Row> {
    let duration = query.strip_prefix("timer ")?;
    if duration.len() > 3 || !duration.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let minutes = match duration.parse::<i32>().ok()? {
        0 => default_minutes.clamp(1, 999),
        n => n,
    };
    Some(Row::action(
        format!("{query} min"),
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
    options: Option<(Files, i32)>,
    rows: Vec<Row>,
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
    let query = d.query.trim();
    if query.is_empty() {
        d.start_search = Search::default();
        return;
    }
    let options = (Files::for_start(d), d.cfg.number("focus"));
    let cache = &mut d.start_search;
    if cache.query == query && cache.options == Some(options) {
        return;
    }
    query.clone_into(&mut cache.query);
    cache.options = Some(options);
    cache.rows.clear();
    cache
        .rows
        .extend(search(&query.to_lowercase(), &d.apps, options.0, options.1));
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

struct List {
    pinned: Vec<usize>,
    recent: Vec<usize>,
    all: usize,
}

impl List {
    fn new(d: &Desktop) -> Self {
        Self {
            pinned: indices(&d.apps, &d.pins.start, d.pins.start.len()),
            recent: indices(
                &d.apps,
                &d.pins.recent,
                if d.cfg.enabled("recent") { 4 } else { 0 },
            ),
            all: if d.cfg.enabled("allApps") {
                d.apps.len()
            } else {
                0
            },
        }
    }

    // Share the caption, row and gap measurements between placement and drawing.
    fn layout(
        &self,
        screen: f32,
        mut section: impl FnMut(&str, f32, usize, usize, &[usize]),
    ) -> f32 {
        let mut height = 0.;
        for (title, count, indices) in [
            ("Pinned", self.pinned.len(), self.pinned.as_slice()),
            ("Recent", self.recent.len(), self.recent.as_slice()),
            ("All apps", self.all, &[][..]),
        ] {
            if count == 0 {
                continue;
            }
            height += if height == 0. { 3. } else { 16. };
            let recent = title == "Recent";
            let cols = if recent { 2 } else { columns(screen) };
            section(title, height, count, cols, indices);
            let rows = count.div_ceil(cols) as f32;
            height += 18.36
                + 8.
                + if recent {
                    rows * (ROW + 3.) - 3.
                } else {
                    rows * 89.
                };
        }
        height
    }
}

fn nominal_width(d: &Desktop) -> f32 {
    if d.query.is_empty() { 640. } else { 800. }
}

pub fn size(d: &Desktop, screen: f32) -> (f32, f32) {
    let query = d.query.trim();
    let height = if query.is_empty() {
        List::new(d).layout(screen, |_, _, _, _, _| {}).min(535.)
    } else if d.start_search.rows.is_empty() {
        78.
    } else {
        RESULTS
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
    let height = RESULTS.min(super::page_height(d, nominal_width(d), margin) - CHROME);
    reveal(d.selected, height, d.scroll)
}

fn field(d: &Desktop, v: &mut View, r: Rect) {
    let empty = d.query.is_empty();
    let hint = if d.cfg.enabled("files") {
        "Search apps, files and settings"
    } else {
        "Search apps and settings"
    };
    let light = v.light_surface();
    v.rect(r, 16., 0xffffff, if light { 0.267 } else { 0.051 });
    v.outline(r.inset(0.5), 15.5, v.ink, 0.15, 1.);
    if d.focus.is_none() {
        v.clip(Some(r.at(0., r.height - 2., r.width, 2.)));
        v.outline(r.inset(1.), 15., v.accent_text(), 1., 2.);
        v.clip(None);
    }
    v.icon(
        r.at(13., 0., 17., r.height),
        '\u{E721}',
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

fn app_tile(v: &mut View, tile: Rect, clip: Rect, section: &str, index: usize, name: &str) {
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
    v.app_icon(icon, -(index as isize) - 1, name);
    v.center(
        r.at(4., top + side + 7., r.width - 8., 16.),
        name,
        12.,
        v.ink,
        false,
    );
    v.button_hit(tile, format!("launch:{index}"), 13.);
}

fn recent(d: &Desktop, v: &mut View, tile: Rect, index: usize) {
    let name = &d.apps[index];
    let title = d
        .windows
        .iter()
        .find(|w| w.app.eq_ignore_ascii_case(name))
        .map_or(name.as_str(), |w| w.title.as_str());
    let cmd = format!("launch:{index}");
    let r = v.button_face(tile, &cmd, false);
    v.app_icon(
        r.at(10., (r.height - 26.) / 2., 26., 26.),
        -(index as isize) - 1,
        name,
    );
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
    list.layout(d.size.0, |title, top, count, cols, indices| {
        let y = top - d.scroll;
        v.text(
            body.at(6., y, body.width - 12., 18.36),
            title,
            13.5,
            v.ink,
            true,
        );
        let is_recent = title == "Recent";
        let gap = if is_recent { 3. } else { 0. };
        let w = (body.width - gap * (cols - 1) as f32) / cols as f32;
        let h = if is_recent { ROW } else { 89. };
        let first_row = ((-y - 26.36) / (h + gap)).floor().max(0.) as usize;
        for i in first_row * cols..count {
            let tile = body.at(
                (i % cols) as f32 * (w + gap),
                y + 26.36 + (i / cols) as f32 * (h + gap),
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
                app_tile(v, tile, body, title, index, &d.apps[index]);
            }
        }
    });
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
    option(v, row, "Open", cmd, '\u{E76C}');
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
        let r = v.button_face(row, &action, i == d.selected);
        result_icon(v, r.at(10., (r.height - 27.) / 2., 27., 27.), name, &action);
        v.text(
            r.at(48., 0., r.width - 58., r.height),
            name,
            13.,
            v.ink,
            false,
        );
        v.button_hit(row, action, 10.);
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
    let foot = body.at(2., body.height - 36., body.width - 4., 36.);
    v.rect(foot.at(-2., -11., body.width, 1.), 0., v.ink, 0.15);
    let windows = d.overlay.then(glass_platform::session::user_name).flatten();
    let nickname = d.cfg.text("name");
    let name = account_name(nickname, windows);
    let width = (49. + glass_platform::text_width(name, 13., false).ceil()).min(foot.width - 120.);
    let user = foot.at(0., 0., width, 36.);
    let profile = if d.overlay {
        "system:account"
    } else {
        "settings:General"
    };
    if v.collect_access && d.overlay {
        v.labels
            .insert(profile.into(), format!("Windows account · {name}"));
    }
    let face = v.button_face(user, profile, false);
    let avatar = face.at(3., 3., 30., 30.);
    v.rect(avatar, 15., v.accent, 0.22);
    if windows.is_none() && nickname.trim().is_empty() {
        v.icon(avatar, '\u{E77B}', 15., v.ink);
    } else if let Some(initial) = name.chars().next() {
        v.center(avatar, initial.to_uppercase().to_string(), 13., v.ink, true);
    }
    v.text(
        face.at(40., 0., face.width - 43., face.height),
        name,
        13.,
        v.ink,
        false,
    );
    v.button_hit(user, profile, 10.);
    for (i, (glyph, cmd)) in [
        ('\u{E8B7}', "explorer"),
        ('\u{E713}', "settings:General"),
        ('\u{E7E8}', "power"),
    ]
    .into_iter()
    .enumerate()
    {
        v.tool(
            foot.at(foot.width - 112. + i as f32 * 40., 2., 32., 32.),
            glyph,
            cmd,
        );
    }
}

pub fn draw(d: &mut Desktop, v: &mut View, r: Rect) {
    let body = r.inset(18.);
    field(d, v, body.at(0., 0., body.width, 48.));
    let list = body.at(0., 60., body.width, r.height - CHROME);
    if d.query.trim().is_empty() {
        let apps = List::new(d);
        let height = apps.layout(d.size.0, |_, _, _, _, _| {});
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
    fn narrow_layout_wraps_tiles_and_arrows_scroll_only_when_needed() {
        let list = List {
            pinned: vec![],
            recent: vec![],
            all: 6,
        };
        let height = |screen| list.layout(screen, |_, _, _, _, _| {});
        assert!((height(680.) - height(681.) - 89.).abs() < 0.001);
        assert_eq!(reveal(7, 380., 0.), 20.);
        assert_eq!(reveal(6, 380., 20.), 20.);
        assert_eq!(reveal(0, 380., 20.), 0.);
    }
}
