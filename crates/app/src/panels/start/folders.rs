//! Start groups retain the flat pin list so older settings and file identity
//! tracking keep working. The first member owns the group's slot in that list.
use super::{Desktop, Key, Rect, View, matches_query};
use crate::desktop::Pins;
use glass_ui::view::{Effect, Hit};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const MAX_FOLDERS: usize = 64;
const MAX_MEMBERS: usize = 128;
const ROW: f32 = 46.;
const HEADER: f32 = 108.;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Folder {
    pub name: String,
    apps: Vec<String>,
}

#[derive(Default)]
pub(crate) enum Page {
    #[default]
    Root,
    New(Vec<String>),
    Rename(usize),
    Open(usize),
    Add(usize),
}

impl Page {
    pub fn root(&self) -> bool {
        matches!(self, Self::Root)
    }

    pub fn hint(&self) -> Option<&'static str> {
        match self {
            Self::Root => None,
            Self::New(_) | Self::Rename(_) => Some("Folder name"),
            Self::Open(_) => Some("Search this folder"),
            Self::Add(_) => Some("Find apps to add"),
        }
    }

    fn folder(&self) -> Option<usize> {
        match self {
            Self::Open(i) | Self::Rename(i) | Self::Add(i) => Some(*i),
            _ => None,
        }
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= 48
        && !name.contains(char::is_control)
}

fn valid_app(app: &str) -> bool {
    !app.trim().is_empty() && app.len() <= 1024 && !app.contains(char::is_control)
}

pub(crate) fn valid_saved(pins: &serde_json::Value) -> bool {
    let Some(value) = pins.get("folders") else {
        return true;
    };
    let Some(groups) = value
        .as_array()
        .filter(|groups| groups.len() <= MAX_FOLDERS)
    else {
        return false;
    };
    let mut titles = HashSet::new();
    let mut members = HashSet::new();
    let pinned: HashSet<_> = pins["start"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_ascii_lowercase))
        .collect();
    groups.iter().all(|group| {
        let Ok(folder) = serde_json::from_value::<Folder>(group.clone()) else {
            return false;
        };
        valid_name(&folder.name)
            && titles.insert(folder.name.to_lowercase())
            && (1..=MAX_MEMBERS).contains(&folder.apps.len())
            && folder.apps.iter().all(|app| {
                let key = app.to_ascii_lowercase();
                valid_app(app) && pinned.contains(&key) && members.insert(key)
            })
    })
}

impl Pins {
    pub(crate) fn group_of(&self, name: &str) -> Option<usize> {
        self.folders
            .iter()
            .position(|g| g.apps.iter().any(|n| n.eq_ignore_ascii_case(name)))
    }

    fn detach(&mut self, name: &str) {
        if let Some(group) = self.group_of(name) {
            self.folders[group]
                .apps
                .retain(|item| !item.eq_ignore_ascii_case(name));
            if self.folders[group].apps.is_empty() {
                self.folders.remove(group);
            }
        }
    }

    pub(crate) fn toggle_start(&mut self, name: &str) {
        if let Some(index) = self.start.iter().position(|n| n.eq_ignore_ascii_case(name)) {
            self.detach(name);
            self.start.remove(index);
        } else {
            self.start.push(name.to_owned());
        }
    }

    fn pin(&mut self, name: &str) {
        if !self.start.iter().any(|s| s.eq_ignore_ascii_case(name)) {
            self.start.push(name.to_owned());
        }
    }

    fn add(&mut self, group: usize, name: &str) -> Option<usize> {
        let target = self.folders.get(group)?;
        if !valid_app(name)
            || target.apps.len() >= MAX_MEMBERS
            || self.group_of(name) == Some(group)
        {
            return None;
        }
        // Removing the last member of an earlier folder shifts the destination.
        let title = target.name.clone();
        self.detach(name);
        self.pin(name);
        let index = self.folders.iter().position(|f| f.name == title)?;
        self.folders[index].apps.push(name.to_owned());
        Some(index)
    }
}

