//! The library is session-only. Settings hold public IDs, sign-in intent and explicit pins.
mod library;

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

#[derive(Default)]
enum Page {
    #[default]
    Auto,
    Library,
    Setup,
    Songs {
        id: String,
        name: String,
        filter: String,
        scroll: f32,
    },
}

#[derive(Default)]
pub struct Player {
    pub spotify: Spotify,
    pins: Vec<Playlist>,
    page: Page,
    results: library::Results,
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

    fn playlist(&self, id: &str) -> Option<&Playlist> {
        self.spotify
            .playlists()
            .iter()
            .chain(&self.pins)
            .find(|p| p.id == id)
    }

    pub(crate) fn enter(&mut self, spotify_only: bool) {
        self.page = if spotify_only {
            Page::Library
        } else {
            Page::Auto
        };
    }

    pub fn leave(&mut self) {
        self.spotify.clear_tracks();
        self.results = library::Results::default();
        self.page = Page::Auto;
    }

    pub(crate) fn browsing_tracks(&self) -> bool {
        matches!(self.page, Page::Songs { .. })
    }

    fn back_to_library(&mut self) -> (String, f32) {
        self.spotify.clear_tracks();
        self.results.invalidate();
        match std::mem::replace(&mut self.page, Page::Library) {
            Page::Songs { filter, scroll, .. } => (filter, scroll),
            _ => (String::new(), 0.),
        }
    }

    pub fn accepts_text(&self) -> bool {
        match self.page {
            Page::Auto => false,
            Page::Songs { .. } | Page::Setup => true,
            Page::Library => self.spotify.connected() || !self.pins.is_empty(),
        }
    }

