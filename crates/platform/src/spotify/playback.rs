//! Keep only context identifiers and controls. Never persist device information.
use super::{INVALID, Operation, Outcome, Reply, Spotify, valid_playlist_id};
use crate::service_web::Endpoint;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    Off,
    Context,
    Track,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlaybackChange {
    Shuffle(bool),
    Repeat(Repeat),
}

impl PlaybackChange {
    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Shuffle(true) => "/v1/me/player/shuffle?state=true",
            Self::Shuffle(false) => "/v1/me/player/shuffle?state=false",
            Self::Repeat(Repeat::Context) => "/v1/me/player/repeat?state=context",
            Self::Repeat(Repeat::Track) => "/v1/me/player/repeat?state=track",
            Self::Repeat(Repeat::Off) => "/v1/me/player/repeat?state=off",
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Restrictions {
    toggling_shuffle: bool,
    toggling_repeat_context: bool,
    toggling_repeat_track: bool,
}

#[derive(Default, Deserialize)]
struct Actions {
    #[serde(default)]
    disallows: Restrictions,
}

#[derive(Deserialize)]
struct Device {
    #[serde(default)]
    is_restricted: bool,
    #[serde(default)]
    is_private_session: bool,
}

#[derive(Deserialize)]
struct Entity {
    #[serde(rename = "type")]
    kind: String,
    uri: Option<String>,
}

impl Entity {
    fn id(&self, kind: &str) -> Option<String> {
        let uri = self.uri.as_deref()?.strip_prefix("spotify:")?;
        let (resource, id) = uri.split_once(':')?;
        (resource == kind && self.kind == kind && valid_playlist_id(id)).then(|| id.into())
    }
}

#[derive(Deserialize)]
struct State {
    context: Option<Entity>,
    item: Option<Entity>,
    device: Device,
    repeat_state: Repeat,
    shuffle_state: bool,
    #[serde(default)]
    actions: Actions,
}

pub struct Playback {
    pub playlist: Option<String>,
    pub track: Option<String>,
    pub shuffle: bool,
    pub repeat: Repeat,
    restricted: bool,
    blocked: Restrictions,
}

impl Playback {
    #[cfg(feature = "offscreen-fixtures")]
    pub fn fixture(data: &[u8]) -> Outcome<Self> {
        Self::parse(data)
    }

    fn parse(data: &[u8]) -> Outcome<Self> {
        let state: State = serde_json::from_slice(data).map_err(|_| INVALID)?;
        if state.device.is_private_session {
            return Err("Spotify is in a private session.");
        }
        Ok(Self {
            playlist: state.context.and_then(|item| item.id("playlist")),
            track: state.item.and_then(|item| item.id("track")),
            repeat: state.repeat_state,
            shuffle: state.shuffle_state,
            blocked: state.actions.disallows,
            restricted: state.device.is_restricted,
        })
    }

    pub fn can_shuffle(&self) -> bool {
        !self.restricted && !self.blocked.toggling_shuffle
    }

    pub fn next_repeat(&self) -> Option<Repeat> {
        if self.restricted {
            return None;
        }
        // A device may support repeating the playlist but not a single track.
        let all = !self.blocked.toggling_repeat_context;
        let one = !self.blocked.toggling_repeat_track;
        match self.repeat {
            Repeat::Off if all => Some(Repeat::Context),
            Repeat::Off if one => Some(Repeat::Track),
            Repeat::Context if all && one => Some(Repeat::Track),
            Repeat::Context if all => Some(Repeat::Off),
            Repeat::Track if one => Some(Repeat::Off),
            _ => None,
        }
    }

    pub(super) fn apply(&mut self, change: PlaybackChange) {
        match change {
            PlaybackChange::Repeat(mode) => self.repeat = mode,
            PlaybackChange::Shuffle(enabled) => self.shuffle = enabled,
        }
    }
}

impl Spotify {
    pub fn changing_mode(&self) -> bool {
        self.job
            .as_ref()
            .is_some_and(|job| job.operation == Operation::Control)
    }

    pub fn can_read_playback(&self) -> bool {
        self.connected() && self.session.as_ref().is_some_and(|session| session.state)
    }

    pub fn playback(&self) -> Option<Outcome<&Playback>> {
        if !self.can_read_playback() {
            return None;
        }
        self.playback
            .as_ref()
            .map(|result| result.as_ref().map_err(|error| *error))
    }

    pub fn clear_playback(&mut self) {
        if self
            .job
            .as_ref()
            .is_some_and(|job| job.operation == Operation::State)
        {
            self.cancel_loading();
        }
        self.playback = None;
    }

    pub fn read_playback(&mut self) -> Outcome<()> {
        let session = self.active_session()?;
        if !session.state {
            return Err("Allow Spotify playback status first.");
        }
        self.playback = None;
        self.start_job(Operation::State, move |cancel| {
            let data = Endpoint::SpotifyState(&session.token).send(session.deadline(), cancel)?;
            Playback::parse(&data).map(Reply::State)
        })
        .inspect_err(|&error| self.playback = Some(Err(error)))
    }