pub(super) fn slots(d: &Desktop) -> Vec<usize> {
    // The head of each folder remains visible even if its app was uninstalled.
    let grouped: std::collections::HashMap<_, _> = d
        .pins
        .folders
        .iter()
        .flat_map(|folder| {
            folder
                .apps
                .iter()
                .enumerate()
                .map(|(i, app)| (app.to_ascii_lowercase(), i == 0))
        })
        .collect();
    let mut seen = HashSet::new();
    d.pins
        .start
        .iter()
        .enumerate()
        .filter_map(|(slot, name)| {
            let folded = name.to_ascii_lowercase();
            let visible = grouped
                .get(&folded)
                .copied()
                .unwrap_or_else(|| d.apps.position(name).is_some())
                && seen.insert(folded);
            visible.then_some(slot)
        })
        .collect()
}

pub(super) fn pin_icon<'a>(d: &'a Desktop, v: &mut View, icon: Rect, slot: usize) -> &'a str {
    let name = &d.pins.start[slot];
    let Some(index) = d.pins.group_of(name) else {
        if let Some(app) = d.apps.position(name) {
            v.app_icon(icon, -(app as isize) - 1, name);
        }
        return name;
    };
    let folder = &d.pins.folders[index];
    v.rect(icon, icon.width * 0.26, v.ink, 0.12);
    let side = icon.width * 0.39;
    for (i, item) in folder.apps.iter().take(4).enumerate() {
        let pos = |n| icon.width * (0.08 + n as f32 * 0.45);
        let r = icon.at(pos(i % 2), pos(i / 2), side, side);
        if let Some(id) = d.apps.unique(item) {
            v.app_icon(r, -(id as isize) - 1, item);
        } else {
            v.icon(r, '\u{E783}', side * 0.8, v.dim);
        }
    }
    &folder.name
}

pub(crate) fn go(d: &mut Desktop, page: Page) {
    d.query = match &page {
        Page::Rename(i) => d.pins.folders[*i].name.clone(),
        _ => String::new(),
    };
    d.draft.begin(&d.query);
    "query".clone_into(&mut d.field);
    if matches!(page, Page::Rename(_)) {
        d.draft.key(Key::Other(65), true, false);
    }
    d.start_page = page;
    d.start_search = Default::default();
    d.pending_focus = Some("query".into());
    d.menu = None;
    d.focus = None;
    d.selected = 0;
    d.scroll = 0.;
    d.max_scroll = 0.;
    d.actions.clear();
}

fn save_name(d: &mut Desktop) {
    let name = d.query.trim();
    let current = d.start_page.folder();
    if !valid_name(name) {
        d.banner("Choose a folder name with 1 to 48 characters.");
        return;
    }
    if d.pins
        .folders
        .iter()
        .enumerate()
        .any(|(i, f)| Some(i) != current && f.name.to_lowercase() == name.to_lowercase())
    {
        d.banner("That folder name is already in use.");
        return;
    }
    let index = match &d.start_page {
        Page::New(apps) => {
            if d.pins.folders.len() >= MAX_FOLDERS
                || apps
                    .iter()
                    .any(|app| !valid_app(app) || d.apps.unique(app).is_none())
            {
                d.banner("Folder unavailable. Check the apps or remove an unused folder.");
                return;
            }
            for app in apps {
                d.pins.detach(app);
                d.pins.pin(app);
            }
            d.pins.folders.push(Folder {
                name: name.into(),
                apps: apps.clone(),
            });
            d.pins.folders.len() - 1
        }
        Page::Rename(i) => {
            d.pins.folders[*i].name = name.into();
            *i
        }
        _ => return,
    };
    d.changed = true;
    go(d, Page::Open(index));
}

pub(crate) fn context(d: &Desktop, key: &str) -> Option<String> {
    let slot = key.strip_prefix("startPin:")?.parse::<usize>().ok()?;
    let name = d.pins.start.get(slot)?;
    if let Some(group) = d.pins.group_of(name) {
        return Some(format!("folderMenu:{group}"));
    }
    Some(format!("launch:{}", d.apps.position(name)?))
}

