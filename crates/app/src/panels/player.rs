//! The library is session-only. Settings hold public IDs, sign-in intent and explicit pins.
mod library;

use super::home::{Home, tab_strip};
use crate::desktop::Desktop;
use glass_platform::{
    catalog::display_name,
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
pub(super) const PROGRESS_FILL: u32 = 0xffffff;
pub(super) const PROGRESS_INK: u32 = 0x111317;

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

fn source_name(track: &Track) -> &str {
    display_name(&track.source).unwrap_or("Media")
}

pub(crate) fn metadata(track: &Track) -> (&str, &str) {
    let source = source_name(track);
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

fn prefer_cover(mode: &str, spotify: bool, compact: bool) -> bool {
    mode == "Artwork" || (mode == "Automatic" && (spotify || compact))
}

// Draw the fallback at the allocated size, even if Spotify is on another device.
pub(super) fn spotify_mark(v: &mut View, r: Rect) {
    let w = r.width;
    v.rect(r, w * 0.5, 0xffffff, 1.);
    if v.light_surface() {
        v.outline(r.inset(0.5), w * 0.5, 0x15191f, 0.24, 1.);
    }
    for (i, weight) in [0.087, 0.074, 0.059].into_iter().enumerate() {
        let k = i as f32;
        let point = |t: f32| {
            (
                r.x + w * (0.19 + 0.044 * k + (0.63 - 0.087 * k) * t),
                r.y + w * (0.35 + 0.28 * (t - 0.39).powi(2) + 0.15 * k - 0.035),
            )
        };
        let mut a = point(0.);
        for step in 1..=8 {
            let b = point(step as f32 / 8.);
            v.line(a.0, a.1, b.0, b.1, w * weight, 0x15191f);
            a = b;
        }
    }
}

pub(crate) fn media_image(
    v: &mut View,
    rect: Rect,
    track: &Track,
    cfg: &crate::settings::Settings,
) {
    let spotify = is_spotify(&track.source);
    let prefer = prefer_cover(cfg.text("mediaImage"), spotify, cfg.compact_layout());
    let cover_only = prefer && (spotify || cfg.compact_layout()) && track.artwork.is_some();
    let app = if cover_only || spotify {
        None
    } else {
        glass_platform::catalog::resolve_media_icon(&track.source)
    };
    if let Some(bytes) = track
        .artwork
        .as_ref()
        .filter(|_| prefer || (!spotify && app.is_none()))
    {
        v.photo(
            rect,
            bytes.clone(),
            (rect.width * if cover_only { 12. / 44. } else { 0.29 }).min(13.),
            1.,
            0.5,
        );
        if let Some(id) = app {
            let side = (rect.width * 0.47).clamp(14., 24.);
            let badge = rect.at(rect.width - side + 2., rect.height - side + 2., side, side);
            v.rect(badge, side * 0.5, v.base, 0.96);
            v.app_icon(badge.inset(1.5), id, source_name(track));
        }
    } else if spotify {
        spotify_mark(v, rect);
    } else if let Some(id) = app {
        v.app_icon(rect, id, source_name(track));
    } else {
        v.icon(
            rect,
            '\u{e8d6}',
            (rect.width * 0.62).min(26.),
            v.accent_text(),
        );
    }
}

pub(crate) fn media_position(track: &Track, preview: Option<u32>) -> u32 {
    preview
        .filter(|_| track.can_seek)
        .unwrap_or(track.position)
        .min(track.duration)
}

/// Returns the drawn length so an interactive timeline can add its own thumb.
pub(crate) fn progress_rail(v: &mut View, rail: Rect, position: u32, duration: u32) -> Option<f32> {
    if duration == 0 || rail.width <= 0. || rail.height <= 0. {
        return None;
    }
    let radius = rail.height * 0.5;
    let width = rail.width * (position.min(duration) as f32 / duration as f32);
    if v.light_surface() {
        v.rect(rail.inset(-1.), radius + 1., PROGRESS_INK, 0.55);
    } else {
        v.rect(rail, radius, PROGRESS_FILL, 0.15);
    }
    v.rect(Rect { width, ..rail }, radius, PROGRESS_FILL, 1.);
    Some(width)
}

/// Clip the same circular face instead of scaling a second shape. Reuse the
/// media timeline, so paused playback and seeking never need a separate timer.
pub(crate) fn play_face(
    v: &mut View,
    face: Rect,
    track: &Track,
    preview: Option<u32>,
    show_progress: bool,
    hover: f32,
) -> u32 {
    let radius = face.height * 0.5;
    if show_progress && track.duration > 0 {
        let empty = glass_ui::style::mix(0x91969f, 0xbfc5cd, hover);
        v.rect(face, radius, empty, 1.);
        let position = media_position(track, preview);
        if position > 0 {
            let outer = v.current_clip();
            let height = face.height * (position as f32 / track.duration as f32);
            let fill = face.at(0., face.height - height, face.width, height);
            v.clip(Some(outer.map_or(fill, |r| fill.intersection(r))));
            v.rect(face, radius, PROGRESS_FILL, 1.);
            v.clip(outer);
        }
    } else {
        v.rect(face, radius, PROGRESS_FILL, 1.);
    }
    if v.light_surface() {
        v.outline(face.inset(0.5), radius - 0.5, PROGRESS_INK, 0.38, 1.);
    }
    PROGRESS_INK
}

pub(crate) fn transport(track: Option<&Track>) -> [(&'static str, char, f32, bool); 3] {
    [
        (
            "prev",
            '\u{e892}',
            12.,
            track.is_some_and(|t| t.can_previous),
        ),
        (
            "play",
            if track.is_some_and(|t| t.playing) {
                '\u{e769}'
            } else {
                '\u{e768}'
            },
            14.,
            track.is_some_and(|t| t.can_toggle),
        ),
        ("next", '\u{e893}', 12., track.is_some_and(|t| t.can_next)),
    ]
}

/// Expanded player and window preview share capability checks, hit targets,
/// disabled ink and the same seek-aware progress face.
pub(super) fn transport_row(
    v: &mut View,
    first: Rect,
    step: f32,
    track: &Track,
    preview: Option<u32>,
    show_progress: bool,
) {
    for (index, (action, glyph, size, enabled)) in transport(Some(track)).into_iter().enumerate() {
        let button = first.at(index as f32 * step, 0., first.width, first.height);
        if !enabled {
            v.icon(
                button,
                glyph,
                size,
                glass_ui::style::mix(v.base, v.dim, 0.55),
            );
            continue;
        }
        let face = v.button_face(button, action, false);
        let ink = if action == "play" {
            let hover = v.fade("media-play", v.over(button));
            play_face(v, face, track, preview, show_progress, hover)
        } else {
            v.ink
        };
        v.icon(face, glyph, size * face.height / button.height, ink);
        v.button_hit(button, action, button.height * 0.5);
    }
}

mod playback;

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
    playback_track: Option<(String, String)>,
}

impl Player {
    pub(crate) fn restore_library(&mut self, manual_setup: bool) {
        self.page = if manual_setup {
            Page::Setup
        } else {
            Page::Library
        };
    }

    pub(crate) fn start_sign_in(
        &mut self,
        cfg: &mut crate::settings::Settings,
    ) -> Result<(), &'static str> {
        self.spotify.connect(cfg.sign_in_client("spotifyApp"))?;
        cfg.pin_client("spotifyApp");
        Ok(())
    }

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
        self.forget_playback();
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
        let visible = matches!(self.panel.as_str(), "player" | "settings")
            || self.cfg.enabled("media") && self.needs_pill("pill");
        let configured = self.cfg.enabled("media") && self.cfg.pill_active("pill");
        if !visible && configured && !self.player.spotify.busy() {
            return false;
        }
        let loading_page = self.player.spotify.busy_loading();
        let interacting = self.player.spotify.changing_mode() || self.player.spotify.authorizing();
        let changed = self.player.spotify.poll();
        if changed {
            self.remember_spotify(self.player.spotify.remembered());
            self.player.results.invalidate();
            if interacting && self.panel == "player" && matches!(self.player.page, Page::Auto) {
                self.banner(self.player.spotify.message());
            }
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
            if !visible && !configured {
                spotify.pause();
            } else if visible
                && !cfg!(test)
                && !spotify.remembered()
                && self.writable
                && glass_platform::session::available()
            {
                spotify.resume(self.cfg.text("spotifyApp"));
            }
        }
        self.sync_playback(changed) || changed
    }
}

