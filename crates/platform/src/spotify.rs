//! Browser-approved playlist access with a separate optional playback grant.
mod http;
mod oauth;
mod playback;
mod renewal;
mod tracks;

pub(crate) use playback::PlaybackChange;
pub use playback::{Playback, Repeat};
pub use tracks::Song;

use serde_json::Value;
use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub const REDIRECT_URI: &str = "http://127.0.0.1:43817/callback";
const PAGE_SIZE: usize = 50;
const LIBRARY_PAGES: usize = 10;
const PLAYBACK_SCOPE: &str = "user-modify-playback-state";
const STATE_SCOPE: &str = "user-read-playback-state";
const EXPIRED: &str = "Spotify session expired. Connect again.";
const INVALID: &str = "Unexpected Spotify response.";
type Outcome<T> = Result<T, &'static str>;

pub struct Playlist {
    pub id: String,
    pub name: String,
}

pub fn valid_client_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn valid_playlist_id(id: &str) -> bool {
    id.len() == 22 && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

#[derive(Clone)]
struct Session {
    token: Arc<str>,
    expires: Instant,
    playback: bool,
    state: bool,
}

impl Session {
    fn parse(json: &Value) -> Outcome<Self> {
        let (token, expires) = crate::service_web::bearer(json, 3600).ok_or(INVALID)?;
        Ok(Self {
            token: token.into(),
            expires,
            playback: has_scope(json, PLAYBACK_SCOPE),
            state: has_scope(json, STATE_SCOPE),
        })
    }

    fn deadline(&self) -> Instant {
        (Instant::now() + Duration::from_secs(15)).min(self.expires)
    }
}

fn has_scope(json: &Value, scope: &str) -> bool {
    json["scope"]
        .as_str()
        .is_some_and(|s| s.split_ascii_whitespace().any(|value| value == scope))
}

fn display_name(item: &Value) -> Option<String> {
    let name: String = item["name"]
        .as_str()?
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect();
    (!name.is_empty()).then_some(name)
}

// Only follow a numeric offset we computed ourselves, never a returned URL.
fn page(data: &Value, offset: usize, limit: usize) -> Outcome<(&[Value], Option<usize>)> {
    let items = data["items"].as_array().ok_or(INVALID)?;
    let total = data["total"].as_u64().ok_or(INVALID)?;
    let end = offset.checked_add(items.len()).ok_or(INVALID)?;
    let more = (end as u64) < total;
    if data["offset"].as_u64() != Some(offset as u64)
        || items.len() > limit
        || (more && items.is_empty())
    {
        return Err(INVALID);
    }
    Ok((items, more.then_some(end)))
}

#[derive(Default)]
struct Library {
    playlists: Vec<Playlist>,
    next: Option<usize>,
    error: Option<&'static str>,
}

impl Library {
    fn load(session: &Session, mut offset: usize, cancel: &AtomicBool) -> Outcome<Self> {
        let deadline = (Instant::now() + Duration::from_secs(40)).min(session.expires);
        let mut library = Self::default();
        let mut seen = HashSet::new();
        for _ in 0..LIBRARY_PAGES {
            let data = http::playlists(&session.token, offset, deadline, cancel)?;
            library.append(&data, offset, &mut seen)?;
            let Some(next) = library.next else { break };
            offset = next;
        }
        Ok(library)
    }

    fn append(
        &mut self,
        data: &Value,
        offset: usize,
        seen: &mut HashSet<String>,
    ) -> Outcome<usize> {
        let (items, next) = page(data, offset, PAGE_SIZE)?;
        self.next = next;
        for item in items {
            let Some(id) = item["id"].as_str().filter(|id| valid_playlist_id(id)) else {
                continue;
            };
            if let Some(name) = display_name(item)
                && seen.insert(id.to_owned())
            {
                self.playlists.push(Playlist {
                    id: id.to_owned(),
                    name,
                });
            }
        }
        Ok(items.len())
    }

    fn extend(&mut self, mut page: Self) {
        let seen: HashSet<_> = self.playlists.iter().map(|p| p.id.as_str()).collect();
        page.playlists.retain(|p| !seen.contains(p.id.as_str()));
        self.playlists.extend(page.playlists);
        self.next = page.next;
        self.error = None;
    }
}

struct Update {
    session: Session,
    remembered: bool,
    library: Outcome<Option<Library>>,
}

#[derive(PartialEq, Eq)]
enum Operation {
    Consent,
    Session,
    MorePlaylists,
    Songs,
    Play,
    State,
    Control,
}

enum Reply {
    Account(Update),
    MorePlaylists(Library),
    Songs(tracks::Page),
    Played,
    State(Playback),
    Changed(PlaybackChange),
}

struct Job {
    operation: Operation,
    cancel: Arc<AtomicBool>,
    thread: JoinHandle<Outcome<Reply>>,
}

impl Job {
    fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        self.thread.thread().unpark();
    }
}

