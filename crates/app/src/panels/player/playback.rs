//! Spotify Connect is queried only while the player is visible. The Windows media
//! session still drives the transport, artwork, timeline and app volume.
use super::{Desktop, Page, Player, Rect, View, is_spotify, library};
use glass_platform::{
    catalog,
    spotify::{Playback, Repeat},
};

pub(super) const HEIGHT: f32 = 42.;

pub(super) fn visible(d: &Desktop) -> bool {
    d.cfg.enabled(crate::plugins::SPOTIFY.key)
        && !d.local.active()
        && match d.player.page {
            Page::Auto => d.track.as_ref().is_some_and(|t| is_spotify(&t.source)),
            Page::Library | Page::Songs { .. } => true,
            Page::Setup => false,
        }
}

pub(super) fn open_app(d: &mut Desktop) -> Result<(), &'static str> {
    let index = d
        .apps
        .position("Spotify")
        .or_else(|| d.apps.position("Spotify Music"))
        .ok_or("Spotify was not found in your Windows apps.")?;
    if !catalog::launch(index, catalog::Launch::Default) {
        return Err("Windows could not open Spotify.");
    }
    d.open("");
    Ok(())
}

impl Desktop {
    pub(super) fn sync_playback(&mut self, changed: bool) -> bool {
        if cfg!(test) || !self.writable || self.panel != "player" {
            return false;
        }
        if !visible(self) {
            self.player.forget_playback();
            return false;
        }
        let player = &mut self.player;
        // Wait for a newly completed page to be laid out before testing the end
        // again. A single wheel gesture should never fetch the entire playlist.
        if !changed
            && !player.spotify.busy()
            && player.browsing_tracks()
            && player.spotify.has_more()
            && self.query.trim().is_empty()
            && self.scroll > 0.
            && self.max_scroll > 0.
            && self.max_scroll - self.scroll <= 1.
        {
            if let Err(reason) = player.spotify.load_more() {
                self.banner(reason);
            }
            return true;
        }
        if !player.spotify.can_read_playback() {
            player.forget_playback();
            return false;
        }
        // Compare just the desktop metadata. Position ticks and play/pause do not
        // cause requests. Keep errors until an explicit retry or the next track.
        let track = self
            .track
            .as_ref()
            .filter(|t| is_spotify(&t.source))
            .map(|t| (t.title.as_str(), t.artist.as_str()));
        if player
            .playback_track
            .as_ref()
            .map(|(t, a)| (t.as_str(), a.as_str()))
            != track
        {
            player.playback_track = track.map(|(t, a)| (t.to_owned(), a.to_owned()));
            player.spotify.clear_playback();
        }
        if player.spotify.busy() {
            return false;
        }
        if player.spotify.playback().is_none() {
            if let Err(reason) = player.spotify.read_playback() {
                self.banner(reason);
            }
            return true;
        }
        false
    }
}

impl Player {
    pub(super) fn forget_playback(&mut self) {
        self.playback_track = None;
        self.spotify.clear_playback();
    }

    pub(super) fn current_playlist(&self) -> Option<&str> {
        self.spotify.playback()?.ok()?.playlist.as_deref()
    }

    pub(super) fn browse_playlist(
        &mut self,
        id: String,
        query: &mut String,
        scroll: f32,
    ) -> Result<(), &'static str> {
        if self.spotify.track_playlist() == Some(&id) && self.browsing_tracks() {
            return Ok(());
        }
        let name = self
            .playlist(&id)
            .map_or("Current playlist", |p| p.name.as_str())
            .to_owned();
        self.spotify.load_tracks(&id)?;
        // Switching between two playlists must preserve the original library search.
        let (filter, scroll) = match std::mem::take(&mut self.page) {
            Page::Songs { filter, scroll, .. } => (filter, scroll),
            Page::Library => (std::mem::take(query), scroll),
            _ => (String::new(), 0.),
        };
        self.page = Page::Songs {
            id,
            name,
            filter,
            scroll,
        };
        Ok(())
    }

    pub(super) fn playback_controls(&self, v: &mut View, area: Rect) {
        let left = area.at(0., 0., area.width - 120., 34.);
        v.button(
            area.at(area.width - 114., 0., 114., 34.),
            "Open Spotify",
            "music:openSpotify",
            false,
        );
        let spotify = &self.spotify;
        if !spotify.connected() {
            if matches!(self.page, Page::Auto) {
                v.button(left, "Spotify playlists", "music:only", false);
            }
        } else if spotify.authorizing() {
            v.button(left, "Cancel sign-in", "music:cancel", false);
        } else if !spotify.can_read_playback() || !spotify.can_play() {
            v.button(
                left,
                "Allow playback status & controls",
                "music:allow",
                true,
            );
        } else {
            let ready = !spotify.busy() || spotify.busy_loading();
            let refresh = left.at(left.width - 34., 0., 34., 34.);
            if !spotify.busy() {
                library::tool(
                    v,
                    refresh,
                    '\u{e72c}',
                    "music:state",
                    "Refresh Spotify playback",
                );
            }
            let body = left.at(0., 0., left.width - 38., 34.);
            match spotify.playback() {
                Some(Ok(state)) => modes(v, body, state, ready),
                Some(Err(error)) => library::message(v, body, error),
                None => library::message(v, body, "Checking Spotify playback…"),
            }
        }
    }
}

