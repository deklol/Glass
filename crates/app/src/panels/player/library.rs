//! The Spotify source opens directly into playlists. Only visible rows create controls.
use super::{Page, Player, Playlist, REDIRECT_URI, Rect, View, field};
use crate::panels::start::matches_query;
use glass_platform::spotify::{Song, Spotify};

const PLAYLIST_ROW: f32 = 42.;
const SONG_ROW: f32 = 50.;
const TOOLBAR: f32 = 42.;
const LIST_HEADER: f32 = 72.;
const STATUS: f32 = 40.;
const SETUP: f32 = 176.;

#[derive(Clone, Copy)]
enum Item {
    Pin(usize),
    Playlist(usize),
    Song(usize),
}

#[derive(Default)]
pub(super) struct Results {
    query: String,
    valid: bool,
    rows: Vec<Item>,
}

impl Results {
    pub(super) fn invalidate(&mut self) {
        self.valid = false;
    }

    // Cache indices only. A repaint or scroll does not rescan names or copy metadata.
    fn update(
        &mut self,
        query: &str,
        pins: &[Playlist],
        playlists: &[Playlist],
        songs: Option<&[Song]>,
    ) {
        let query = query.trim();
        if self.valid && self.query == query {
            return;
        }
        self.valid = true;
        query.clone_into(&mut self.query);
        self.rows.clear();
        let key = query.to_lowercase();
        if let Some(songs) = songs {
            self.rows
                .extend(songs.iter().enumerate().filter_map(|(i, song)| {
                    (matches_query(&song.name, &key) || matches_query(&song.artist, &key))
                        .then_some(Item::Song(i))
                }));
            return;
        }
        self.rows.extend(
            pins.iter()
                .enumerate()
                .filter_map(|(i, p)| matches_query(&p.name, &key).then_some(Item::Pin(i))),
        );
        self.rows
            .extend(playlists.iter().enumerate().filter_map(|(i, p)| {
                (matches_query(&p.name, &key) && !pins.iter().any(|pin| pin.id == p.id))
                    .then_some(Item::Playlist(i))
            }));
    }
}

impl Player {
    fn header(&self) -> f32 {
        match self.page {
            Page::Auto => 0.,
            Page::Setup => SETUP,
            Page::Library if !self.spotify.connected() => {
                if self.pins.is_empty() {
                    88.
                } else {
                    88. + LIST_HEADER
                }
            }
            Page::Library => LIST_HEADER + STATUS,
            Page::Songs { .. } => TOOLBAR + LIST_HEADER + STATUS,
        }
    }

    fn data_size(&self) -> (usize, f32) {
        match self.page {
            Page::Auto | Page::Setup => (0, 0.),
            Page::Songs { .. } => (self.spotify.tracks().len().max(1), SONG_ROW),
            Page::Library if !self.spotify.connected() => (self.pins.len(), PLAYLIST_ROW),
            Page::Library => (
                self.spotify.playlists().len().max(self.pins.len()).max(1),
                PLAYLIST_ROW,
            ),
        }
    }

    pub(super) fn list_height(&self) -> f32 {
        let (count, row) = self.data_size();
        self.header() + count.min(6) as f32 * row
    }

    pub(super) fn min_height(&self) -> f32 {
        let (count, row) = self.data_size();
        self.header() + count.min(1) as f32 * row
    }

