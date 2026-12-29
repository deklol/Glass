//! Keep only the selected playlist's display rows. Offsets count every API entry,
//! including unavailable, local and non-song items omitted from the UI.
use super::{Operation, Outcome, Reply, Spotify, display_name, http, page, valid_playlist_id};
use serde_json::{Value, json};

pub(super) const SONGS_PER_PAGE: usize = 100;

pub struct Song {
    pub id: String,
    pub name: String,
    pub artist: String,
}

impl Song {
    fn parse(row: &Value) -> Option<Self> {
        let song = row.get("item").unwrap_or(&row["track"]);
        if song["type"] != "track"
            || row["is_local"] == true
            || song["is_local"] == true
            || song["is_playable"] == false
        {
            return None;
        }
        let id = song["id"].as_str().filter(|id| valid_playlist_id(id))?;
        let name = display_name(song)?;
        let artist = song["artists"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(display_name)
            .take(8)
            .collect::<Vec<_>>()
            .join(", ");
        Some(Self {
            id: id.into(),
            name,
            artist,
        })
    }
}

pub(super) struct Page {
    pub songs: Vec<Song>,
    pub next: Option<usize>,
}

impl Page {
    pub fn parse(data: &Value, offset: usize) -> Outcome<Self> {
        let (rows, next) = page(data, offset, SONGS_PER_PAGE)?;
        let songs = rows.iter().filter_map(Song::parse).collect();
        Ok(Self { songs, next })
    }
}

#[derive(Default)]
pub(super) struct Selection {
    pub playlist: Option<String>,
    pub songs: Vec<Song>,
    pub next: Option<usize>,
    pub error: Option<&'static str>,
}

impl Selection {
    pub fn accept(&mut self, page: Page) -> &'static str {
        self.songs.extend(page.songs);
        self.next = page.next;
        self.error = None;
        if self.songs.is_empty() && self.next.is_none() {
            "No available songs."
        } else {
            "Connected to Spotify."
        }
    }

    fn playback(&self, playlist: &str, song: Option<&str>) -> Outcome<String> {
        if !valid_playlist_id(playlist) {
            return Err("Choose a valid Spotify playlist.");
        }
        let mut body = json!({
            "context_uri": format!("spotify:playlist:{playlist}"),
            "position_ms": 0,
        });
        if let Some(id) = song {
            if self.playlist.as_deref() != Some(playlist) || !self.songs.iter().any(|s| s.id == id)
            {
                return Err("Choose a song from this playlist.");
            }
            // A filtered or searched row index is not a Spotify playback position.
            body["offset"] = json!({"uri":format!("spotify:track:{id}")});
        }
        Ok(body.to_string())
    }
}

impl Spotify {
    pub fn track_playlist(&self) -> Option<&str> {
        self.selection.playlist.as_deref()
    }

    pub fn tracks(&self) -> &[Song] {
        if self.connected() {
            &self.selection.songs
        } else {
            &[]
        }
    }

    pub fn has_more(&self) -> bool {
        self.connected() && self.selection.next.is_some() && self.track_error().is_none()
    }

    pub fn track_error(&self) -> Option<&'static str> {
        self.selection.error
    }

    pub fn clear_tracks(&mut self) {
        if self.selection.playlist.take().is_none() {
            return;
        }
        self.selection = Selection::default();
        if self
            .job
            .as_ref()
            .is_some_and(|job| job.operation == Operation::Songs)
        {
            self.cancel_loading();
        } else if self.connected() && !self.busy() {
            self.message = self.status();
        }
    }

    pub fn load_tracks(&mut self, id: &str) -> Outcome<()> {
        if !valid_playlist_id(id) {
            return Err("Choose a valid Spotify playlist.");
        }
        self.cancel_loading();
        self.active_session()?;
        self.selection = Selection {
            playlist: Some(id.into()),
            next: Some(0),
            ..Default::default()
        };
        self.load_more()
    }

    pub fn load_more(&mut self) -> Outcome<()> {
        let session = self.active_session()?;
        let id = self
            .selection
            .playlist
            .clone()
            .ok_or("Choose a playlist first.")?;
        let offset = self.selection.next.ok_or("All songs loaded.")?;
        self.start_job(Operation::Songs, move |cancel| {
            http::songs(&session, &id, offset, cancel).map(Reply::Songs)
        })
        .inspect_err(|&error| self.selection.error = Some(error))?;
        self.selection.error = None;
        self.message = "Loading songs…";
        Ok(())
    }

    /// This reports the token grant. Only Spotify can check Premium and device access.
    pub fn can_play(&self) -> bool {
        self.connected()
            && self
                .session
                .as_ref()
                .is_some_and(|session| session.playback)
    }

    pub fn play(&mut self, playlist_id: &str, song_id: Option<&str>) -> Outcome<()> {
        self.cancel_loading();
        let session = self.active_session()?;
        if !session.playback {
            return Err("Enable Spotify playback control first.");
        }
        let body = self.selection.playback(playlist_id, song_id)?;
        self.start_job(Operation::Play, move |cancel| {
            http::play(&session, &body, cancel)?;
            Ok(Reply::Played)
        })?;
        self.message = "Requesting playback…";
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "0123456789abcdefghijAB";
    const SONG: &str = "ABCDEFGHIJ9876543210ab";

    #[test]
    fn offsets_follow_all_entries_but_only_playable_songs_are_listed() {
        let song = json!({"type":"track", "id":SONG, "name":" Music\n ", "artists":[{"name":"One"},{"name":"Two"}]});
        let data = json!({"offset":0, "total":8, "next":"https://unused.invalid", "items":[
            {"item":null}, {"item":{"type":"episode","id":SONG,"name":"Talk"}},
            {"item":song, "is_local":true},
            {"item":{"type":"track","id":SONG,"name":"Blocked","is_playable":false}},
            {"item":{"type":"track","id":"bad","name":"Malformed"}},
            {"item":song}, {"track":song}
        ]});
        let page = Page::parse(&data, 0).unwrap();
        assert_eq!(page.next, Some(7));
        assert_eq!(page.songs.len(), 2);
        assert_eq!(page.songs[0].name, "Music");
        assert_eq!(page.songs[0].artist, "One, Two");
        assert!(Page::parse(&data, 1).is_err());
        assert!(Page::parse(&json!({"offset":0,"total":1,"items":[]}), 0).is_err());
        let mut selection = Selection {
            playlist: Some(LIST.into()),
            ..Selection::default()
        };
        selection.accept(page);
        selection.accept(
            Page::parse(&json!({"offset":7,"total":8,"items":[{"item":null}]}), 7).unwrap(),
        );
        assert_eq!(selection.next, None);
        assert_eq!(selection.songs.len(), 2);
        let body: Value =
            serde_json::from_str(&selection.playback(LIST, Some(SONG)).unwrap()).unwrap();
        assert_eq!(
            body,
            json!({
                "context_uri":format!("spotify:playlist:{LIST}"),
                "offset":{"uri":format!("spotify:track:{SONG}")},
                "position_ms":0
            })
        );
        assert!(selection.playback(SONG, Some(SONG)).is_err());
        assert!(selection.playback(LIST, Some(LIST)).is_err());
    }

    #[test]
    fn whole_playlist_uses_active_device_and_no_song_offset() {
        let selection = Selection::default();
        let body: Value = serde_json::from_str(&selection.playback(LIST, None).unwrap()).unwrap();
        assert_eq!(
            body,
            json!({"context_uri":format!("spotify:playlist:{LIST}"),"position_ms":0})
        );
        assert!(selection.playback("bad?id=1", None).is_err());
    }
}