pub(crate) fn command(d: &mut Desktop, key: &str, arg: &str) {
    if key == "startPin" {
        let Some(slot) = arg.parse::<usize>().ok().and_then(|i| d.pins.start.get(i)) else {
            return;
        };
        if let Some(i) = d.pins.group_of(slot) {
            go(d, Page::Open(i));
        } else if let Some(i) = d.apps.position(slot) {
            d.command(&format!("launch:{i}"));
        }
        return;
    }
    let (verb, tail) = arg.split_once(':').unwrap_or((arg, ""));
    let number = tail.parse::<usize>().ok();
    let current = d.start_page.folder();
    match verb {
        "back" | "cancel" => {
            let page = match d.start_page {
                Page::Add(i) | Page::Rename(i) => Page::Open(i),
                _ => Page::Root,
            };
            go(d, page);
        }
        "new" => {
            if let Some(app) = number.and_then(|n| d.apps.get(n)).cloned() {
                go(d, Page::New(vec![app]));
            }
        }
        "save" => save_name(d),
        "rename" | "open" | "add" | "dissolve" => {
            let Some(i) = number.or(current).filter(|i| *i < d.pins.folders.len()) else {
                return;
            };
            match verb {
                "rename" => go(d, Page::Rename(i)),
                "open" => go(d, Page::Open(i)),
                "add" => go(d, Page::Add(i)),
                _ => {
                    d.pins.folders.remove(i);
                    d.changed = true;
                    go(d, Page::Root);
                }
            }
        }
        "move" => {
            let Some((group, index)) = tail
                .split_once(':')
                .and_then(|(a, b)| Some((a.parse().ok()?, b.parse::<usize>().ok()?)))
            else {
                return;
            };
            let Some(name) = d.apps.get(index) else {
                return;
            };
            if let Some(i) = d.pins.add(group, name) {
                d.changed = true;
                go(d, Page::Open(i));
            } else {
                d.banner("The app is already here or this folder is full.");
            }
        }
        "remove" => {
            let Some(i) = current else { return };
            let Some(name) = number
                .and_then(|n| d.pins.folders.get(i)?.apps.get(n))
                .cloned()
            else {
                return;
            };
            let last = d.pins.folders[i].apps.len() == 1;
            d.pins.detach(&name);
            d.changed = true;
            go(d, if last { Page::Root } else { Page::Open(i) });
        }
        _ => {}
    }
}

pub(super) fn prepare(d: &mut Desktop) {
    let Some(group) = d.start_page.folder() else {
        return;
    };
    let Some(folder) = d.pins.folders.get(group) else {
        go(d, Page::Root);
        return;
    };
    if matches!(d.start_page, Page::Rename(_)) {
        return;
    }
    let query = d.query.trim();
    let cache = &mut d.start_search;
    if cache.folder_rows.is_some() && cache.query == query {
        return;
    }
    let lower = query.to_lowercase();
    let app_list = matches!(d.start_page, Page::Add(_));
    let names = if app_list { &d.apps[..] } else { &folder.apps };
    let rows = cache.folder_rows.get_or_insert_default();
    rows.clear();
    rows.extend(names.iter().enumerate().filter_map(|(i, name)| {
        (matches_query(name, &lower)
            && (!app_list
                || !folder.apps.iter().any(|app| app.eq_ignore_ascii_case(name))
                    && d.apps.unique(name) == Some(i)))
        .then_some(i)
    }));
    query.clone_into(&mut cache.query);
    d.selected = 0;
    d.scroll = 0.;
}

pub(super) fn height(d: &Desktop) -> f32 {
    if matches!(d.start_page, Page::New(_) | Page::Rename(_)) {
        return 42.;
    }
    let count = d.start_search.folder_rows.as_ref().map_or(0, Vec::len);
    (count.max(2) as f32 * ROW + 4.).min(super::height_limits(d).0)
}