    pub(super) fn draw_library(
        &mut self,
        v: &mut View,
        area: Rect,
        query: &str,
        scroll: f32,
    ) -> f32 {
        let spotify = &self.spotify;
        let header = self.header();
        let (len, step) = self.data_size();
        let outer = v.current_clip();
        let clip = outer.map_or(area, |rect| rect.intersection(area));
        let lead = (self.min_height() - area.height).max(0.);
        let body = area.at(0., -scroll.min(lead), area.width, area.height);
        v.clip(Some(clip));
        match &self.page {
            Page::Setup => setup(v, body, query),
            Page::Library if !spotify.connected() => login(v, body, spotify),
            Page::Auto | Page::Library => {}
            Page::Songs { id, name, .. } => songs_header(v, body, id, name),
        }
        if len == 0 {
            v.clip(outer);
            return lead;
        }
        let songs = self.browsing_tracks();
        self.results.update(
            query,
            &self.pins,
            spotify.playlists(),
            songs.then(|| spotify.tracks()),
        );
        let toolbar = body.at(0., header - LIST_HEADER, body.width, LIST_HEADER);
        let ready = spotify.connected() || songs;
        if ready {
            let status = body.at(0., header - LIST_HEADER - STATUS, body.width, STATUS);
            notice(v, status, spotify, songs);
        }
        let count = self.results.rows.len();
        search(v, toolbar, query, spotify, &self.page, count);
        let viewport = body.at(
            0.,
            header,
            body.width,
            (body.height + lead - header).max(step),
        );
        v.clip(Some(clip.intersection(viewport)));
        let height = count as f32 * step;
        let limit = (height - viewport.height).max(0.);
        let offset = (scroll - lead).clamp(0., limit);
        if count == 0 {
            let label = if spotify.busy() {
                "Loading…"
            } else if !query.trim().is_empty() {
                "No matches. Try a shorter search."
            } else if songs {
                "No songs to show"
            } else {
                "No playlists to show"
            };
            v.center(
                viewport.at(0., 0., viewport.width, step),
                label,
                13.,
                v.dim,
                false,
            );
        }
        let first = (offset / step) as usize;
        let last = (((offset + viewport.height) / step).ceil() as usize).min(count);
        let playing = spotify
            .playback()
            .and_then(Result::ok)
            .filter(|state| state.playlist.as_deref() == spotify.track_playlist())
            .and_then(|state| state.track.as_deref());
        for index in first..last {
            let row = viewport.at(
                0.,
                index as f32 * step - offset,
                viewport.width - 8.,
                step - 4.,
            );
            let available = !spotify.busy() || spotify.busy_loading();
            match self.results.rows[index] {
                Item::Song(i) => {
                    if let Some(song) = spotify.tracks().get(i) {
                        if playing == Some(song.id.as_str()) {
                            v.rect(row, 10., v.accent, 0.14);
                        }
                        song_row(v, row, song, available && spotify.can_play());
                    }
                }
                Item::Pin(i) => {
                    if let Some(pin) = self.pins.get(i) {
                        playlist_row(v, row, pin, true, spotify.connected(), available);
                    }
                }
                Item::Playlist(i) => {
                    if let Some(list) = spotify.playlists().get(i) {
                        playlist_row(v, row, list, false, true, available);
                    }
                }
            }
        }
        if limit > 0. {
            let thumb = (viewport.height * viewport.height / height).max(12.);
            v.rect(
                viewport.at(
                    viewport.width - 4.,
                    (viewport.height - thumb) * offset / limit,
                    3.,
                    thumb,
                ),
                2.,
                v.dim,
                0.5,
            );
        }
        v.clip(outer);
        lead + limit
    }
}

pub(super) fn tool(v: &mut View, r: Rect, glyph: char, action: &str, label: &str) {
    if v.collect_access {
        v.labels.insert(action.into(), label.into());
    }
    v.tool(r, glyph, action);
}

fn setup(v: &mut View, area: Rect, query: &str) {
    let w = area.width;
    v.text(
        area.at(2., 0., w - 4., 22.),
        "Read playlists with your public client ID",
        13.,
        v.ink,
        true,
    );
    v.text(
        area.at(2., 24., w - 4., 22.),
        REDIRECT_URI,
        12.,
        v.dim,
        false,
    );
    field(v, area.at(0., 52., w, 35.), query, "Public client ID");
    let step = (w - 16.) / 3.;
    for (i, (label, action)) in [
        ("Paste ID", "music:paste"),
        ("Guide", "accounts:spotify"),
        ("Connect", "music:connect"),
    ]
    .into_iter()
    .enumerate()
    {
        v.button(
            area.at(i as f32 * (step + 8.), 96., step, 32.),
            label,
            action,
            i == 2,
        );
    }
    message(
        v,
        area.at(0., 135., w, STATUS),
        "Register this redirect. Glass can remember sign-in. Playback requires separate approval.",
    );
}

fn login(v: &mut View, area: Rect, spotify: &Spotify) {
    let hint = match spotify.message() {
        "" => "Connect to browse your Spotify playlists.",
        s => s,
    };
    message(v, area.at(0., 0., area.width, STATUS), hint);
    let button = area.at(0., 44., 110., 34.);
    if spotify.busy() {
        v.button(button, "Cancel", "music:cancel", false);
    } else if spotify.remembered() {
        v.button(button, "Retry", "music:refresh", true);
        v.button(
            area.at(118., 44., 110., 34.),
            "Disconnect",
            "music:disconnect",
            false,
        );
    } else {
        v.button(button, "Connect", "music:setup", true);
        v.button(
            area.at(118., 44., 110., 34.),
            "Setup guide",
            "accounts:spotify",
            false,
        );
    }
}

fn songs_header(v: &mut View, area: Rect, id: &str, name: &str) {
    tool(
        v,
        area.at(0., 0., 32., 32.),
        '\u{e72b}',
        "music:library",
        "Back to playlists",
    );
    v.text(
        area.at(38., 0., area.width - 172., 32.),
        name,
        15.,
        v.ink,
        true,
    );
    v.button(
        area.at(area.width - 130., 0., 130., 32.),
        "Open playlist",
        format!("music:external:{id}"),
        false,
    );
}