#[derive(Default)]
pub struct Spotify {
    session: Option<Session>,
    library: Library,
    selection: tracks::Selection,
    playback: Option<Outcome<Playback>>,
    job: Option<Job>,
    message: &'static str,
    client: String,
    remembered: bool,
    retry: Option<Instant>,
    reconnect_delay: Duration,
}

impl Spotify {
    /// Only an explicit account action can open the browser or loopback listener.
    pub fn connect(&mut self, client_id: &str) -> Outcome<()> {
        self.authorize(client_id, false)
    }

    pub fn connect_playback(&mut self, client_id: &str) -> Outcome<()> {
        self.cancel_loading();
        self.authorize(client_id, true)
    }

    fn authorize(&mut self, client_id: &str, playback: bool) -> Outcome<()> {
        self.ensure_idle()?;
        let client_id = client_id.trim();
        if playback && !self.client.is_empty() && client_id != self.client {
            return Err("Use your connected Spotify client ID.");
        }
        let login = oauth::Login::new(client_id)?;
        let url = login.url(playback);
        // A declined permission upgrade must leave the existing read grant usable.
        if !playback {
            self.disconnect()?;
        }
        self.client = client_id.into();
        self.account(Operation::Consent, true, move |client, cancel| {
            let data = login.authorize(cancel)?;
            if playback
                && ![
                    PLAYBACK_SCOPE,
                    STATE_SCOPE,
                    "playlist-read-private",
                    "playlist-read-collaborative",
                ]
                .iter()
                .all(|scope| has_scope(&data, scope))
            {
                return Err("Spotify did not grant playlist and playback access.");
            }
            renewal::accept(client, &data, false, cancel)
        })?;
        if let Err(error) = oauth::open(&url) {
            if let Some(job) = &self.job {
                job.cancel();
            }
            return Err(error);
        }
        self.message = if playback {
            "Approve playback status and controls in your browser."
        } else {
            "Approve playlist access in your browser."
        };
        Ok(())
    }

    pub fn resume(&mut self, client: &str) {
        if !valid_client_id(client) || self.busy() || self.connected() {
            return;
        }
        self.client = client.into();
        self.remembered = true;
        self.renew(true);
    }

    fn renew(&mut self, load_library: bool) {
        self.retry = None;
        self.session = None;
        self.message = match self.account(Operation::Session, load_library, |client, cancel| {
            renewal::accept(client, &renewal::renew(client, cancel)?, true, cancel)
        }) {
            Ok(()) => "Reconnecting to Spotify…",
            Err(reason) => reason,
        };
    }

    pub fn refresh(&mut self) -> Outcome<()> {
        self.cancel_loading();
        self.ensure_idle()?;
        if !self.connected() && self.remembered {
            self.renew(true);
            return Ok(());
        }
        let session = self.active_session()?;
        let remembered = self.remembered;
        self.account(Operation::Session, true, move |_, _| {
            Ok((session, remembered))
        })?;
        self.message = "Loading playlists…";
        Ok(())
    }

    fn ensure_idle(&self) -> Outcome<()> {
        if self.busy() {
            Err("A Spotify request is still finishing.")
        } else {
            Ok(())
        }
    }

    pub fn busy_loading(&self) -> bool {
        self.job.as_ref().is_some_and(|job| {
            matches!(
                job.operation,
                Operation::MorePlaylists | Operation::Songs | Operation::State
            )
        })
    }

    // A user click takes priority over speculative pagination. Only read-only
    // workers may be detached. They cannot commit to the vault or alter playback.
    fn cancel_loading(&mut self) {
        if self.busy_loading()
            && let Some(job) = self.job.take()
        {
            job.cancel();
            self.message = self.status();
        }
    }

    fn active_session(&self) -> Outcome<Session> {
        self.ensure_idle()?;
        self.session
            .as_ref()
            .filter(|s| s.expires > Instant::now())
            .cloned()
            .ok_or("Connect Spotify first.")
    }

