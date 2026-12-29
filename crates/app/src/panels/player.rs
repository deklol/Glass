//! The library is session-only. Settings hold public IDs, sign-in intent and explicit pins.
use super::home::{Home, tab_strip};
use crate::desktop::Desktop;
use glass_platform::{
    player::{open_playlist, paste_text},
    sources::{Track, is_spotify},
    spotify::{Playlist, REDIRECT_URI, Spotify, valid_playlist_id},
};
use glass_ui::view::{Rect, View};
use serde_json::{Value, json};

const PIN_LIMIT: usize = 64;
const INSET: f32 = 18.;
const CARD_TOP: f32 = 42.;
const TAB_HEIGHT: f32 = 33.;
const LIST_HEADER: f32 = 60.;
const ROW: f32 = 42.;

pub(crate) fn greeting(hour: u32, name: &str) -> String {
    let period = match hour {
        0..12 => "morning",
        12..18 => "afternoon",
        _ => "evening",
    };
    if name.is_empty() {
        format!("Good {period}")
    } else {
        format!("Good {period}, {name}")
    }
}

pub(crate) fn metadata(track: &Track) -> (&str, &str) {
    let source = if is_spotify(&track.source) {
        "Spotify"
    } else {
        track.source.strip_suffix(".exe").unwrap_or(&track.source)
    };
    let title = track.title.trim();
    let artist = track.artist.trim();
    if title.is_empty() {
        (source, artist)
    } else if artist.is_empty() && !title.eq_ignore_ascii_case(source) {
        (title, source)
    } else {
        (title, artist)
    }
}

pub(crate) fn transport(track: &Track) -> [(&'static str, char, f32, bool); 3] {
    [
        ("prev", '\u{e892}', 12., track.can_previous),
        (
            "play",
            if track.playing {
                '\u{e769}'
            } else {
                '\u{e768}'
            },
            14.,
            track.can_toggle,
        ),
        ("next", '\u{e893}', 12., track.can_next),
    ]
}

#[derive(Default, PartialEq, Clone, Copy)]
enum Tab {
    #[default]
    Pinned,
    Library,
    Add,
    Connect,
}

#[derive(Default)]
pub struct Player {
    pub spotify: Spotify,
    pins: Vec<Playlist>,
    pending: Option<String>,
    tab: Tab,
}

fn playlist_id(link: &str) -> Option<&str> {
    let link = link.trim();
    let id = if let Some(path) = link.strip_prefix("https://open.spotify.com/playlist/") {
        path.split(['?', '#']).next()?.trim_end_matches('/')
    } else {
        link.strip_prefix("spotify:playlist:").unwrap_or(link)
    };
    valid_playlist_id(id).then_some(id)
}

impl Player {
    pub fn restore(data: Option<&Value>) -> Self {
        let mut player = Self::default();
        if let Some(pins) = data.and_then(Value::as_array) {
            for row in pins.iter().take(PIN_LIMIT) {
                if let (Some(id), Some(name)) = (row["id"].as_str(), row["name"].as_str()) {
                    let _ = player.pin(id, name);
                }
            }
        }
        player
    }

    pub fn save(&self) -> Value {
        Value::Array(
            self.pins
                .iter()
                .map(|p| json!({"id": p.id, "name": p.name}))
                .collect(),
        )
    }

    fn pin(&mut self, id: &str, name: &str) -> Result<(), &'static str> {
        let name = name.trim();
        if !valid_playlist_id(id) || name.is_empty() || name.contains(char::is_control) {
            return Err("Choose a playlist and give it a name");
        }
        if self.pins.iter().any(|p| p.id == id) {
            return Err("This playlist is already pinned");
        }
        if self.pins.len() >= PIN_LIMIT {
            return Err("Unpin a playlist before adding another");
        }
        self.pins.push(Playlist {
            id: id.into(),
            name: name.chars().take(128).collect(),
        });
        Ok(())
    }

    fn rows(&self) -> &[Playlist] {
        if self.tab == Tab::Pinned {
            &self.pins
        } else {
            self.spotify.playlists()
        }
    }

    fn list_height(&self) -> f32 {
        match self.tab {
            Tab::Add | Tab::Connect => 173.,
            Tab::Library if !self.spotify.connected() => 84.,
            Tab::Pinned if self.pins.is_empty() => 48.,
            // Filtering never moves the search field while typing.
            _ => LIST_HEADER + ROW * self.rows().len().clamp(1, 6) as f32,
        }
    }

    pub fn leave(&mut self) {
        self.pending = None;
        if self.tab != Tab::Pinned && !self.spotify.connected() && !self.spotify.busy() {
            self.tab = Tab::Pinned;
        } else if self.tab != Tab::Pinned {
            self.tab = Tab::Library;
        }
    }

    pub fn accepts_text(&self) -> bool {
        match self.tab {
            Tab::Pinned => !self.pins.is_empty(),
            Tab::Library => self.spotify.connected(),
            Tab::Connect | Tab::Add => true,
        }
    }

    pub fn submit(&self) -> Option<&'static str> {
        match self.tab {
            Tab::Add => Some("save"),
            Tab::Connect => Some("connect"),
            _ => None,
        }
    }
}