    pub fn submit(&self) -> Option<&'static str> {
        matches!(self.page, Page::Setup).then_some("connect")
    }

    pub(crate) fn search_more(&mut self, query: &str) -> Result<(), &'static str> {
        if query.trim().is_empty() || self.spotify.busy() {
            return Ok(());
        }
        match self.page {
            Page::Songs { .. } if self.spotify.has_more() => self.spotify.load_more(),
            Page::Library if self.spotify.has_more_playlists() => {
                self.spotify.load_more_playlists()
            }
            _ => Ok(()),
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
        self.player.leave();
        self.player.spotify.disconnect()
    }

    pub(crate) fn poll_spotify(&mut self) -> bool {
        let loading_page = self.player.spotify.busy_loading();
        let changed = self.player.spotify.poll();
        if changed {
            self.remember_spotify(self.player.spotify.remembered());
            self.player.results.invalidate();
            if self.player.browsing_tracks() && self.player.spotify.track_playlist().is_none() {
                self.player.page = Page::Library;
                self.query.clear();
                self.scroll = 0.;
            }
        }
        // Never resume a search following a user-initiated playback or authorisation.
        if changed
            && loading_page
            && self.panel == "player"
            && let Err(reason) = self.player.search_more(&self.query)
        {
            self.banner(reason);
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
    if matches!(verb, "auto" | "only") {
        if d.local.active() {
            d.stop_local();
        }
        d.media.select_spotify(verb == "only");
        d.track = d.media.current();
        d.home.seek_preview = None;
    }
    let player = &mut d.player;
    match verb {
        "auto" | "only" => {
            player.leave();
            player.enter(verb == "only");
        }
        "library" => {
            (d.query, d.scroll) = player.back_to_library();
            return Ok(());
        }
        "setup" => player.page = Page::Setup,
        "paste" if matches!(player.page, Page::Setup) => {
            let text = paste_text().ok_or("No short text available to paste")?;
            let value = text.trim();
            if !glass_platform::spotify::valid_client_id(value) {
                return Err("Expected a 32-character public client ID");
            }
            d.query = value.into();
            return Ok(());
        }
        "connect" if matches!(player.page, Page::Setup) => {
            player.spotify.connect(&d.query)?;
            player.page = Page::Library;
            d.cfg.set_text("spotifyApp", d.query.trim());
            d.changed = true;
        }
        "refresh" => player.spotify.refresh()?,
        "disconnect" => {
            d.query.clear();
            d.scroll = 0.;
            d.disconnect_spotify()?;
            d.player.page = Page::Library;
            return Ok(());
        }
        "pin" | "unpin" if matches!(player.page, Page::Library) => {
            if verb == "unpin" {
                player.pins.retain(|p| p.id != id);
            } else {
                let row = player
                    .spotify
                    .playlists()
                    .iter()
                    .find(|row| row.id == id)
                    .ok_or("Playlist unavailable. Refresh the list.")?;
                player.pin(id, &row.name.clone())?;
            }
            player.results.invalidate();
            d.changed = true;
            return Ok(());
        }
        "external"
            if player.playlist(id).is_some()
                || matches!(&player.page, Page::Songs { id: current, .. } if current == id) =>
        {
            return open_playlist(id)
                .then_some(())
                .ok_or("Windows could not open Spotify.");
        }
        "open" if matches!(player.page, Page::Library) => {
            let name = player
                .playlist(id)
                .ok_or("Playlist unavailable. Refresh the list.")?
                .name
                .clone();
            player.spotify.load_tracks(id)?;
            player.page = Page::Songs {
                id: id.into(),
                name,
                filter: std::mem::take(&mut d.query),
                scroll: d.scroll,
            };
        }
        "more" | "retry"
            if matches!(player.page, Page::Library)
                && (player.spotify.has_more_playlists()
                    || player.spotify.playlist_error().is_some()) =>
        {
            return player.spotify.load_more_playlists();
        }
        "more" | "retry" | "allow" | "play" | "song"
            if let Page::Songs { id: current, .. } = &player.page
                && player.spotify.track_playlist() == Some(current.as_str()) =>
        {
            let spotify = &mut player.spotify;
            return match verb {
                "more" if spotify.has_more() => spotify.load_more(),
                "retry" if spotify.track_error().is_some() => spotify.load_more(),
                "allow" if !spotify.can_play() => {
                    spotify.connect_playback(d.cfg.text("spotifyApp"))
                }
                "play" if current == id && spotify.can_play() => spotify.play(current, None),
                "song" if spotify.can_play() && spotify.tracks().iter().any(|s| s.id == id) => {
                    spotify.play(current, Some(id))
                }
                _ => Err("Playback selection has changed."),
            };
        }
        _ => return Err("Playlist selection has changed"),
    }
    player.results.invalidate();
    d.query.clear();
    if matches!(player.page, Page::Setup) {
        d.query.push_str(d.cfg.text("spotifyApp"));
    }
    d.scroll = 0.;
    Ok(())
}

fn list_top(d: &Desktop) -> f32 {
    CARD_TOP + Home::player_height(d.track.as_ref()) + if d.track.is_some() { 52. } else { 12. }
}

pub(super) fn height(d: &Desktop) -> f32 {
    2. * INSET + list_top(d) + d.player.list_height()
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
    let mut body = r.inset(INSET);
    // On short displays the player scrolls away first, keeping the list reachable.
    let top = list_top(d);
    let lead = (top + d.player.min_height().min(body.height) - body.height).clamp(0., top);
    let shift = d.scroll.clamp(0., lead);
    let clip = body;
    body.y -= shift;
    v.clip(Some(clip));
    let w = body.width;
    let library = !matches!(d.player.page, Page::Auto);
    let source = if d.local.active() {
        "Local audio"
    } else if d.track.as_ref().is_some_and(|t| is_spotify(&t.source)) {
        "Spotify"
    } else if d.media.spotify_only() {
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
            ("auto", "Auto", !library && !d.local.active()),
            ("only", "Spotify", library),
        ]
        .into_iter(),
    );
    if v.collect_access {
        v.labels.insert("close".into(), "Close player".into());
        v.labels
            .insert("loadAudio".into(), "Choose local audio".into());
        v.labels
            .insert("stopAudio".into(), "Stop local audio".into());
    }
    v.tool(body.at(w - 32., 0., 32., 32.), '\u{e711}', "close");
    let card = body.at(0., CARD_TOP, w, Home::player_height(d.track.as_ref()));
    d.home
        .player(v, card, d.track.as_ref(), d.cfg.enabled("album"));
    if d.track.is_some() {
        let volume = card.at(0., card.height + 8., w, 32.);
        volume_control(v, volume, d.player_volume());
    }
    let list = body.at(0., top, w, (body.height + lead - top).max(1.));
    d.max_scroll = lead
        + d.player
            .draw_library(v, list, &d.query, (d.scroll - lead).max(0.));
    v.clip(Some(r));
}

