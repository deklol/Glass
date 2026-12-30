//! One bounded worker for profile enrichment, local availability and portraits.
//! No accessibility provider or HTTP request can block the RPC event loop.
use super::{Arc, Duration, Instant, Presence, Profile, Result, Snapshot, auth, presence};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
};

type Image = Arc<[u8]>;

#[derive(Clone, PartialEq)]
enum Key {
    Avatar(String, String),
    Default(u8),
    Banner(String, String),
}

enum Request {
    Picture(Key),
    Presence(u32),
    Profile { token: String, id: String },
}

enum Reply {
    Picture(Key, Option<Image>),
    Presence(Option<Presence>),
    Profile(Option<Arc<Profile>>),
}

impl Request {
    fn run(self, stop: &AtomicBool) -> Reply {
        match self {
            Self::Picture(key) => {
                let image = match &key {
                    Key::Avatar(id, hash) => auth::avatar(id, hash, stop),
                    Key::Banner(id, hash) => auth::banner(id, hash, stop),
                    Key::Default(index) => auth::default_avatar(*index, stop),
                };
                Reply::Picture(key, image)
            }
            Self::Presence(pid) => Reply::Presence(presence::read(pid)),
            Self::Profile { token, id } => {
                Reply::Profile(auth::profile(&token, &id, stop).map(Arc::new))
            }
        }
    }
}

pub(super) struct Pictures {
    send: SyncSender<Request>,
    recv: Receiver<Reply>,
    cancel: Arc<AtomicBool>,
    failed: VecDeque<Key>,
    pub(super) pending: bool,
    busy: bool,
    next_status: Option<Instant>,
    was_expanded: bool,
    pub(super) profile_updated: bool,
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release)
    }
}