impl Desktop {
    fn remember_spotify(&mut self, enabled: bool) {
        if self.cfg.enabled("spotifyLink") != enabled {
            self.cfg.toggle("spotifyLink");
            self.settings_search = Default::default();
            self.changed = true;
        }
    }

    pub(crate) fn disconnect_spotify(&mut self) -> Result<(), &'static str> {
        self.remember_spotify(false);
        self.player.spotify.disconnect()
    }

    pub(crate) fn poll_spotify(&mut self) -> bool {
        let changed = self.player.spotify.poll();
        if changed {
            self.remember_spotify(self.player.spotify.remembered());
        }
        let spotify = &mut self.player.spotify;
        if !spotify.busy() && self.cfg.enabled("spotifyLink") {
            let wanted = self.panel == "player"
                || self.panel == "settings"
                || self.cfg.enabled("media") && self.cfg.pill_active("pill");
            if !wanted {
                spotify.pause();
            } else if !cfg!(test)
                && !spotify.remembered()
                && self.writable
                && glass_platform::session::available()
            {
                spotify.resume(self.cfg.text("spotifyApp"));
            }
        }
        changed
    }
}

pub fn command(d: &mut Desktop, action: &str) -> Result<(), &'static str> {
    let (verb, id) = action.split_once(':').unwrap_or((action, ""));
    let player = &mut d.player;
    match verb {
        "auto" | "only" => {
            if d.local.active() {
                d.stop_local();
            }
            d.media.select_spotify(verb == "only");
            d.track = d.media.current();
            d.home.seek_preview = None;
            return Ok(());
        }
        "pinned" => player.tab = Tab::Pinned,
        "library" => player.tab = Tab::Library,
        "add" => player.tab = Tab::Add,
        "setup" => player.tab = Tab::Connect,
        "paste" if matches!(player.tab, Tab::Add | Tab::Connect) => {
            let text = paste_text().ok_or("No short text available to paste")?;
            if player.tab == Tab::Add {
                let id = playlist_id(&text).ok_or("Copy a Spotify playlist link first")?;
                player.pending = Some(id.into());
            } else {
                let value = text.trim();
                if !glass_platform::spotify::valid_client_id(value) {
                    return Err("Expected a 32-character public client ID");
                }
                d.query = value.into();
            }
            return Ok(());
        }
        "connect" if player.tab == Tab::Connect => {
            player.spotify.connect(&d.query)?;
            player.tab = Tab::Library;
            d.cfg.set_text("spotifyApp", d.query.trim());
            d.changed = true;
        }
        "refresh" => player.spotify.refresh()?,
        "disconnect" => {
            d.query.clear();
            d.scroll = 0.;
            return d.disconnect_spotify();
        }
        "save" if player.tab == Tab::Add => {
            let id = player
                .pending
                .clone()
                .ok_or("Paste a playlist link first")?;
            player.pin(&id, &d.query)?;
            player.tab = Tab::Pinned;
            d.changed = true;
        }
        "pin" => {
            let row = player
                .spotify
                .playlists()
                .iter()
                .find(|row| row.id == id)
                .ok_or("Playlist unavailable. Refresh the list.")?;
            player.pin(id, &row.name.clone())?;
            d.changed = true;
            return Ok(());
        }
        "unpin" => {
            player.pins.retain(|p| p.id != id);
            if player.tab == Tab::Pinned && player.pins.is_empty() {
                d.query.clear();
                d.scroll = 0.;
            }
            d.changed = true;
            return Ok(());
        }
        "open" if player.rows().iter().any(|p| p.id == id) => {
            if !open_playlist(id) {
                return Err("Windows could not open the Spotify app");
            }
            // Opening a playlist is navigation. Source changes stay explicit.
            return Ok(());
        }
        _ => return Err("Playlist selection has changed"),
    }
    player.pending = None;
    d.query.clear();
    if player.tab == Tab::Connect {
        d.query.push_str(d.cfg.text("spotifyApp"));
    }
    d.scroll = 0.;
    Ok(())
}