pub(super) fn navigate(d: &mut Desktop, k: Key) -> bool {
    if !matches!(k, Key::Up | Key::Down | Key::Enter | Key::Right) {
        return false;
    }
    if matches!(d.start_page, Page::New(_) | Page::Rename(_)) {
        if k == Key::Enter {
            save_name(d);
            return true;
        }
        return false;
    }
    prepare(d);
    let Some(rows) = &d.start_search.folder_rows else {
        return false;
    };
    let Some(&index) = rows.get(d.selected) else {
        return false;
    };
    if matches!(k, Key::Up | Key::Down) {
        d.selected = d
            .selected
            .saturating_add_signed(if k == Key::Up { -1 } else { 1 })
            .min(rows.len() - 1);
        let top = d.selected as f32 * ROW;
        d.scroll = d.scroll.clamp(
            (top + ROW - d.start_search.list_height.max(ROW)).max(0.),
            top,
        );
        return true;
    }
    match d.start_page {
        Page::Add(group) if k == Key::Enter => {
            d.command(&format!("startFolder:move:{group}:{index}"))
        }
        Page::Open(group) => {
            let name = &d.pins.folders[group].apps[index];
            let Some(app) = d.apps.unique(name) else {
                return false;
            };
            if k == Key::Right {
                return d.draft.at_end() && super::open_app_menu(d, app);
            }
            d.command(&format!("launch:{app}"));
        }
        _ => return false,
    }
    true
}

fn tool(v: &mut View, rect: Rect, glyph: char, action: &str, label: &str) {
    if v.collect_access {
        v.labels.insert(action.into(), label.into());
    }
    v.tool(rect, glyph, action);
}