fn modes(v: &mut View, area: Rect, state: &Playback, ready: bool) {
    let current = area.at(0., 0., area.width - 76., 34.);
    if ready && state.playlist.is_some() {
        v.button(current, "Current playlist", "music:current", false);
    } else {
        v.center(
            current,
            if state.playlist.is_none() {
                "No active playlist"
            } else {
                "Current playlist"
            },
            13.,
            v.dim,
            false,
        );
    }
    let (repeat, label) = match state.repeat {
        Repeat::Off => ('\u{e8ee}', "Repeat off"),
        Repeat::Context => ('\u{e8ee}', "Repeat all"),
        Repeat::Track => ('\u{e8ed}', "Repeat one"),
    };
    let shuffle = if state.shuffle {
        "Shuffle on"
    } else {
        "Shuffle off"
    };
    for (offset, action, glyph, label, active, enabled) in [
        (
            72.,
            "music:shuffle",
            '\u{e8b1}',
            shuffle,
            state.shuffle,
            state.can_shuffle(),
        ),
        (
            34.,
            "music:repeat",
            repeat,
            label,
            state.repeat != Repeat::Off,
            state.next_repeat().is_some(),
        ),
    ] {
        let rect = area.at(area.width - offset, 0., 34., 34.);
        if !ready || !enabled {
            v.icon(rect, glyph, 15., v.dim);
            continue;
        }
        let face = v.button_face(rect, action, active);
        v.icon(face, glyph, 15., if active { v.accent } else { v.ink });
        if v.collect_access {
            v.labels.insert(action.into(), label.into());
        }
        v.button_hit(rect, action, 10.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disconnected_popout_offers_the_desktop_app_without_starting_authorization() {
        let mut player = Player::default();
        player.enter(true);
        let mut v = View::new(420., 40., (0., 0.), true);
        let area = Rect::new(0., 0., 420., 34.);
        v.layer("player", area);
        v.collect_access = true;
        player.playback_controls(&mut v, area);
        assert_eq!(v.hits.len(), 1);
        assert_eq!(v.hits[0].action, "music:openSpotify");
        assert_eq!(v.labels["music:openSpotify"], "Open Spotify");
        assert!(!player.spotify.busy());
    }

    #[test]
    fn failed_playlist_load_preserves_search_and_does_not_fabricate_a_context() {
        let mut player = Player::default();
        player.enter(true);
        let mut query = String::from("music");
        assert!(
            player
                .browse_playlist("invalid".into(), &mut query, 42.)
                .is_err()
        );
        assert_eq!(query, "music");
        assert!(matches!(player.page, Page::Library));
        assert_eq!(player.current_playlist(), None);
    }

    #[test]
    fn verified_context_enables_only_the_controls_this_device_supports() {
        let area = Rect::new(0., 0., 250., 34.);
        let mut v = View::new(250., 40., (0., 0.), false);
        v.layer("player", area);
        v.collect_access = true;
        let state = Playback::fixture(
            br#"{
            "device":{}, "repeat_state":"track", "shuffle_state":false,
            "context":{"type":"playlist","uri":"spotify:playlist:0123456789abcdefghijkl"},
            "actions":{"disallows":{"toggling_shuffle":true}}
        }"#,
        )
        .unwrap();
        modes(&mut v, area, &state, true);
        assert_eq!(v.labels["music:current"], "Current playlist");
        assert_eq!(v.labels["music:repeat"], "Repeat one");
        assert!(!v.hits.iter().any(|hit| hit.action == "music:shuffle"));
        assert_eq!(v.hits.len(), 2);
        v.reset(250., 40., (0., 0.), false);
        v.layer("player", area);
        modes(&mut v, area, &state, false);
        assert!(v.hits.is_empty());
    }
}