fn tabs_top(d: &Desktop) -> f32 {
    CARD_TOP + Home::player_height(d.track.as_ref()) + if d.track.is_some() { 52. } else { 12. }
}

pub(super) fn height(d: &Desktop) -> f32 {
    2. * INSET + tabs_top(d) + TAB_HEIGHT + 8. + d.player.list_height()
}

pub(super) fn volume_control(
    v: &mut View,
    area: Rect,
    level: Option<glass_platform::sources::Volume>,
) {
    if let Some(level) = level {
        super::mixer::slider(v, area, level, "playerMute", "appLevel");
    } else {
        v.icon(area.at(0., 0., 32., 32.), '\u{e74f}', 15., v.dim);
        v.text(
            area.at(40., 0., area.width - 40., 32.),
            "App volume unavailable",
            12.,
            v.dim,
            false,
        );
    }
}

pub fn draw(d: &mut Desktop, v: &mut View, r: Rect) {
    let body = r.inset(INSET);
    let w = body.width;
    let only = d.media.spotify_only();
    let source = if d.local.active() {
        "Local audio"
    } else if d.track.as_ref().is_some_and(|t| is_spotify(&t.source)) {
        "Spotify"
    } else if only {
        "Spotify · idle"
    } else {
        "Now playing"
    };
    v.text(body.at(0., 0., w - 186., 33.), source, 19., v.ink, true);
    tab_strip(
        v,
        body.at(w - 178., 0., 138., TAB_HEIGHT),
        "music",
        [
            ("auto", "Auto", !only && !d.local.active()),
            ("only", "Spotify", only && !d.local.active()),
        ]
        .into_iter(),
    );
    v.tool(body.at(w - 32., 0., 32., 32.), '\u{e711}', "close");
    let card = body.at(0., CARD_TOP, w, Home::player_height(d.track.as_ref()));
    d.home
        .player(v, card, d.track.as_ref(), d.cfg.enabled("album"));
    if d.track.is_some() {
        let volume = card.at(0., card.height + 8., w, 32.);
        volume_control(v, volume, d.player_volume());
    }
    let player = &d.player;
    let y = tabs_top(d);
    tab_strip(
        v,
        body.at(0., y, w, TAB_HEIGHT),
        "music",
        [
            ("pinned", "Pinned", player.tab == Tab::Pinned),
            (
                "library",
                "Playlists",
                matches!(player.tab, Tab::Library | Tab::Connect),
            ),
            ("add", "+ Link", player.tab == Tab::Add),
        ]
        .into_iter(),
    );
    let top = y + TAB_HEIGHT + 8.;
    let list = body.at(0., top, w, (body.height - top).max(1.));
    v.clip(Some(list));
    d.max_scroll = match player.tab {
        Tab::Pinned if player.pins.is_empty() => {
            v.center(
                list,
                "Choose + Link to pin your first playlist",
                13.,
                v.dim,
                false,
            );
            0.
        }
        Tab::Add | Tab::Connect => {
            let limit = (player.list_height() - list.height).max(0.);
            let y = -d.scroll.clamp(0., limit);
            let connect = player.tab == Tab::Connect;
            let (hint, first, second, action, title) = if connect {
                (
                    "Public client ID",
                    "Public ID only. Installed Glass remembers sign-in.",
                    REDIRECT_URI.to_owned(),
                    "music:connect",
                    "Connect",
                )
            } else {
                (
                    "Playlist name",
                    "Copy a playlist link in Spotify, then paste it here.",
                    player.pending.as_ref().map_or_else(
                        || "No link selected".into(),
                        |id| format!("Selected · {id}"),
                    ),
                    "music:save",
                    "Pin playlist",
                )
            };
            v.text(list.at(2., y, w - 4., 23.), first, 13., v.ink, true);
            v.text(list.at(2., y + 26., w - 4., 22.), second, 12., v.dim, false);
            field(v, list.at(0., y + 55., w, 35.), &d.query, hint);
            v.button(
                list.at(0., y + 99., 104., 32.),
                if connect { "Paste ID" } else { "Paste link" },
                "music:paste",
                false,
            );
            v.button(list.at(w - 119., y + 99., 119., 32.), title, action, true);
            if connect && w >= 300. {
                v.button(
                    list.at(110., y + 99., w - 235., 32.),
                    "Guide",
                    "accounts:spotify",
                    false,
                );
            }
            let notice = if connect {
                "Register the redirect above. Read-only access."
            } else {
                "Only the playlist ID and name are saved."
            };
            v.text(
                list.at(1., y + 140., w - 2., 22.),
                notice,
                12.,
                v.dim,
                false,
            );
            limit
        }
        Tab::Library if !player.spotify.connected() => {
            let busy = player.spotify.busy();
            let message = match player.spotify.message() {
                "" => "Connect to browse your Spotify playlists.",
                status => status,
            };
            v.text(list.at(2., 3., w - 4., 32.), message, 12., v.ink, false);
            if busy {
                v.button(
                    list.at(0., 47., 106., 34.),
                    "Cancel",
                    "music:disconnect",
                    false,
                );
            } else if player.spotify.remembered() {
                v.button(list.at(0., 47., 114., 34.), "Retry", "music:refresh", true);
                v.button(
                    list.at(122., 47., w - 122., 34.),
                    "Disconnect",
                    "music:disconnect",
                    false,
                );
            } else {
                v.button(list.at(0., 47., 114., 34.), "Connect", "music:setup", true);
                v.button(
                    list.at(122., 47., w - 122., 34.),
                    "Pin a link instead",
                    "music:add",
                    false,
                );
            }
            0.
        }
        _ => rows(v, player, list, &d.query, d.scroll),
    };
    v.clip(Some(r));
}