pub(super) fn message(v: &mut View, area: Rect, value: &str) {
    let lines = glass_ui::view::wrap(value, area.width - 4., 12.);
    let start = if lines.len() > 1 { 2. } else { 11. };
    for (index, line) in lines.into_iter().take(2).enumerate() {
        v.text(
            area.at(2., start + index as f32 * 17., area.width - 4., 17.),
            line,
            12.,
            v.dim,
            false,
        );
    }
}

fn latest_status<'a>(message: &'a str, page_error: Option<&'a str>) -> &'a str {
    match message {
        "" | "Connected to Spotify." => page_error.unwrap_or(message),
        _ => message,
    }
}

fn notice(v: &mut View, area: Rect, spotify: &Spotify, songs: bool) {
    let error = if songs {
        spotify.track_error()
    } else {
        spotify.playlist_error()
    };
    let status = latest_status(spotify.message(), error);
    let hint = match status {
        "" | "Connected to Spotify." if !songs => "Choose a playlist to see its songs.",
        "" | "Connected to Spotify." if spotify.can_play() => {
            "Select any song to play it on your active Spotify device."
        }
        "" | "Connected to Spotify." => {
            "Enable playback to control your active Spotify device. Spotify Premium is required."
        }
        _ => status,
    };
    message(v, area, hint);
}

fn search(v: &mut View, area: Rect, query: &str, spotify: &Spotify, page: &Page, count: usize) {
    let w = area.width;
    let (hint, unit, more, error, reserved) = if let Page::Songs { id, .. } = page {
        let target = area.at(w - 134., 0., 134., 34.);
        let can_play = spotify.can_play() && (!spotify.busy() || spotify.busy_loading());
        if can_play {
            v.button(target, "Play playlist", format!("music:play:{id}"), true);
        }
        (
            "Search songs or artists",
            "song",
            spotify.has_more(),
            spotify.track_error(),
            if can_play { 142. } else { 0. },
        )
    } else {
        if spotify.connected() && !spotify.busy() {
            tool(
                v,
                area.at(w - 34., 0., 34., 34.),
                '\u{e72c}',
                "music:refresh",
                "Refresh playlists",
            );
        }
        (
            "Search playlists",
            "playlist",
            spotify.has_more_playlists(),
            spotify.playlist_error(),
            42.,
        )
    };
    field(v, area.at(0., 0., (w - reserved).max(1.), 34.), query, hint);
    let unit = if query.trim().is_empty() {
        unit
    } else {
        "match"
    };
    let suffix = if count == 1 {
        ""
    } else if unit == "match" {
        "es"
    } else {
        "s"
    };
    let text = format!("{count} {unit}{suffix}");
    v.text(area.at(3., 37., w - 110., 30.), text, 12., v.dim, false);
    if !spotify.busy() {
        let button = area.at(w - 102., 37., 102., 30.);
        if error.is_some() {
            v.button(button, "Retry", "music:retry", false);
        } else if more {
            v.button(button, "Load more", "music:more", false);
        }
    }
}

fn playlist_row(
    v: &mut View,
    area: Rect,
    playlist: &Playlist,
    pinned: bool,
    online: bool,
    available: bool,
) {
    let row = area.at(0., 0., area.width - 40., area.height);
    let verb = if online { "open" } else { "external" };
    let action = format!("music:{verb}:{}", playlist.id);
    let face = if available {
        v.button_face(row, &action, false)
    } else {
        row
    };
    v.rect(face, 10., v.ink, 0.05);
    v.icon(
        row.at(4., 0., 32., row.height),
        '\u{e8d6}',
        16.,
        v.accent_text(),
    );
    v.text(
        row.at(40., 0., row.width - 68., row.height),
        &playlist.name,
        13.,
        v.ink,
        false,
    );
    let glyph = if online { '\u{e76c}' } else { '\u{e8a7}' };
    v.icon(
        row.at(row.width - 28., 0., 24., row.height),
        glyph,
        12.,
        v.dim,
    );
    if available {
        if v.collect_access {
            let verb = if online {
                "Show songs"
            } else {
                "Open in Spotify"
            };
            v.labels
                .insert(action.clone(), format!("{verb} · {}", playlist.name));
        }
        v.button_hit(row, action, 10.);
    }
    let (glyph, verb, label) = if pinned {
        ('\u{e77a}', "unpin", "Unpin")
    } else {
        ('\u{e718}', "pin", "Pin")
    };
    let key = format!("music:{verb}:{}", playlist.id);
    if v.collect_access {
        v.labels
            .insert(key.clone(), format!("{label} {}", playlist.name));
    }
    v.tool(area.at(area.width - 36., 0., 36., area.height), glyph, key);
}

