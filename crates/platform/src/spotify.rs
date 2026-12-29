//! Read-only, opt-in playlist access. Only validated IDs and display names leave this module.
mod http;
mod oauth;
mod renewal;
mod vault;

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
const MAX_PLAYLISTS: usize = 500;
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

fn valid_refresh_token(token: &str) -> bool {
    (1..=8192).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic())
}

pub fn valid_playlist_id(id: &str) -> bool {
    id.len() == 22 && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

struct Session {
    token: String,
    expires: Instant,
}

impl Session {
    fn parse(json: &Value) -> Outcome<Self> {
        let (token, expires) = crate::service_web::bearer(json, 3600).ok_or(INVALID)?;
        Ok(Self {
            token: token.to_owned(),
            expires,
        })
    }
}

#[derive(Default)]
struct Library {
    playlists: Vec<Playlist>,
    truncated: bool,
}

impl Library {
    fn load(session: &Session, cancel: &AtomicBool) -> Outcome<Self> {
        let deadline = (Instant::now() + Duration::from_secs(40)).min(session.expires);
        let mut library = Self::default();
        let mut seen = HashSet::new();
        let mut offset = 0;
        for _ in 0..MAX_PLAYLISTS / PAGE_SIZE {
            let json = http::playlists(&session.token, offset, deadline, cancel)?;
            let count = library.append(&json, offset, &mut seen)?;
            offset += count;
            if !library.truncated {
                break;
            }
        }
        Ok(library)
    }

    fn append(
        &mut self,
        page: &Value,
        offset: usize,
        seen: &mut HashSet<String>,
    ) -> Outcome<usize> {
        let items = page["items"].as_array().ok_or(INVALID)?;
        let total = page["total"].as_u64().ok_or(INVALID)?;
        // Derive each offset ourselves. Never forward a bearer token to a response URL.
        if page["offset"].as_u64() != Some(offset as u64) || items.len() > PAGE_SIZE {
            return Err(INVALID);
        }
        self.truncated = ((offset + items.len()) as u64) < total;
        if self.truncated && items.is_empty() {
            return Err(INVALID);
        }
        for item in items {
            let Some(id) = item["id"].as_str().filter(|id| valid_playlist_id(id)) else {
                continue;
            };
            let name: String = item["name"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(128)
                .collect();
            if name.is_empty() || !seen.insert(id.to_owned()) {
                continue;
            }
            self.playlists.push(Playlist {
                id: id.to_owned(),
                name,
            });
        }
        Ok(items.len())
    }
}

struct Update {
    session: Session,
    remembered: bool,
    library: Outcome<Option<Library>>,
}

struct Job {
    cancel: Arc<AtomicBool>,
    thread: JoinHandle<Outcome<Update>>,
}

#[derive(Default)]
pub struct Spotify {
    session: Option<Session>,
    library: Library,
    job: Option<Job>,
    message: &'static str,
    client: String,
    remembered: bool,
    retry: Option<Instant>,
}

impl Spotify {
    /// Only an explicit account action can open the browser or loopback listener.
    pub fn connect(&mut self, client_id: &str) -> Outcome<()> {
        self.ensure_idle()?;
        let client_id = client_id.trim();
        let login = oauth::Login::new(client_id)?;
        let url = login.url();
        self.disconnect()?;
        self.client = client_id.into();
        self.start(true, move |client, cancel| {
            renewal::accept(client, &login.authorize(cancel)?, false, cancel)
        })?;
        if let Err(error) = oauth::open(&url) {
            self.cancel();
            return Err(error);
        }
        self.message = "Approve playlist access in your browser.";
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
        self.message = match self.start(load_library, |client, cancel| {
            renewal::accept(client, &renewal::renew(client, cancel)?, true, cancel)
        }) {
            Ok(()) => "Reconnecting to Spotify…",
            Err(reason) => reason,
        };
    }

    pub fn refresh(&mut self) -> Outcome<()> {
        self.ensure_idle()?;
        if !self.connected() && self.remembered {
            self.renew(true);
            return Ok(());
        }
        let session = self.session.take().ok_or("Connect Spotify first.")?;
        let remembered = self.remembered;
        self.start(true, move |_, _| Ok((session, remembered)))?;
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

    fn start(
        &mut self,
        load_library: bool,
        login: impl FnOnce(&str, &AtomicBool) -> Outcome<(Session, bool)> + Send + 'static,
    ) -> Outcome<()> {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let client = self.client.clone();
        let thread = thread::Builder::new()
            .name("spotify".into())
            .spawn(move || {
                let (session, remembered) = login(&client, &flag)?;
                let library = load_library
                    .then(|| Library::load(&session, &flag))
                    .transpose();
                Ok(Update {
                    session,
                    remembered,
                    library,
                })
            })
            .map_err(|_| "Could not start the Spotify worker.")?;
        self.job = Some(Job { cancel, thread });
        Ok(())
    }

    fn cancel(&mut self) {
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Release);
            job.thread.thread().unpark();
        }
        self.session = None;
        self.retry = None;
        self.remembered = false;
        self.library = Library::default();
        self.client.clear();
        self.message = "Disconnected.";
    }

    pub fn disconnect(&mut self) -> Outcome<()> {
        self.cancel();
        renewal::forget().inspect_err(|&reason| self.message = reason)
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
        if self.session.is_some() && !self.connected() {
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
            self.message = match result {
                Ok(update) => self.accept(update),
                Err(error) => self.failed(error),
            };
        }
        true
    }

    fn failed(&mut self, error: &'static str) -> &'static str {
        use crate::service_web::{NETWORK, SPOTIFY_LIMIT, TIMEOUT};
        self.library = Library::default();
        self.session = None;
        if self.remembered && matches!(error, NETWORK | TIMEOUT | SPOTIFY_LIMIT) {
            let delay = if error == SPOTIFY_LIMIT { 300 } else { 60 };
            self.retry = Some(Instant::now() + Duration::from_secs(delay));
        } else {
            self.remembered = false;
            self.retry = None;
        }
        error
    }

    fn accept(&mut self, update: Update) -> &'static str {
        self.remembered = update.remembered;
        self.session = Some(update.session);
        match update.library {
            Err(reason) => return reason,
            Ok(Some(library)) => self.library = library,
            Ok(None) => {}
        }
        if !self.remembered {
            "Connected for this session only."
        } else if self.library.truncated {
            "Showing the first 10 pages of playlists."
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
            }),
            library: Library {
                playlists: vec![Playlist {
                    id: "0123456789abcdefghijAB".into(),
                    name: "A".into(),
                }],
                truncated: false,
            },
            job: None,
            message: "",
            client: String::new(),
            remembered: false,
            retry: None,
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
        client.failed(crate::service_web::NETWORK);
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
    fn access_renewal_preserves_library_and_a_cancelled_worker_cannot_reconnect() {
        let mut spotify = Spotify::default();
        spotify.library.playlists.push(Playlist {
            id: "A".into(),
            name: "Pinned".into(),
        });
        let session = || Session {
            token: "synthetic".into(),
            expires: Instant::now() + Duration::from_secs(60),
        };
        spotify.accept(Update {
            session: session(),
            remembered: true,
            library: Ok(None),
        });
        assert_eq!(spotify.playlists().len(), 1);
        spotify
            .start(false, move |_, _| Ok((session(), true)))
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
        assert!(library.truncated);
        assert!(library.append(&page, 3, &mut seen).is_err());
    }
}