    pub fn playlist_error(&self) -> Option<&'static str> {
        self.library.error
    }

    pub fn has_more_playlists(&self) -> bool {
        self.connected() && self.library.next.is_some() && self.library.error.is_none()
    }

    pub fn load_more_playlists(&mut self) -> Outcome<()> {
        if self.library.next.is_none() && self.library.error.is_some() {
            return self.refresh();
        }
        let session = self.active_session()?;
        let offset = self.library.next.ok_or("All playlists loaded.")?;
        self.start_job(Operation::MorePlaylists, move |cancel| {
            Library::load(&session, offset, cancel).map(Reply::MorePlaylists)
        })
        .inspect_err(|&error| self.library.error = Some(error))?;
        self.library.error = None;
        self.message = "Loading playlists…";
        Ok(())
    }

    fn account(
        &mut self,
        operation: Operation,
        load_library: bool,
        login: impl FnOnce(&str, &AtomicBool) -> Outcome<(Session, bool)> + Send + 'static,
    ) -> Outcome<()> {
        let client = self.client.clone();
        self.start_job(operation, move |cancel| {
            let (session, remembered) = login(&client, cancel)?;
            let library = load_library
                .then(|| Library::load(&session, 0, cancel))
                .transpose();
            Ok(Reply::Account(Update {
                session,
                remembered,
                library,
            }))
        })
    }

    fn start_job(
        &mut self,
        operation: Operation,
        work: impl FnOnce(&AtomicBool) -> Outcome<Reply> + Send + 'static,
    ) -> Outcome<()> {
        self.ensure_idle()?;
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let thread = thread::Builder::new()
            .name("spotify".into())
            .spawn(move || work(&flag))
            .map_err(|_| "Could not start the Spotify worker.")?;
        self.job = Some(Job {
            operation,
            cancel,
            thread,
        });
        Ok(())
    }

    fn cancel(&mut self) {
        if let Some(job) = &self.job {
            job.cancel();
        }
        self.session = None;
        self.retry = None;
        self.remembered = false;
        self.reconnect_delay = Duration::ZERO;
        self.library = Library::default();
        self.selection = tracks::Selection::default();
        self.client.clear();
        self.playback = None;
        self.message = "Disconnected.";
    }

    pub fn disconnect(&mut self) -> Outcome<()> {
        self.cancel();
        renewal::forget().inspect_err(|&reason| self.message = reason)
    }

    pub fn authorizing(&self) -> bool {
        self.job
            .as_ref()
            .is_some_and(|job| job.operation == Operation::Consent)
    }

    /// A pending renewal or playback upgrade still belongs to the previous sign-in.
    pub fn cancel_sign_in(&mut self) -> Outcome<()> {
        let Some(job) = &self.job else {
            return Ok(());
        };
        match job.operation {
            Operation::Consent if self.session.is_none() && !self.remembered => {
                // A first consent can finish saving while its playlist request is pending.
                self.disconnect()?;
                self.message = "Sign-in cancelled.";
            }
            Operation::Consent | Operation::Session => {
                job.cancel();
                self.retry = None;
                self.message = if self.connected() {
                    "Request cancelled. Spotify is still connected."
                } else {
                    "Reconnection cancelled. Retry when ready."
                };
            }
            _ => {}
        }
        Ok(())
    }

    pub fn remembered(&self) -> bool {
        self.remembered
    }

    /// Release inactive media data without forgetting an approved sign-in.
    pub fn pause(&mut self) {
        if self.remembered && !self.busy() {
            self.cancel();
        }
    }

    pub fn poll(&mut self) -> bool {
        if self.retry.is_some_and(|until| Instant::now() >= until) && !self.busy() {
            self.renew(true);
            return true;
        }
        if !self.busy() && self.session.is_some() && !self.connected() {
            if self.remembered {
                // A token renewal alone doesn't need another download of up to 500 playlists.
                self.renew(false);
            } else {
                self.cancel();
                self.message = EXPIRED;
            }
            return true;
        }
        let Some(job) = self.job.take_if(|job| job.thread.is_finished()) else {
            return false;
        };
        let result = job.thread.join().unwrap_or(Err("Spotify worker stopped."));
        if !job.cancel.load(Ordering::Acquire) {
            self.message = self.complete(job.operation, result);
        }
        true
    }

    fn complete(&mut self, operation: Operation, result: Outcome<Reply>) -> &'static str {
        match result {
            Ok(Reply::Account(update)) => {
                if operation != Operation::Consent {
                    return self.accept(update);
                }
                // Browser consent may select a different account. Never reuse private rows.
                let requested = self.selection.playlist.take();
                self.playback = None;
                self.selection = tracks::Selection::default();
                self.library = Library::default();
                self.retry = None;
                let status = self.accept(update);
                if let Some(id) = requested
                    && self.connected()
                {
                    return match self.load_tracks(&id) {
                        Ok(()) => self.message,
                        Err(message) => message,
                    };
                }
                status
            }
            Ok(Reply::Songs(page)) => self.selection.accept(page),
            Ok(Reply::MorePlaylists(batch)) => {
                self.library.extend(batch);
                self.status()
            }
            Ok(Reply::Played) => {
                self.playback = None;
                "Playback requested on your active Spotify device."
            }
            Ok(Reply::State(state)) => {
                self.playback = Some(Ok(state));
                self.message
            }
            Ok(Reply::Changed(change)) => {
                if let Some(Ok(state)) = &mut self.playback {
                    state.apply(change);
                }
                "Playback mode updated."
            }
            Err(error) => {
                match operation {
                    Operation::Session => return self.failed(error),
                    Operation::Songs => self.selection.error = Some(error),
                    Operation::MorePlaylists => self.library.error = Some(error),
                    Operation::State => {
                        self.playback = Some(Err(error));
                        if error != crate::service_web::SPOTIFY_SIGN_IN {
                            return self.message;
                        }
                    }
                    Operation::Play | Operation::Control | Operation::Consent => {}
                }
                if error == crate::service_web::SPOTIFY_SIGN_IN && operation != Operation::Consent {
                    return self.failed(error);
                }
                error
            }
        }
    }

    fn failed(&mut self, error: &'static str) -> &'static str {
        use crate::service_web::{NETWORK, SPOTIFY_LIMIT, TIMEOUT};
        self.library = Library::default();
        self.selection = tracks::Selection::default();
        self.session = None;
        self.playback = None;
        if self.remembered
            && matches!(
                error,
                NETWORK | TIMEOUT | SPOTIFY_LIMIT | crate::service_web::vault::UNAVAILABLE
            )
        {
            self.reconnect_delay = if error == SPOTIFY_LIMIT {
                Duration::from_secs(300)
            } else {
                (self.reconnect_delay * 2).clamp(Duration::from_secs(2), Duration::from_secs(60))
            };
            self.retry = Some(Instant::now() + self.reconnect_delay);
            return if error == SPOTIFY_LIMIT {
                error
            } else {
                "Reconnecting to Spotify automatically…"
            };
        }
        self.remembered = false;
        self.retry = None;
        self.reconnect_delay = Duration::ZERO;
        error
    }

    fn accept(&mut self, update: Update) -> &'static str {
        self.reconnect_delay = Duration::ZERO;
        self.remembered = update.remembered;
        self.session = Some(update.session);
        match update.library {
            Err(reason) => {
                if reason == crate::service_web::SPOTIFY_SIGN_IN {
                    return self.failed(reason);
                }
                // A failed refresh must retry the first page, even when older
                // visible rows came with a continuation offset.
                self.library.next = None;
                self.library.error = Some(reason);
                return reason;
            }
            Ok(Some(library)) => self.library = library,
            Ok(None) => {}
        }
        self.status()
    }

    fn status(&self) -> &'static str {
        if !self.remembered {
            "Connected for this session only."
        } else if self.library.playlists.is_empty() {
            "No available playlists."
        } else {
            "Connected to Spotify."
        }
    }

    pub fn connected(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.expires > Instant::now())
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn playlists(&self) -> &[Playlist] {
        if self.connected() {
            &self.library.playlists
        } else {
            &[]
        }
    }

    pub fn message(&self) -> &'static str {
        self.message
    }
}