fn song_row(v: &mut View, row: Rect, song: &Song, playable: bool) {
    let action = playable.then(|| format!("music:song:{}", song.id));
    let face = action
        .as_ref()
        .map_or(row, |k| v.button_face(row, k, false));
    v.rect(face, 10., v.ink, 0.05);
    let icon = if playable { '\u{e768}' } else { '\u{e8d6}' };
    v.icon(row.at(4., 0., 34., row.height), icon, 15., v.accent_text());
    v.text(
        row.at(42., 3., row.width - 50., 21.),
        &song.name,
        13.,
        v.ink,
        true,
    );
    v.text(
        row.at(42., 24., row.width - 50., 18.),
        &song.artist,
        12.,
        v.dim,
        false,
    );
    if let Some(action) = action {
        if v.collect_access {
            v.labels.insert(
                action.clone(),
                format!("Play {} · {}", song.name, song.artist),
            );
        }
        v.button_hit(row, action, 10.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_retryable_page_error_does_not_hide_a_newer_playback_result() {
        let pending = Some("Playlist unavailable");
        assert_eq!(
            latest_status("Connected to Spotify.", pending),
            "Playlist unavailable"
        );
        for message in [
            "Approving playback",
            "Device unavailable",
            "Playback requested",
        ] {
            assert_eq!(latest_status(message, pending), message);
        }
    }

    fn song(id: &str) -> Song {
        Song {
            id: id.into(),
            name: "Winter".into(),
            artist: "Björk".into(),
        }
    }

    #[test]
    fn searches_loaded_songs_by_artist_and_title_and_reindexes_new_pages() {
        let mut results = Results::default();
        let songs = [song("a"), song("b")];
        results.update(" BJÖRK ", &[], &[], Some(&songs[..1]));
        assert!(matches!(results.rows.as_slice(), [Item::Song(0)]));
        results.invalidate();
        results.update(" BJÖRK ", &[], &[], Some(&songs));
        assert_eq!(results.rows.len(), 2);
        results.update("win", &[], &[], Some(&songs));
        assert_eq!(results.rows.len(), 2);
        results.update("absent", &[], &[], Some(&songs));
        assert!(results.rows.is_empty());
    }

    #[test]
    fn a_saved_playlist_has_one_row_and_keeps_its_pin() {
        let mut results = Results::default();
        let playlist = |n| Playlist {
            id: format!("{n:022}"),
            name: format!("List {n}"),
        };
        results.update("", &[playlist(2)], &[playlist(1), playlist(2)], None);
        assert!(matches!(
            results.rows.as_slice(),
            [Item::Pin(0), Item::Playlist(0)]
        ));
    }

    #[test]
    fn only_authorised_songs_are_actions_and_playlist_clicks_drill_in() {
        let mut v = View::new(400., 280., (0., 0.), false);
        let area = Rect::new(0., 0., 380., 250.);
        v.layer("player", area);
        v.collect_access = true;
        let row = area.at(0., 0., 360., 46.);
        song_row(&mut v, row, &song("a"), false);
        assert!(!v.hits.iter().any(|hit| hit.action == "music:song:a"));
        song_row(&mut v, row, &song("a"), true);
        assert!(v.hits.iter().any(|hit| hit.action == "music:song:a"));
        assert_eq!(v.labels["music:song:a"], "Play Winter · Björk");
        let playlist = Playlist {
            id: "123".into(),
            name: "Test".into(),
        };
        playlist_row(&mut v, row, &playlist, false, true, true);
        assert!(v.hits.iter().any(|hit| hit.action == "music:open:123"));
        assert!(!v.hits.iter().any(|hit| hit.action == "music:external:123"));
    }

    #[test]
    fn long_lists_clip_hits_and_keep_search_fixed_while_scrolling() {
        let mut p = Player::default();
        p.enter(true);
        for n in 0..12 {
            p.pin(&format!("{n:022}"), "Test").unwrap();
        }
        let mut v = View::new(400., 500., (0., 0.), false);
        let area = Rect::new(8., 8., 380., p.list_height());
        v.layer("player", area);
        let limit = p.draw_library(&mut v, area, "", 0.);
        assert_eq!(limit, 6. * PLAYLIST_ROW);
        let query = v.hits.iter().find(|h| h.action == "query").unwrap().rect;
        assert!(
            v.hits
                .iter()
                .any(|h| h.action == format!("music:external:{:022}", 0))
        );
        v.reset(400., 500., (0., 0.), false);
        v.layer("player", area);
        p.draw_library(&mut v, area, "", limit);
        assert_eq!(
            v.hits.iter().find(|h| h.action == "query").unwrap().rect,
            query
        );
        assert!(
            !v.hits
                .iter()
                .any(|h| h.action == format!("music:external:{:022}", 0))
        );
        assert!(
            v.hits
                .iter()
                .any(|h| h.action == format!("music:external:{:022}", 11))
        );
    }
}