impl Pictures {
    pub(super) fn start() -> Result<Self> {
        let (send, work) = mpsc::sync_channel::<Request>(1);
        let (result, recv) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        thread::Builder::new()
            .name("Glass Discord profile and portraits".into())
            .spawn(move || {
                while let Ok(request) = work.recv() {
                    if stop.load(Ordering::Acquire) || result.send(request.run(&stop)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| "Unable to start Discord portraits.")?;
        Ok(Self {
            send,
            recv,
            cancel,
            failed: VecDeque::new(),
            pending: false,
            busy: false,
            next_status: None,
            was_expanded: false,
            profile_updated: false,
        })
    }

    // Consume the one-session token once. Neither it nor the raw JSON enters a snapshot.
    pub(super) fn enrich(&mut self, token: String, id: String) {
        self.busy = self.send.try_send(Request::Profile { token, id }).is_ok();
    }

    fn apply(&mut self, state: &mut Arc<Snapshot>, reply: Reply) -> bool {
        match reply {
            Reply::Presence(status) if !state.in_voice && state.presence != status => {
                Arc::make_mut(state).presence = status;
                true
            }
            Reply::Profile(Some(profile)) => {
                let current = &mut Arc::make_mut(state).profile;
                if self.profile_updated
                    && let Some(newer) = current
                {
                    // A live account event can race the initial profile fetch.
                    // Keep its identity and take only the HTTP-only fields.
                    let newer = Arc::make_mut(newer);
                    if newer.user.id != profile.user.id {
                        return false;
                    }
                    newer.tag.clone_from(&profile.tag);
                    newer.accent = profile.accent;
                    newer.banner_hash.clone_from(&profile.banner_hash);
                } else {
                    *current = Some(profile);
                }
                self.pending = true;
                true
            }
            Reply::Picture(key, None) => {
                if self.failed.len() == 256 {
                    self.failed.pop_front();
                }
                self.failed.push_back(key);
                false
            }
            Reply::Picture(key, Some(image)) => attach(Arc::make_mut(state), &key, image),
            _ => false,
        }
    }

    fn next_picture(&self, state: &Snapshot, expanded: bool) -> Option<Key> {
        let available = |key: &Key| !self.failed.contains(key);
        if state.in_voice {
            return state
                .members
                .iter()
                .take(256)
                .filter(|m| m.avatar.is_none() && !m.hash.is_empty())
                .map(|m| Key::Avatar(m.id.clone(), m.hash.clone()))
                .find(available);
        }
        let p = state.profile.as_ref()?;
        if p.user.avatar.is_none() {
            let key = if let Some(index) = p.default_avatar {
                Some(Key::Default(index))
            } else if !p.user.hash.is_empty() {
                Some(Key::Avatar(p.user.id.clone(), p.user.hash.clone()))
            } else {
                None
            };
            if let Some(key) = key.filter(available) {
                return Some(key);
            }
        }
        (expanded && p.banner.is_none() && !p.banner_hash.is_empty())
            .then(|| Key::Banner(p.user.id.clone(), p.banner_hash.clone()))
            .filter(available)
    }

    pub(super) fn update(&mut self, state: &mut Arc<Snapshot>, pid: u32, expanded: bool) -> bool {
        let now = Instant::now();
        let opening = expanded && !self.was_expanded;
        self.was_expanded = expanded;
        if state.in_voice || opening {
            self.next_status = None;
        }
        self.pending |= opening;
        let mut changed = false;
        if self.busy {
            let Ok(reply) = self.recv.try_recv() else {
                return false;
            };
            self.busy = false;
            if matches!(reply, Reply::Presence(_)) {
                self.next_status = Some(now + Duration::from_secs(2));
            }
            changed = self.apply(state, reply);
        }
        if !state.in_voice && self.next_status.is_none_or(|at| now >= at) {
            self.next_status = Some(now + Duration::from_secs(2));
            self.busy = self.send.try_send(Request::Presence(pid)).is_ok();
        } else if self.pending {
            self.busy = self
                .next_picture(state, expanded)
                .is_some_and(|k| self.send.try_send(Request::Picture(k)).is_ok());
            self.pending = self.busy;
        }
        changed
    }
}

// Late CDN replies must match the current user and artwork, even across call transitions.
fn attach(state: &mut Snapshot, key: &Key, image: Image) -> bool {
    let mut changed = false;
    if let Key::Avatar(id, hash) = key
        && let Some(m) = state
            .members
            .iter_mut()
            .find(|m| &m.id == id && &m.hash == hash)
    {
        m.avatar = Some(image.clone());
        changed = true;
    }
    let Some(profile) = state.profile.as_mut() else {
        return changed;
    };
    let own = match key {
        Key::Avatar(id, hash) => id == &profile.user.id && hash == &profile.user.hash,
        Key::Default(index) => profile.default_avatar == Some(*index),
        Key::Banner(id, hash) => id == &profile.user.id && hash == &profile.banner_hash,
    };
    if own {
        let profile = Arc::make_mut(profile);
        if matches!(key, Key::Banner(..)) {
            profile.banner = Some(image);
        } else {
            profile.user.avatar = Some(image);
        }
    }
    changed || own
}

#[test]
fn profile_reply_preserves_the_latest_identity_during_login() {
    let mut worker = Pictures::start().unwrap();
    worker.profile_updated = true;
    let profile = |name: &str, accent: u32| {
        let data = serde_json::json!({"id":"12","username":name,"accent_color":accent});
        Arc::new(Profile::parse(&data, "12", None).unwrap())
    };
    let mut state = Arc::new(Snapshot {
        profile: Some(profile("new", 0)),
        ..Default::default()
    });
    assert!(worker.apply(&mut state, Reply::Profile(Some(profile("old", 0x123456)))));
    let current = state.profile.as_ref().unwrap();
    assert_eq!(current.username, "new");
    assert_eq!(current.accent, Some(0x123456));
}

#[test]
fn late_portraits_do_not_overwrite_new_profile_or_call() {
    let mut state = Snapshot::default();
    let data = serde_json::json!({"id":"12","username":"Sky","avatar":"new","banner":"cover"});
    state.profile = Profile::parse(&data, "12", None).map(Arc::new);
    let photo: Image = Arc::from([3u8]);
    for key in [
        Key::Avatar("12".into(), "old".into()),
        Key::Default(2),
        Key::Banner("13".into(), "cover".into()),
    ] {
        assert!(!attach(&mut state, &key, photo.clone()));
    }
    assert!(attach(
        &mut state,
        &Key::Avatar("12".into(), "new".into()),
        photo.clone()
    ));
    assert!(attach(
        &mut state,
        &Key::Banner("12".into(), "cover".into()),
        photo
    ));
    let p = state.profile.unwrap();
    assert!(p.user.avatar.is_some() && p.banner.is_some());
}