    pub fn toggle_shuffle(&mut self) -> Outcome<()> {
        self.control(|state| {
            state
                .can_shuffle()
                .then_some(PlaybackChange::Shuffle(!state.shuffle))
        })
    }

    pub fn cycle_repeat(&mut self) -> Outcome<()> {
        self.control(|state| state.next_repeat().map(PlaybackChange::Repeat))
    }

    fn control(&mut self, next: impl FnOnce(&Playback) -> Option<PlaybackChange>) -> Outcome<()> {
        if !self.can_play() {
            return Err("Enable Spotify playback control first.");
        }
        let state = self.playback().ok_or("Refresh playback status first.")??;
        let change = next(state).ok_or("This Spotify device restricts that control.")?;
        self.cancel_loading();
        let session = self.active_session()?;
        self.start_job(Operation::Control, move |cancel| {
            Endpoint::SpotifyControl {
                token: &session.token,
                change,
            }
            .send(session.deadline(), cancel)?;
            Ok(Reply::Changed(change))
        })?;
        self.message = "Changing playback mode…";
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "0123456789abcdefghijAB";

    fn state() -> serde_json::Value {
        json!({
            "device": {"is_restricted":false},
            "context": {"type":"playlist", "uri":format!("spotify:playlist:{ID}")},
            "item": {"type":"track","uri":format!("spotify:track:{ID}")},
            "repeat_state":"off","shuffle_state":false,
        })
    }

    #[test]
    fn context_rejects_unknown_ids_private_sessions_and_non_playlists() {
        let mut data = state();
        let read = |data: &serde_json::Value| Playback::parse(&serde_json::to_vec(data).unwrap());
        let current = read(&data).unwrap();
        assert_eq!(current.playlist.as_deref(), Some(ID));
        assert_eq!(current.track.as_deref(), Some(ID));
        for context in [
            serde_json::Value::Null,
            json!({"type":"album","uri":format!("spotify:playlist:{ID}")}),
            json!({"type":"playlist","uri":format!("spotify:playlist:{ID}?bad")}),
            json!({"type":"playlist","uri":"https://invalid.example"}),
        ] {
            data["context"] = context;
            assert!(read(&data).unwrap().playlist.is_none());
        }
        data["device"]["is_private_session"] = true.into();
        assert!(read(&data).is_err());
        assert!(Playback::parse(b"{}").is_err());
    }

    #[test]
    fn device_restrictions_and_mode_cycle_are_obeyed() {
        let mut current = Playback::parse(&serde_json::to_vec(&state()).unwrap()).unwrap();
        for expected in [Repeat::Context, Repeat::Track, Repeat::Off] {
            assert_eq!(current.next_repeat(), Some(expected));
            current.apply(PlaybackChange::Repeat(expected));
        }
        current.blocked.toggling_repeat_track = true;
        current.repeat = Repeat::Context;
        assert_eq!(current.next_repeat(), Some(Repeat::Off));
        current.restricted = true;
        assert_eq!(current.next_repeat(), None);
        assert!(!current.can_shuffle());
    }

    #[test]
    fn controls_are_fixed_routes_and_the_ui_only_commits_acknowledged_changes() {
        assert_eq!(
            PlaybackChange::Shuffle(true).path(),
            "/v1/me/player/shuffle?state=true"
        );
        assert_eq!(
            PlaybackChange::Shuffle(false).path(),
            "/v1/me/player/shuffle?state=false"
        );
        for (mode, query) in [
            (Repeat::Off, "off"),
            (Repeat::Context, "context"),
            (Repeat::Track, "track"),
        ] {
            assert_eq!(
                PlaybackChange::Repeat(mode).path(),
                format!("/v1/me/player/repeat?state={query}")
            );
        }
        let mut spotify = Spotify::default();
        let current = Playback::parse(&serde_json::to_vec(&state()).unwrap()).unwrap();
        spotify.complete(Operation::State, Ok(Reply::State(current)));
        spotify.complete(Operation::Control, Err("Denied"));
        assert!(!spotify.playback.as_ref().unwrap().as_ref().unwrap().shuffle);
        spotify.complete(
            Operation::Control,
            Ok(Reply::Changed(PlaybackChange::Shuffle(true))),
        );
        assert!(spotify.playback.as_ref().unwrap().as_ref().unwrap().shuffle);
        spotify.clear_playback();
        assert!(spotify.playback.is_none());
    }

    #[test]
    fn legacy_control_grant_remains_playable_without_reading_or_guessing_modes() {
        let mut spotify = Spotify::default();
        spotify.session.replace(
            super::super::Session::parse(&json!({
                "token_type":"Bearer", "access_token":"test", "expires_in":3600,
                "scope":"user-modify-playback-state"
            }))
            .unwrap(),
        );
        assert!(spotify.can_play() && !spotify.can_read_playback());
        assert!(spotify.read_playback().is_err() && spotify.toggle_shuffle().is_err());
        assert!(spotify.cycle_repeat().is_err() && !spotify.busy());
    }
}