fn field(v: &mut View, rect: Rect, text: &str, hint: &str) {
    v.rect(rect, 10., v.ink, 0.075);
    v.entry_text("query", rect.inset(7.), text, hint, 13.);
    v.hit(rect, "query");
}

fn rows(v: &mut View, player: &Player, area: Rect, query: &str, scroll: f32) -> f32 {
    let library = player.tab == Tab::Library;
    let w = area.width;
    if library {
        v.button(
            area.at(w - 182., 0., 78., 32.),
            "Refresh",
            "music:refresh",
            false,
        );
        v.button(
            area.at(w - 100., 0., 100., 32.),
            "Disconnect",
            "music:disconnect",
            false,
        );
    }
    field(
        v,
        area.at(0., 0., if library { w - 188. } else { w }, 32.),
        query,
        "Filter playlists",
    );
    let message = if library && player.spotify.message() != "Connected to Spotify." {
        player.spotify.message()
    } else {
        "Select a playlist to open it in Spotify."
    };
    v.text(area.at(3., 34., w - 6., 23.), message, 12., v.dim, false);
    let viewport = area.at(0., LIST_HEADER, w, (area.height - LIST_HEADER).max(1.));
    v.clip(Some(viewport));
    let search = query.trim().to_lowercase();
    let matches = |p: &&Playlist| search.is_empty() || p.name.to_lowercase().contains(&search);
    let mut rows = player.rows().iter().filter(matches);
    let count = if search.is_empty() {
        player.rows().len()
    } else {
        rows.clone().count()
    };
    let height = count as f32 * ROW;
    let limit = (height - viewport.height).max(0.);
    let offset = scroll.clamp(0., limit);
    if count == 0 {
        let label = if !search.is_empty() {
            "No matching playlists"
        } else {
            "No available playlists"
        };
        v.center(viewport.at(0., 0., w, ROW), label, 13., v.dim, false);
    }
    let first = (offset / ROW) as usize;
    for (i, p) in rows.by_ref().enumerate().skip(first) {
        let y = i as f32 * ROW - offset;
        if y >= viewport.height {
            break;
        }
        let row = viewport.at(0., y, w - 46., 38.);
        let open = format!("music:open:{}", p.id);
        let row_face = v.button_face(row, &open, false);
        v.rect(row_face, 10., v.ink, 0.05);
        v.icon(row.at(4., 0., 32., 38.), '\u{e8d6}', 16., v.accent);
        v.text(
            row.at(40., 0., row.width - 65., 38.),
            &p.name,
            13.,
            v.ink,
            false,
        );
        v.icon(
            row.at(row.width - 26., 0., 22., 38.),
            '\u{e8a7}',
            12.,
            v.dim,
        );
        v.button_hit(row, open, 10.);
        let pinned = !library || player.pins.iter().any(|pin| pin.id == p.id);
        let (glyph, action) = if pinned {
            ('\u{e77a}', "unpin")
        } else {
            ('\u{e718}', "pin")
        };
        v.tool(
            viewport.at(w - 43., y, 34., 38.),
            glyph,
            format!("music:{action}:{}", p.id),
        );
    }
    if limit > 0. {
        let thumb = (viewport.height * viewport.height / height).max(12.);
        v.rect(
            viewport.at(
                w - 4.,
                (viewport.height - thumb) * offset / limit,
                3.,
                thumb,
            ),
            2.,
            v.dim,
            0.5,
        );
    }
    limit
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "0123456789abcdefghijkl";

    #[test]
    fn playlist_area_grows_to_six_rows_and_only_accepts_visible_edits() {
        let mut p = Player::default();
        assert_eq!(p.list_height(), 48.);
        assert!(!p.accepts_text());
        for count in 1..=8 {
            p.pin(&format!("{count:022}"), "Test").unwrap();
            assert_eq!(p.list_height(), 60. + count.min(6) as f32 * 42.);
            assert!(p.accepts_text());
        }
        p.tab = Tab::Library;
        assert!(!p.accepts_text());
        assert_eq!(p.list_height(), 84.);
        for tab in [Tab::Add, Tab::Connect] {
            p.tab = tab;
            assert!(p.accepts_text());
            assert_eq!(p.list_height(), 173.);
        }
    }

    #[test]
    fn only_playlist_identifiers_survive_pasting() {
        for prefix in [
            "",
            "spotify:playlist:",
            "https://open.spotify.com/playlist/",
        ] {
            assert_eq!(playlist_id(&format!("{prefix}{ID}")), Some(ID));
        }
        assert_eq!(
            playlist_id(&format!(
                "https://open.spotify.com/playlist/{ID}?si=ignored"
            )),
            Some(ID)
        );
        for uri in [
            "spotify:track:",
            "https://example.org/playlist/",
            "spotify:playlist:bad/",
        ] {
            assert_eq!(playlist_id(&format!("{uri}{ID}")), None);
        }
    }

    #[test]
    fn pin_limit_and_disconnect_leave_explicit_pins_intact() {
        let mut player = Player::default();
        for i in 0..PIN_LIMIT {
            player.pin(&format!("{i:022}"), "Playlist").unwrap();
        }
        let saved = player.save();
        assert!(player.pin(ID, "Overflow").is_err());
        player.spotify.disconnect().unwrap();
        assert!(player.spotify.playlists().is_empty());
        assert_eq!(player.save(), saved);
        assert_eq!(Player::restore(Some(&saved)).pins.len(), PIN_LIMIT);
    }

    #[test]
    fn saved_pins_reject_invalid_links_and_exclude_temporary_data() {
        let mut player = Player::restore(Some(&json!([
            {"id": ID, "name": "Music"}, {"id": ID, "name":"Duplicate"}, {"id":"bad","name":"Invalid"}
        ])));
        player.pending = Some("unsaved".into());
        assert_eq!(player.save(), json!([{"id":ID,"name":"Music"}]));
        let mut v = View::new(400., 500., (0., 0.), true);
        let area = Rect::new(8., 8., 380., 250.);
        v.layer("player", area);
        rows(&mut v, &player, area, "MUSIC", 0.);
        assert!(
            v.hits
                .iter()
                .any(|h| h.action == format!("music:open:{ID}"))
        );
        assert!(
            v.hits
                .iter()
                .any(|h| h.action == format!("music:unpin:{ID}"))
        );
        v.reset(400., 500., (0., 0.), false);
        rows(&mut v, &player, area, "zzz", 0.);
        assert!(!v.hits.iter().any(|h| h.action.starts_with("music:open:")));
    }
}