pub fn command(d: &mut Desktop, action: &str) -> Result<(), &'static str> {
    if !d.cfg.enabled(crate::plugins::SPOTIFY.key) && action != "auto" {
        return Err("Enable Spotify in Plugins first.");
    }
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
        "openSpotify" => return playback::open_app(d),
        "state" => return player.spotify.read_playback(),
        "shuffle" => return player.spotify.toggle_shuffle(),
        "repeat" => return player.spotify.cycle_repeat(),
        "allow"
            if player.spotify.connected()
                && (!player.spotify.can_read_playback() || !player.spotify.can_play()) =>
        {
            return player.spotify.connect_playback(d.cfg.text("spotifyApp"));
        }
        "auto" | "only" => {
            player.leave();
            player.enter(verb == "only");
        }
        "library" => {
            (d.query, d.scroll) = player.back_to_library();
            return Ok(());
        }
        "setup" if d.cfg.default_client("spotifyApp").is_some() => {
            player.start_sign_in(&mut d.cfg)?;
            player.page = Page::Library;
            d.changed = true;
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
        "cancel" => return player.spotify.cancel_sign_in(),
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
        "current" => {
            let id = player
                .current_playlist()
                .ok_or("No active Spotify playlist.")?
                .to_owned();
            player.browse_playlist(id, &mut d.query, d.scroll)?;
            if !d.media.spotify_only() {
                d.media.select_spotify(true);
                d.track = d.media.current();
                d.home.seek_preview = None;
            }
        }
        "open" if matches!(player.page, Page::Library) && player.playlist(id).is_some() => {
            player.browse_playlist(id.to_owned(), &mut d.query, d.scroll)?;
        }
        "more" | "retry"
            if matches!(player.page, Page::Library)
                && (player.spotify.has_more_playlists()
                    || player.spotify.playlist_error().is_some()) =>
        {
            return player.spotify.load_more_playlists();
        }
        "more" | "retry" | "play" | "song"
            if let Page::Songs { id: current, .. } = &player.page
                && player.spotify.track_playlist() == Some(current.as_str()) =>
        {
            let spotify = &mut player.spotify;
            return match verb {
                "more" if spotify.has_more() => spotify.load_more(),
                "retry" if spotify.track_error().is_some() => spotify.load_more(),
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
    CARD_TOP
        + Home::player_height(d.track.as_ref())
        + if d.track.is_some() { 52. } else { 12. }
        + if playback::visible(d) {
            playback::HEIGHT
        } else {
            0.
        }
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
    if d.cfg.enabled(crate::plugins::SPOTIFY.key) {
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
    }
    if v.collect_access {
        v.labels.insert("close".into(), "Close player".into());
        v.labels
            .insert("loadAudio".into(), "Choose local audio".into());
        v.labels
            .insert("stopAudio".into(), "Stop local audio".into());
    }
    v.tool(body.at(w - 32., 0., 32., 32.), '\u{e711}', "close");
    let card = body.at(0., CARD_TOP, w, Home::player_height(d.track.as_ref()));
    d.home.player(v, card, d.track.as_ref(), &d.cfg);
    if d.track.is_some() {
        let volume = card.at(0., card.height + 8., w, 32.);
        volume_control(v, volume, d.player_volume());
    }
    if playback::visible(d) {
        d.player
            .playback_controls(v, body.at(0., top - playback::HEIGHT, w, 34.));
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
    fn automatic_artwork_follows_spotify_without_overriding_explicit_choices() {
        for compact in [false, true] {
            assert!(prefer_cover("Automatic", true, compact));
            assert_eq!(prefer_cover("Automatic", false, compact), compact);
            for spotify in [true, false] {
                assert!(!prefer_cover("App icon", spotify, compact));
                assert!(prefer_cover("Artwork", spotify, compact));
            }
        }
    }

    fn sample_track(source: &str) -> Track {
        Track {
            title: "Song".into(),
            artist: "Artist".into(),
            source: source.into(),
            playing: true,
            position: 25,
            duration: 100,
            can_seek: true,
            can_toggle: true,
            can_previous: true,
            can_next: true,
            tint: None,
            artwork: None,
        }
    }

    #[test]
    fn media_labels_and_overrides_share_the_source_name_without_rewriting_the_id() {
        for id in ["firefox.EXE", "Mozilla.Firefox_n80bbvh6b1yt2!App"] {
            let mut t = sample_track(id);
            t.artist.clear();
            assert_eq!(metadata(&t), ("Song", "Firefox"));
            t.title.clear();
            assert_eq!(metadata(&t), ("Firefox", ""));
            assert_eq!(t.source, id);
        }
    }

    #[test]
    fn preview_and_expanded_transport_share_capabilities_and_seek_progress() {
        use glass_ui::view::Paint;
        let mut track = sample_track("Spotify");
        track.can_previous = false;
        let first = Rect::new(4., 0., 32., 32.);
        for step in [40., 48.] {
            for (enabled, preview, height) in [
                (true, None, Some(8.)),
                (true, Some(50), Some(16.)),
                (false, None, None),
            ] {
                let mut v = View::new(160., 32., (-1., -1.), false);
                v.accent = 0xffcc00;
                transport_row(&mut v, first, step, &track, preview, enabled);
                let hits = v.hits.iter().map(|h| h.action.as_str()).collect::<Vec<_>>();
                assert_eq!(hits, ["play", "next"]);
                let fill = v
                    .layers
                    .iter()
                    .flat_map(|l| &l.items)
                    .find(|i| matches!(i.paint, Paint::Fill(16., PROGRESS_FILL, 1.)))
                    .unwrap();
                assert_eq!(fill.clip.map(|r| r.height), height);
            }
        }
    }

    #[test]
    fn spotify_cover_replaces_the_white_fallback() {
        use glass_ui::view::Paint;
        let mut t = sample_track("Spotify.exe");
        let mut v = View::new(200., 80., (-1., -1.), false);
        let cfg = crate::settings::Settings::default();
        let area = Rect::new(0., 0., 32., 32.);
        v.layer("fallback", area);
        media_image(&mut v, area, &t, &cfg);
        assert!(matches!(
            v.layers[0].items[0].paint,
            Paint::Fill(_, 0xffffff, 1.)
        ));
        t.artwork = Some(std::sync::Arc::from(
            &include_bytes!("../../assets/author.png")[..],
        ));
        v.layer("cover", area);
        media_image(&mut v, area, &t, &cfg);
        assert_eq!(v.layers[1].items.len(), 1);
        assert!(matches!(v.layers[1].items[0].paint, Paint::Photo { .. }));
    }

    #[test]
    fn playback_fill_is_white_for_every_source_even_with_a_yellow_accent() {
        use crate::settings::{Kind, Settings, colours};
        use glass_ui::view::Paint;
        let mut cfg = Settings::default();
        let theme = cfg
            .rows(1)
            .into_iter()
            .find(|row| row.key == "theme")
            .unwrap();
        let Kind::Choice(themes) = theme.kind else {
            panic!("Missing theme choices")
        };
        let area = Rect::new(0., 0., 32., 32.);
        for source in [
            "Firefox.exe",
            "Spotify.exe",
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
            "vlc.exe",
            "Local audio",
            "Other",
        ] {
            let track = sample_track(source);
            for &name in themes {
                cfg.set_text("theme", name);
                for hover in [0., 1.] {
                    let mut v = View::new(32., 32., (-1., -1.), false);
                    colours::apply(&cfg, &mut v);
                    v.accent = 0xffcc00;
                    let ink = play_face(&mut v, area, &track, None, true, hover);
                    let items = &v.layers[0].items;
                    let fill = &items[1];
                    assert!(
                        matches!(fill.paint, Paint::Fill(_, 0xffffff, 1.)),
                        "{source}"
                    );
                    assert_eq!(fill.clip, Some(Rect::new(0., 24., 32., 8.)));
                    let Paint::Fill(_, empty, _) = items[0].paint else {
                        panic!()
                    };
                    for colour in [empty, 0xffffff] {
                        assert!(glass_ui::style::contrast(ink, colour) >= 4.5);
                    }
                }
            }
        }
    }

    #[test]
    fn shared_progress_rail_clamps_to_the_timeline_and_never_intercepts_clicks() {
        for height in [2., 4.] {
            let area = Rect::new(12., 8., 80., height);
            let mut v = View::new(120., 32., (-1., -1.), false);
            v.layer("timeline", Rect::new(0., 0., 120., 32.));
            assert_eq!(progress_rail(&mut v, area, 3, 0), None);
            assert!(v.layers[0].items.is_empty());
            assert_eq!(progress_rail(&mut v, area, 30, 120), Some(20.));
            assert_eq!(progress_rail(&mut v, area, 240, 120), Some(80.));
            assert!(v.hits.is_empty());
        }
    }

    #[test]
    fn a_paused_track_seek_and_unknown_duration_use_the_same_clipped_button() {
        let mut track = Track {
            position: 30,
            playing: false,
            can_next: false,
            can_previous: false,
            ..sample_track("Firefox.exe")
        };
        let face = Rect::new(10., 10., 28., 28.);
        for (preview, seconds, show, fill) in [
            (None, 120, true, 7.),
            (Some(60), 120, true, 14.),
            (Some(140), 120, true, 28.),
            (None, 0, true, 0.),
            (None, 120, false, 0.),
        ] {
            track.duration = seconds;
            let mut v = View::new(90., 90., (-1., -1.), false);
            let outer = Rect::new(0., 1., 60., 62.);
            v.layer("button", outer);
            v.clip(Some(outer));
            play_face(&mut v, face, &track, preview, show, 0.);
            assert_eq!(v.current_clip(), Some(outer));
            let items = &v.layers[0].items;
            assert_eq!(items.len(), if fill > 0. { 2 } else { 1 });
            if fill > 0. {
                assert_eq!(
                    items[1].clip,
                    Some(Rect::new(10., 38. - outer.y - fill, 28., fill))
                );
            }
        }
    }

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