fn field(v: &mut View, rect: Rect, text: &str, hint: &str) {
    v.rect(rect, 10., v.ink, 0.075);
    v.entry_text("query", rect.inset(7.), text, hint, 13.);
    if v.collect_access {
        v.labels.insert("query".into(), hint.into());
    }
    v.hit(rect, "query");
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "0123456789abcdefghijkl";

    #[test]
    fn no_implicit_library_or_playback_request_on_entry() {
        let mut p = Player::default();
        assert_eq!(p.list_height(), 0.);
        assert!(!p.accepts_text());
        p.enter(true);
        assert!(p.list_height() > 0.);
        assert!(!p.accepts_text());
        assert!(!p.spotify.busy());
        p.page = Page::Setup;
        assert_eq!(p.submit(), Some("connect"));
        assert!(p.accepts_text());
        p.leave();
        assert!(matches!(p.page, Page::Auto));
        assert!(!p.spotify.busy());
    }

    #[test]
    fn back_restores_playlist_search_but_closing_drops_track_state() {
        let mut p = Player::default();
        let tracks = || Page::Songs {
            id: ID.into(),
            name: "Night".into(),
            filter: "ni".into(),
            scroll: 72.,
        };
        p.page = tracks();
        assert!(p.browsing_tracks());
        assert_eq!(p.back_to_library(), ("ni".into(), 72.));
        assert!(!p.browsing_tracks());
        p.page = tracks();
        p.leave();
        p.enter(false);
        assert!(!p.accepts_text() && !p.browsing_tracks());
        assert_eq!(p.list_height(), 0.);
        p.leave();
        p.enter(true);
        assert!(matches!(p.page, Page::Library));
        assert_eq!(p.back_to_library(), (String::new(), 0.));
        assert!(!p.spotify.busy());
    }

    #[test]
    fn saved_pins_reject_invalid_links_and_exclude_temporary_data() {
        let mut player = Player::restore(Some(&json!([
            {"id": ID, "name": "Music"}, {"id": ID, "name":"Duplicate"}, {"id":"bad","name":"Invalid"}
        ])));
        player.page = Page::Songs {
            id: ID.into(),
            name: "Music".into(),
            filter: "private search".into(),
            scroll: 68.,
        };
        assert_eq!(player.save(), json!([{"id":ID,"name":"Music"}]));
        player.leave();
        player.enter(true);
        let mut v = View::new(400., 500., (0., 0.), true);
        let area = Rect::new(8., 8., 380., 250.);
        v.layer("player", area);
        player.draw_library(&mut v, area, "MUSIC", 0.);
        assert!(
            v.hits
                .iter()
                .any(|h| h.action == format!("music:external:{ID}"))
        );
        assert!(
            v.hits
                .iter()
                .any(|h| h.action == format!("music:unpin:{ID}"))
        );
        assert!(!v.hits.iter().any(|h| matches!(
            h.action.as_str(),
            "music:pinned" | "music:add" | "music:library" | "music:allow"
        )));
        v.reset(400., 500., (0., 0.), false);
        player.draw_library(&mut v, area, "zzz", 0.);
        assert!(
            !v.hits
                .iter()
                .any(|h| h.action.starts_with("music:external:"))
        );
    }

    #[test]
    fn pin_limit_and_leaving_player_keep_explicit_pins_intact() {
        let mut player = Player::default();
        for i in 0..PIN_LIMIT {
            player.pin(&format!("{i:022}"), "Playlist").unwrap();
        }
        let saved = player.save();
        assert!(player.pin(ID, "Overflow").is_err());
        player.leave();
        assert!(player.spotify.playlists().is_empty());
        assert_eq!(player.save(), saved);
        assert_eq!(Player::restore(Some(&saved)).pins.len(), PIN_LIMIT);
    }
}