pub(super) fn draw(d: &mut Desktop, v: &mut View, body: Rect) {
    let w = body.width;
    tool(
        v,
        body.at(0., 0., 34., 34.),
        '\u{e72b}',
        "startFolder:back",
        "Back",
    );
    let group = d.start_page.folder().and_then(|i| d.pins.folders.get(i));
    let editing = matches!(d.start_page, Page::New(_) | Page::Rename(_));
    let heading = match d.start_page {
        Page::New(_) => "New Start folder",
        Page::Rename(_) => "Rename folder",
        Page::Add(_) => "Add an app",
        _ => group.map_or("Folder", |f| f.name.as_str()),
    };
    let open = matches!(d.start_page, Page::Open(_));
    let controls = if open { 114. } else { 0. };
    v.text(
        body.at(42., 0., (w - 46. - controls).max(0.), 34.),
        heading,
        16.,
        v.ink,
        true,
    );
    if open {
        for (i, (glyph, cmd, label)) in [
            ('\u{e710}', "startFolder:add", "Add an app"),
            ('\u{e70f}', "startFolder:rename", "Rename folder"),
            (
                '\u{e8c1}',
                "startFolder:dissolve",
                "Ungroup and keep apps pinned",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            tool(
                v,
                body.at(w - controls + 38. * i as f32, 0., 34., 34.),
                glyph,
                cmd,
                label,
            );
        }
    }
    super::field(d, v, body.at(0., 43., w, 48.));
    if editing {
        v.button(
            body.at(0., 104., (w - 104.).max(60.), 34.),
            "Cancel",
            "startFolder:cancel",
            false,
        );
        v.button(
            body.at(w - 96., 104., 96., 34.),
            "Save",
            "startFolder:save",
            true,
        );
        return;
    }
    let Some(folder) = group else { return };
    let Some(rows) = &d.start_search.folder_rows else {
        return;
    };
    let list = body.at(0., HEADER, w, (body.height - HEADER).max(0.));
    d.start_search.list_height = list.height;
    d.max_scroll = (rows.len() as f32 * ROW - list.height).max(0.);
    d.scroll = d.scroll.clamp(0., d.max_scroll);
    v.clip(Some(list));
    if rows.is_empty() {
        v.center(list, "No matching apps", 13., v.dim, false);
    }
    for (i, &index) in rows.iter().enumerate().skip((d.scroll / ROW) as usize) {
        let y = i as f32 * ROW - d.scroll;
        if y >= list.height {
            break;
        }
        let tile = list.at(0., y, w - super::GUTTER, ROW);
        if let Page::Add(group) = d.start_page {
            let cmd = format!("startFolder:move:{group}:{index}");
            let face = v.button_face(tile, &cmd, d.selected == i);
            let name = &d.apps[index];
            v.app_icon(face.at(9., 10., 26., 26.), -(index as isize) - 1, name);
            v.text(
                face.at(46., 0., (face.width - 86.).max(0.), ROW),
                name,
                13.,
                v.ink,
                false,
            );
            v.icon(
                face.at(face.width - 30., 0., 20., ROW),
                '\u{e710}',
                14.,
                v.accent_text(),
            );
            if v.collect_access {
                v.labels
                    .insert(cmd.clone(), format!("Move {name} to {}", folder.name));
            }
            v.button_hit(tile, cmd, 10.);
            continue;
        }
        let name = &folder.apps[index];
        let launch = tile.at(0., 0., (tile.width - 42.).max(0.), ROW);
        if let Some(app) = d.apps.unique(name) {
            super::result_row(
                v,
                launch,
                name,
                format!("launch:{app}").into(),
                i == d.selected,
            );
        } else {
            v.text(
                launch.inset(6.),
                format!("{name} · Unavailable"),
                12.,
                v.dim,
                false,
            );
        }
        tool(
            v,
            tile.at(tile.width - 36., 5., 36., 36.),
            '\u{e738}',
            &format!("startFolder:remove:{index}"),
            &format!("Move {name} out of the folder"),
        );
    }
    super::scrollbar(v, list, d.scroll, d.max_scroll);
    v.clip(None);
}

pub(crate) fn reorder(d: &mut Desktop, key: Key) -> bool {
    if !d.query.trim().is_empty() || !d.start_page.root() || !d.cfg.enabled("showPinned") {
        return false;
    }
    let Some(slot) = d
        .focus
        .and_then(|i| d.actions.get(i))
        .and_then(|hit| hit.action.strip_prefix("startPin:")?.parse::<usize>().ok())
    else {
        return false;
    };
    let cols = if super::cards::enabled(d) {
        4
    } else {
        super::columns(super::list_screen(d, d.size.0))
    };
    let delta = match key {
        Key::Left => -1,
        Key::Right => 1,
        Key::Up => -(cols as isize),
        Key::Down => cols as isize,
        _ => return false,
    };
    let pins = slots(d);
    let Some(dest) = pins
        .iter()
        .position(|s| *s == slot)
        .and_then(|i| i.checked_add_signed(delta))
        .filter(|i| *i < pins.len())
    else {
        return true;
    };
    d.pins.start.swap(slot, pins[dest]);
    d.start_search.pin_slots = None;
    let top = 3. + super::CAPTION + (dest / cols) as f32 * super::TILE;
    d.scroll = d.scroll.clamp(
        (top + super::TILE - d.start_search.list_height.max(super::TILE)).max(0.),
        top,
    );
    d.pending_focus = Some(format!("startPin:{}", pins[dest]));
    d.focus = None;
    d.changed = true;
    true
}

fn group_drop(d: &Desktop, app: &str, fraction: f32) -> bool {
    (0.2..=0.8).contains(&fraction) && d.pins.group_of(app).is_none()
}

pub(super) fn drop_hint(d: &Desktop, v: &mut View, tile: Rect, to: usize) {
    let Some(drag) = d
        .pressed
        .as_ref()
        .filter(|p| p.dragged)
        .and_then(|p| p.drag.as_ref())
    else {
        return;
    };
    let crate::drag::Source::StartPin(from) = drag.source else {
        return;
    };
    if from == to {
        return;
    }
    let Some(name) = d.pins.start.get(from) else {
        return;
    };
    let fraction = (v.cursor.0 - tile.x) / tile.width;
    let colour = v.accent_text();
    if group_drop(d, name, fraction) {
        v.rect(tile.inset(2.), 12., colour, 0.12);
        v.outline(tile.inset(2.), 12., colour, 0.85, 1.5);
    } else {
        let x = if fraction > 0.5 { tile.width - 3. } else { 0. };
        v.rect(tile.at(x, 6., 3., tile.height - 12.), 1.5, colour, 1.);
    }
}

pub(crate) fn drop_pin(d: &mut Desktop, from: usize, target: Option<&Hit>, x: f32) {
    let Some(hit) = target else { return };
    let Some(to) = hit
        .action
        .strip_prefix("startPin:")
        .and_then(|s| s.parse::<usize>().ok())
    else {
        return;
    };
    if from == to || d.panel != "start" || !d.start_page.root() {
        return;
    }
    let (Some(app), Some(other)) = (d.pins.start.get(from), d.pins.start.get(to)) else {
        return;
    };
    let fraction = (x - hit.rect.x) / hit.rect.width;
    if group_drop(d, app, fraction) {
        if d.apps.unique(app).is_none() {
            d.banner("This app name is ambiguous. Choose a unique shortcut before grouping.");
            return;
        }
        if let Some(group) = d.pins.group_of(other) {
            let name = app.clone();
            if d.pins.add(group, &name).is_some() {
                d.changed = true;
                d.start_search.pin_slots = None;
            } else {
                d.banner("Folder is full.");
            }
        } else if d.apps.unique(other).is_none() {
            d.banner("This app name is ambiguous. Choose a unique shortcut before grouping.");
        } else {
            let names = vec![other.clone(), app.clone()];
            go(d, Page::New(names));
        }
        return;
    }
    let target = to + usize::from(fraction > 0.5) - usize::from(from < to);
    let name = d.pins.start.remove(from);
    d.pins.start.insert(target, name);
    d.start_search.pin_slots = None;
    d.changed = true;
}

pub(crate) fn ghost(d: &Desktop, v: &mut View, slot: usize, point: (f32, f32)) {
    if slot >= d.pins.start.len() {
        return;
    }
    let side = 48.;
    let r = Rect::new(point.0 - side / 2., point.1 - side / 2., side, side);
    v.layer("drag:start-pin", r);
    v.effect(Effect::Ghost { tilt: 0. });
    v.glass(r, 13., 0.92, 0.4);
    pin_icon(d, v, r.inset(6.), slot);
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::Event;
    use serde_json::json;

    fn desktop() -> Desktop {
        let mut d = Desktop::new();
        d.overlay = false;
        d.open("start");
        d.set_apps(
            ["Alpha", "Beta", "Gamma", "Delta", "Echo", "Fox"]
                .map(String::from)
                .into(),
        );
        d.pins = Pins {
            start: d.apps.to_vec(),
            ..Default::default()
        };
        d
    }

    fn hit(slot: usize) -> Hit {
        Hit {
            action: format!("startPin:{slot}"),
            rect: Rect::new(slot as f32 * 100., 10., 100., 80.),
        }
    }

    #[test]
    fn drag_cancel_create_reorder_and_reopen_preserve_the_visible_order() {
        let mut d = desktop();
        d.input(Event::Down(Some(hit(0)), 50., 50., None));
        d.input(Event::Move(150., 50.));
        d.input(Event::Up(Some(hit(1)), 150., 50.));
        assert!(matches!(d.start_page, Page::New(_)));
        d.input(Event::Key(Key::Escape, false, false));
        assert!(d.pins.folders.is_empty());
        drop_pin(&mut d, 0, Some(&hit(1)), 150.);
        d.query = "  Tools  ".into();
        d.input(Event::Key(Key::Enter, false, false));
        assert_eq!(d.pins.folders[0].name, "Tools");
        assert_eq!(d.pins.folders[0].apps, ["Beta", "Alpha"]);
        d.command("startFolder:back");
        assert_eq!(slots(&d), [1, 2, 3, 4, 5]);
        d.actions = vec![hit(1)];
        d.focus = Some(0);
        d.input(Event::Key(Key::Right, true, false));
        assert_eq!(d.pending_focus.as_deref(), Some("startPin:2"));
        assert_eq!(context(&d, "startPin:2").as_deref(), Some("folderMenu:0"));
        d.command("startPin:2");
        assert!(matches!(d.start_page, Page::Open(0)));
        d.command("startFolder:rename");
        d.query = "Work".into();
        d.command("startFolder:save");
        let saved = json!(d.pins);
        assert!(valid_saved(&saved));
        let restored: Pins = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.folders[0].name, "Work");
        assert_eq!(restored.start, d.pins.start);
        assert_eq!(restored.group_of("ALPHA"), Some(0));
    }

    #[test]
    fn folder_move_shift_search_remove_and_dissolve_keep_apps_pinned() {
        let mut d = desktop();
        for (index, title) in ["Tools", "Media"].into_iter().enumerate() {
            d.command(&format!("startFolder:new:{index}"));
            d.query = title.into();
            d.command("startFolder:save");
            d.command("startFolder:back");
        }
        d.command("startFolder:move:1:0");
        assert_eq!(d.pins.folders.len(), 1);
        assert_eq!(d.pins.folders[0].name, "Media");
        assert!(matches!(d.start_page, Page::Open(0)));
        d.command("startFolder:add");
        d.query = "ga".into();
        prepare(&mut d);
        assert_eq!(d.start_search.folder_rows.as_deref(), Some([2].as_slice()));
        assert!(navigate(&mut d, Key::Enter));
        assert_eq!(d.pins.folders[0].apps, ["Beta", "Alpha", "Gamma"]);
        d.set_apps(vec!["Gamma".into(), "Beta".into()]);
        d.command("startFolder:remove:1");
        assert!(d.pins.group_of("Alpha").is_none());
        d.command("startFolder:dissolve");
        assert!(d.start_page.root() && d.pins.folders.is_empty());
        assert_eq!(
            d.pins.start,
            ["Alpha", "Beta", "Gamma", "Delta", "Echo", "Fox"]
        );
    }

    #[test]
    fn existing_folder_drop_invalidates_slots_and_missing_head_can_still_be_removed() {
        let mut d = desktop();
        d.command("startFolder:new:0");
        d.query = "Tools".into();
        d.command("startFolder:save");
        d.command("startFolder:back");
        super::super::prepare_search(&mut d);
        assert_eq!(super::super::List::new(&d).pinned.len(), 6);
        drop_pin(&mut d, 1, Some(&hit(0)), 50.);
        super::super::prepare_search(&mut d);
        assert_eq!(super::super::List::new(&d).pinned.len(), 5);
        d.set_apps(vec!["Beta".into()]);
        assert_eq!(slots(&d), [0]);
        d.command("startPin:0");
        assert!(!navigate(&mut d, Key::Right));
        d.command("startFolder:remove:0");
        assert_eq!(d.pins.folders[0].apps, ["Beta"]);
        d.command("pinStart:0");
        assert!(d.start_page.root() && d.pins.folders.is_empty());
        assert!(slots(&d).is_empty());
    }

    #[test]
    fn reject_duplicate_or_invalid_folder_memberships_and_accept_old_pins() {
        assert!(valid_saved(&json!({"start":["Alpha"]})));
        for groups in [
            json!([{"name":"","apps":["Alpha"]}]),
            json!([{"name":"Work","apps":[]}]),
            json!([{"name":"Work","apps":["Ghost"]}]),
            json!([{"name":"Work","apps":["Alpha","ALPHA"]}]),
            json!([{"name":"Work","apps":["Alpha"]},{"name":"work","apps":["Beta"]}]),
            json!([{"name":"Work","apps":["Alpha"]},{"name":"Home","apps":["Alpha"]}]),
        ] {
            assert!(!valid_saved(
                &json!({"start":["Alpha","Beta"],"folders":groups})
            ));
        }
    }

    #[test]
    #[ignore = "offscreen Start folders with synthetic catalogue and Windows text metrics"]
    fn trial_start_folders_fit_a_narrow_menu_and_keep_add_actions_clipped() {
        let mut d = desktop();
        d.cfg.set_text("startSize", "Compact");
        d.command("startFolder:new:0");
        for action in [
            "startFolder:save",
            "startFolder:add",
            "startFolder:move:0:1",
        ] {
            super::super::prepare_search(&mut d);
            let height = super::super::size(&d, 360.).1.min(280.);
            for zoom in [0.75, 1., 1.35] {
                let bounds = Rect::new(0., 0., 360. * zoom, height * zoom);
                let mut v = View::new(bounds.width, bounds.height, (-1., -1.), false);
                v.layer("start", bounds);
                v.page(bounds, zoom, |v, r| super::super::draw(&mut d, v, r));
                assert!(v.hits.iter().any(|h| h.action == action));
                for h in &v.hits {
                    let r = h.rect;
                    let inset = 18. * zoom - 0.01;
                    assert!(
                        r.x >= inset
                            && r.y >= inset
                            && r.x + r.width <= bounds.width - inset
                            && r.y + r.height <= bounds.height - inset,
                        "{h:?} exceeds {bounds:?}"
                    );
                }
            }
            if action == "startFolder:save" {
                d.query = "Tools".into();
            }
            d.command(action);
        }
        assert_eq!(d.pins.folders[0].apps, ["Alpha", "Beta"]);
    }
}