impl Drop for Spotify {
    fn drop(&mut self) {
        // Exiting Glass stops in-flight work. Only Disconnect erases the grant.
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn client() -> Spotify {
        let mut client = Spotify::default();
        client.accept(Update {
            session: Session::parse(&json!({
                "token_type":"Bearer", "access_token":"synthetic",
                "expires_in":3600, "scope":"playlist-read-private playlist-read-collaborative"
            }))
            .unwrap(),
            remembered: true,
            library: Ok(None),
        });
        client.selection.playlist = Some("0123456789abcdefghijAB".into());
        client.selection.next = Some(100);
        client
    }

    #[test]
    fn consent_rejection_keeps_library_and_missing_grants_never_send_commands() {
        let mut client = client();
        assert!(!client.can_play());
        assert!(client.play("0123456789abcdefghijAB", None).is_err());
        assert!(!client.busy());
        assert_eq!(
            client.complete(Operation::Consent, Err("Declined")),
            "Declined"
        );
        assert!(client.remembered() && client.connected() && client.has_more());
        assert_eq!(client.track_playlist(), Some("0123456789abcdefghijAB"));
        let data = json!({"scope": "user-modify-playback-state-other"});
        assert!(!has_scope(&data, PLAYBACK_SCOPE));
        let grant = json!({"token_type":"Bearer","access_token":"synthetic","expires_in":3600,
            "scope":"playlist-read-private user-modify-playback-state playlist-read-collaborative"});
        client.session = Some(Session::parse(&grant).unwrap());
        assert!(client.can_play());
        assert!(client.play("invalid", None).is_err());
        assert!(
            client
                .play("0123456789abcdefghijAB", Some("wrong"))
                .is_err()
        );
        assert!(!client.busy());
    }

    #[test]
    fn pagination_errors_pause_search_without_forgetting_the_next_offset() {
        let mut client = client();
        client.library.next = Some(500);
        assert!(client.has_more() && client.has_more_playlists());
        client.complete(Operation::Songs, Err("Offline"));
        client.complete(Operation::MorePlaylists, Err("Busy"));
        assert!(!client.has_more() && !client.has_more_playlists());
        assert_eq!(client.track_error(), Some("Offline"));
        assert_eq!(client.playlist_error(), Some("Busy"));
        assert_eq!(client.selection.next, Some(100));
        assert_eq!(client.library.next, Some(500));
        assert!(client.remembered() && client.connected());
        client.accept(Update {
            session: client.active_session().unwrap(),
            remembered: true,
            library: Err("Reload failed"),
        });
        assert_eq!(client.library.next, None);
        assert_eq!(client.playlist_error(), Some("Reload failed"));
        client.clear_tracks();
        assert_eq!(client.track_playlist(), None);
        assert!(client.track_error().is_none());
        client.complete(Operation::Play, Err(crate::service_web::SPOTIFY_SIGN_IN));
        assert!(!client.remembered() && !client.connected());
    }

    #[test]
    fn cancelled_pages_cannot_repopulate_a_closed_or_replaced_selection() {
        let mut client = client();
        client
            .start_job(Operation::Songs, |_| {
                Ok(Reply::Songs(tracks::Page {
                    songs: Vec::new(),
                    next: Some(200),
                }))
            })
            .unwrap();
        assert!(client.busy_loading());
        client.clear_tracks();
        assert!(!client.busy() && !client.poll());
        assert!(client.track_playlist().is_none() && !client.has_more());
        client
            .start_job(Operation::Play, |_| Ok(Reply::Played))
            .unwrap();
        client.cancel_loading();
        assert!(client.busy() && !client.busy_loading());
        client.cancel();
    }

    #[test]
    fn additional_library_pages_deduplicate_without_rewinding_the_offset() {
        let mut library = Library::default();
        let mut next = Library::default();
        let id = "0123456789abcdefghijAB";
        let row = json!({"id":id,"name":"First"});
        library
            .append(
                &json!({"items":[row],"offset":0,"total":4}),
                0,
                &mut HashSet::new(),
            )
            .unwrap();
        next.append(&json!({"items":[row,{"id":"ABCDEFGHIJ9876543210ab","name":"Next"}],"offset":1,"total":4}),1,&mut HashSet::new()).unwrap();
        library.extend(next);
        assert_eq!(library.next, Some(3));
        assert_eq!(library.playlists.len(), 2);
        assert_eq!(library.playlists[1].name, "Next");
    }

    #[test]
    fn invalid_tokens_and_expiry_never_reach_headers() {
        let mut body = json!({"token_type":"Bearer","expires_in":3600,"access_token":"abc-123"});
        assert!(Session::parse(&body).is_ok());
        body["expires_in"] = json!(0);
        assert!(Session::parse(&body).is_err());
        body["expires_in"] = json!(60);
        body["access_token"] = json!("token\r\nHost: other");
        assert!(Session::parse(&body).is_err());
    }

    #[test]
    fn expiry_hides_playlists_before_the_next_poll_and_releases_the_session() {
        let mut spotify = Spotify {
            session: Some(Session {
                token: "expired".into(),
                expires: Instant::now(),
                playback: false,
                state: false,
            }),
            library: Library {
                playlists: vec![Playlist {
                    id: "0123456789abcdefghijAB".into(),
                    name: "A".into(),
                }],
                ..Library::default()
            },
            selection: tracks::Selection::default(),
            playback: None,
            job: None,
            message: "",
            client: String::new(),
            remembered: false,
            retry: None,
            reconnect_delay: Duration::ZERO,
        };
        assert!(spotify.playlists().is_empty());
        assert!(spotify.poll());
        assert!(spotify.session.is_none() && spotify.library.playlists.is_empty());
        assert_eq!(spotify.message(), EXPIRED);
        assert!(!spotify.poll());
    }

    #[test]
    fn resume_retries_outages_without_retrying_revocation_or_explicit_disconnect() {
        let mut client = Spotify::default();
        client.resume("");
        assert!(!client.busy());
        client.remembered = true;
        client.failed(crate::service_web::vault::UNAVAILABLE);
        assert!(client.remembered && client.retry.is_some());
        assert_eq!(client.reconnect_delay, Duration::from_secs(2));
        for seconds in [4, 8, 16, 32, 60, 60] {
            client.failed(crate::service_web::NETWORK);
            assert_eq!(client.reconnect_delay, Duration::from_secs(seconds));
        }
        assert!(client.remembered && client.retry.is_some());
        client.failed(crate::service_web::SPOTIFY_REVOKED);
        assert!(!client.remembered && client.retry.is_none());
        client.remembered = true;
        client.failed(crate::service_web::SPOTIFY_LIMIT);
        assert!(client.retry.is_some());
        client.cancel();
        assert!(!client.remembered && client.retry.is_none());
    }

    #[test]
    fn cancelling_an_upgrade_or_renewal_keeps_the_previous_grant_and_ignores_late_results() {
        for operation in [Operation::Consent, Operation::Session] {
            let mut spotify = client();
            let upgrade = operation == Operation::Consent;
            let mut replacement = spotify.active_session().unwrap();
            replacement.playback = true;
            if !upgrade {
                spotify.session = None;
            }
            spotify
                .account(operation, false, move |_, _| Ok((replacement, true)))
                .unwrap();
            assert_eq!(spotify.authorizing(), upgrade);
            spotify.cancel_sign_in().unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !spotify.poll() {
                assert!(Instant::now() < deadline);
                thread::yield_now();
            }
            assert!(spotify.remembered() && !spotify.can_play());
            assert_eq!(spotify.connected(), upgrade);
            assert_eq!(spotify.track_playlist(), Some("0123456789abcdefghijAB"));
            assert!(spotify.retry.is_none() && !spotify.busy());
            assert!(!spotify.poll());
            spotify.cancel_sign_in().unwrap();
            assert!(spotify.remembered());
        }
    }

    #[test]
    fn access_renewal_preserves_library_and_a_cancelled_worker_cannot_reconnect() {
        let mut spotify = Spotify::default();
        spotify.library.playlists.push(Playlist {
            id: "A".into(),
            name: "Pinned".into(),
        });
        let session = || Session {
            token: "synthetic".into(),
            expires: Instant::now() + Duration::from_secs(60),
            playback: false,
            state: false,
        };
        spotify.accept(Update {
            session: session(),
            remembered: true,
            library: Ok(None),
        });
        assert_eq!(spotify.playlists().len(), 1);
        spotify
            .account(Operation::Session, false, move |_, _| Ok((session(), true)))
            .unwrap();
        spotify.cancel();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !spotify.poll() {
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
        assert!(!spotify.remembered && !spotify.connected() && spotify.playlists().is_empty());
    }

    #[test]
    fn page_offsets_ignore_links_duplicates_and_unsafe_ids() {
        let id = "0123456789abcdefghijAB";
        assert!(valid_playlist_id(id));
        assert!(!valid_playlist_id("0123456789abcdefghij:A"));
        assert!(!valid_playlist_id("short"));
        let item = json!({"id":id,"name":"  Test\nname  "});
        let page = json!({"offset":0,"total":4,"items":[item,item,{"id":"other","name":"X"}],"next":"https://invalid.example/"});
        let mut library = Library::default();
        let mut seen = HashSet::new();
        assert_eq!(library.append(&page, 0, &mut seen), Ok(3));
        assert_eq!(library.playlists.len(), 1);
        assert_eq!(library.playlists[0].name, "Testname");
        assert_eq!(library.next, Some(3));
        assert!(library.append(&page, 3, &mut seen).is_err());
    }
}
