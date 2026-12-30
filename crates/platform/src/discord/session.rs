use super::{
    Action, Arc, Duration, Instant, Ordering, Result, Shared, Snapshot, auth,
    pipe::{self, Pipe},
    roster::snowflake,
};
use crate::service_web;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{
        atomic::AtomicBool,
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
};

const EVENTS: [&str; 5] = [
    "VOICE_STATE_CREATE",
    "VOICE_STATE_UPDATE",
    "VOICE_STATE_DELETE",
    "SPEAKING_START",
    "SPEAKING_STOP",
];
const DENIED: &str = "Discord refused this control.";
const CONSENT: &str = "Connect to allow Discord access.";
const TIMEOUT: &str = "Discord did not respond.";
const INVALID: &str = "Unexpected Discord desktop reply.";
const REFRESH: &str = "Refreshing Discord voice…";
const RENEW: &str = "Renewing Discord access…";
const RECHECK: Duration = Duration::from_secs(60);

// Allow only known temporary failures. Consent, invalid grants, unknown protocol
// errors and account mismatches always require a new explicit connection.
fn retry_after(reason: &str, previous: Duration, uptime: Duration) -> Option<Duration> {
    let previous = if uptime >= Duration::from_secs(30) {
        Duration::ZERO
    } else {
        previous
    };
    let (min, max) = match reason {
        RENEW if uptime >= Duration::from_secs(30) => return Some(Duration::ZERO),
        pipe::ABSENT => (1, 2),
        pipe::UNTRUSTED => (30, 60),
        service_web::DISCORD_LIMIT => (60, 300),
        TIMEOUT | REFRESH | RENEW | pipe::CLOSED | service_web::NETWORK | service_web::TIMEOUT => {
            (1, 60)
        }
        _ => return None,
    };
    Some((previous * 2).clamp(Duration::from_secs(min), Duration::from_secs(max)))
}

fn rpc_error(cmd: &str, data: &Value) -> &'static str {
    match data["code"].as_u64() {
        Some(5001 | 5002) => TIMEOUT,
        // An internal RPC error while the client loads is not a refusal.
        Some(1000) if data["error"].is_null() => REFRESH,
        Some(4005) if matches!(cmd, "SUBSCRIBE" | "GET_SELECTED_VOICE_CHANNEL") => REFRESH,
        Some(5000)
            if matches!(
                data["error"].as_str(),
                Some("server_error" | "temporarily_unavailable")
            ) =>
        {
            service_web::NETWORK
        }
        Some(4007..=4009 | 5000) => CONSENT,
        _ if matches!(cmd, "AUTHORIZE" | "AUTHENTICATE") => CONSENT,
        Some(1000) => REFRESH,
        _ => DENIED,
    }
}

struct Session<'a> {
    shared: &'a Shared,
    pipe: Pipe,
    serial: u64,
    pending: VecDeque<Value>,
    user: String,
    current: Arc<Snapshot>,
    pictures: Pictures,
}

pub(super) fn run(shared: &Shared, mut interactive: bool) {
    let mut delay = Duration::ZERO;
    let mut last_status = None;
    while !shared.stop.load(Ordering::Acquire) {
        let mut uptime = Duration::ZERO;
        // A click authorizes at most this immediate attempt, never a later retry.
        let prompt = std::mem::take(&mut interactive);
        let result = Pipe::connect(&shared.stop).and_then(|pipe| {
            let mut s = Session {
                shared,
                pipe,
                serial: 0,
                pending: VecDeque::new(),
                user: String::new(),
                current: Arc::default(),
                pictures: Pictures::start()?,
            };
            let expires = s.login(prompt)?;
            s.selected()?;
            last_status = None;
            let since = Instant::now();
            let result = s.listen(expires);
            uptime = since.elapsed();
            result
        });
        if shared.stop.load(Ordering::Acquire) {
            return;
        }
        let message = result.err().unwrap_or(RENEW);
        let retry = retry_after(message, delay, uptime);
        if last_status != Some(message) {
            let mut status = Snapshot::status(message);
            status.retrying = retry.is_some();
            shared.publish(&Arc::new(status), None);
            last_status = Some(message);
        }
        let Some(next) = retry else {
            return;
        };
        delay = next;
        let until = Instant::now() + delay;
        while !shared.stop.load(Ordering::Acquire) && Instant::now() < until {
            thread::park_timeout(until.saturating_duration_since(Instant::now()));
        }
    }
}

impl Session<'_> {
    fn login(&mut self, interactive: bool) -> Result<Instant> {
        let cancel = &self.shared.stop;
        self.pipe.send(
            0,
            &json!({"v":1,"client_id":self.shared.application}),
            cancel,
        )?;
        let ready = self
            .pipe
            .receive(Duration::from_secs(6), cancel)?
            .ok_or(TIMEOUT)?;
        if ready["evt"] != "READY" {
            return Err(INVALID);
        }
        let grant = auth::Grant::new(&self.shared.application)?;
        let code = self.request("AUTHORIZE", grant.args(interactive), None)?;
        let (access, expires) = grant.exchange(code["code"].as_str().ok_or(CONSENT)?, cancel)?;
        let auth = self.request("AUTHENTICATE", json!({"access_token":access}), None)?;
        let granted = auth["scopes"].as_array().ok_or(CONSENT)?;
        if auth["application"]["id"] != self.shared.application
            || granted.len() != 2
            || !["rpc", "identify"]
                .iter()
                .all(|scope| granted.iter().any(|s| s == scope))
        {
            return Err(CONSENT);
        }
        self.user = snowflake(&auth["user"]["id"]).ok_or(CONSENT)?.into();
        self.request("SUBSCRIBE", json!({}), Some("VOICE_CHANNEL_SELECT"))?;
        Ok(expires)
    }

    fn request(&mut self, cmd: &str, args: Value, evt: Option<&str>) -> Result<Value> {
        let wait_for_user = cmd == "AUTHORIZE" && args["prompt"] != "none";
        self.serial += 1;
        let nonce = self.serial.to_string();
        let mut packet = json!({"cmd":cmd,"nonce":nonce,"args":args});
        if let Some(evt) = evt {
            packet["evt"] = json!(evt)
        }
        let cancel = &self.shared.stop;
        self.pipe.send(1, &packet, cancel)?;
        let until = Instant::now() + Duration::from_secs(if wait_for_user { 120 } else { 8 });
        loop {
            let remaining = until
                .checked_duration_since(Instant::now())
                .ok_or(TIMEOUT)?;
            let mut frame = self.pipe.receive(remaining, cancel)?.ok_or(TIMEOUT)?;
            if frame["nonce"] == nonce {
                if frame["evt"] == "ERROR" {
                    return Err(rpc_error(cmd, &frame["data"]));
                }
                if frame["cmd"] != cmd
                    || frame.get("data").is_none()
                    || evt.is_some_and(|name| frame["data"]["evt"] != name)
                {
                    return Err(INVALID);
                }
                return Ok(frame["data"].take());
            }
            if frame["cmd"] == "DISPATCH" {
                if self.pending.len() >= 256 {
                    return Err(REFRESH);
                }
                self.pending.push_back(frame);
            }
        }
    }

    fn selected(&mut self) -> Result<()> {
        let data = self.request("GET_SELECTED_VOICE_CHANNEL", json!({}), None)?;
        let mut state = Snapshot::selected(&data, &self.user, &self.current)?;
        if self.current.channel_id != state.channel_id {
            if let Ok(mut inbox) = self.shared.inbox.lock() {
                inbox.commands.clear();
                inbox.notices.clear();
            }
            if self.current.in_voice {
                for event in EVENTS {
                    match self.request(
                        "UNSUBSCRIBE",
                        json!({"channel_id":self.current.channel_id}),
                        Some(event),
                    ) {
                        Ok(_) | Err(DENIED) => {}
                        Err(msg) => return Err(msg),
                    }
                }
            }
            // Old speaking packets have no channel ID. Only channel changes can cross this boundary.
            self.pending
                .retain(|frame| frame["evt"] == "VOICE_CHANNEL_SELECT");
            if state.in_voice {
                for event in EVENTS {
                    self.request(
                        "SUBSCRIBE",
                        json!({"channel_id":state.channel_id}),
                        Some(event),
                    )?;
                }
                // Close the race between initial enumeration and the last subscription.
                let fresh = self.request("GET_SELECTED_VOICE_CHANNEL", json!({}), None)?;
                if fresh["id"] == state.channel_id {
                    state = Snapshot::selected(&fresh, &self.user, &state)?;
                } else {
                    self.pending
                        .push_back(json!({"evt":"VOICE_CHANNEL_SELECT"}));
                }
            }
        }
        self.current = Arc::new(state);
        self.pictures.pending = true;
        self.shared.publish(&self.current, None);
        Ok(())
    }

    fn dispatch(&mut self, frame: &Value) -> Result<()> {
        let event = frame["evt"].as_str().unwrap_or_default();
        let data = &frame["data"];
        if event == "VOICE_CHANNEL_SELECT"
            || (event == "VOICE_STATE_DELETE" && data["user"]["id"] == self.user)
        {
            return self.selected();
        }
        if let Some(notice) = Arc::make_mut(&mut self.current).apply(event, data, &self.user) {
            self.pictures.pending |= event.starts_with("VOICE_STATE_");
            self.shared.publish(&self.current, notice);
        }
        Ok(())
    }

    fn listen(&mut self, expires: Instant) -> Result<()> {
        // A suspended desktop can leave its pipe open without ever dispatching a
        // channel change. A sparse local read checks liveness and repairs missed joins.
        let mut recheck = Instant::now() + RECHECK;
        while !self.shared.stop.load(Ordering::Acquire) && Instant::now() < expires {
            if Instant::now() >= recheck {
                self.selected()?;
                recheck = Instant::now() + RECHECK;
            }
            while let Some(frame) = self.pending.pop_front() {
                self.dispatch(&frame)?
            }
            if self.pictures.update(&mut self.current) {
                self.shared.publish(&self.current, None);
            }
            let command = self
                .shared
                .inbox
                .lock()
                .map_err(|_| INVALID)?
                .commands
                .pop_front();
            if let Some((id, action)) = command {
                if id == self.current.channel_id && self.current.in_voice {
                    match self.control(action) {
                        Ok(()) => {}
                        Err(DENIED) => {
                            Arc::make_mut(&mut self.current).status = DENIED;
                            self.shared.publish(&self.current, None);
                        }
                        Err(e) => return Err(e),
                    }
                }
                continue;
            }
            let delay = if self.shared.expanded.load(Ordering::Relaxed) {
                32
            } else {
                150
            };
            if let Some(frame) = self
                .pipe
                .receive(Duration::from_millis(delay), &self.shared.stop)?
            {
                self.dispatch(&frame)?;
            }
        }
        Ok(())
    }

    fn control(&mut self, action: Action) -> Result<()> {
        let (cmd, args) = control_request(&self.current, action)?;
        let change = self.request(cmd, args, None)?;
        let state = Arc::make_mut(&mut self.current);
        state.status = "";
        match cmd {
            "SET_USER_VOICE_SETTINGS" => {
                if let Some(m) = state.members.iter_mut().find(|m| change["user_id"] == m.id) {
                    if let Some(volume) = change["volume"].as_f64() {
                        m.volume = volume.round().clamp(0., 200.) as u16
                    }
                    if let Some(mute) = change["mute"].as_bool() {
                        m.local_mute = mute
                    }
                }
            }
            "SET_VOICE_SETTINGS" => {
                if let Some(mute) = change["mute"].as_bool() {
                    state.muted = mute
                }
                if let Some(deaf) = change["deaf"].as_bool() {
                    state.deafened = deaf
                }
            }
            _ => return self.selected(),
        }
        self.shared.publish(&self.current, None);
        Ok(())
    }
}

fn control_request(state: &Snapshot, action: Action) -> Result<(&'static str, Value)> {
    let other = |id: &str| {
        state
            .members
            .iter()
            .find(|m| m.id == id && !m.me)
            .ok_or(DENIED)
    };
    Ok(match action {
        Action::Mic => ("SET_VOICE_SETTINGS", json!({"mute":!state.muted})),
        Action::Deafen => ("SET_VOICE_SETTINGS", json!({"deaf":!state.deafened})),
        Action::Leave => (
            "SELECT_VOICE_CHANNEL",
            json!({"channel_id":null,"navigate":false}),
        ),
        Action::Mute(id) => (
            "SET_USER_VOICE_SETTINGS",
            json!({"user_id":id,"mute":!other(&id)?.local_mute}),
        ),
        Action::Volume(id, value) => (
            "SET_USER_VOICE_SETTINGS",
            json!({"user_id":other(&id)?.id,"volume":value.min(200)}),
        ),
    })
}

type ImageKey = (String, String);
type Photo = (ImageKey, Option<Arc<[u8]>>);

// A slow CDN request never blocks the RPC reader. Keep one in flight at a time.
struct Pictures {
    send: SyncSender<ImageKey>,
    recv: Receiver<Photo>,
    cancel: Arc<AtomicBool>,
    failed: VecDeque<ImageKey>,
    pending: bool,
    busy: bool,
}
impl Drop for Pictures {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release)
    }
}
impl Pictures {
    fn start() -> Result<Self> {
        let (send, work) = mpsc::sync_channel::<ImageKey>(1);
        let (result, recv) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        thread::Builder::new()
            .name("Glass voice portraits".into())
            .spawn(move || {
                while let Ok(key) = work.recv() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let image = auth::avatar(&key.0, &key.1, &stop);
                    if result.send((key, image)).is_err() {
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
        })
    }

    fn update(&mut self, state: &mut Arc<Snapshot>) -> bool {
        if !self.pending {
            return false;
        }
        let mut changed = false;
        if let Ok((key, image)) = self.recv.try_recv() {
            self.busy = false;
            if image.is_none() {
                if self.failed.len() == 256 {
                    self.failed.pop_front();
                }
                self.failed.push_back(key);
            } else if let Some(index) = state
                .members
                .iter()
                .position(|m| m.id == key.0 && m.hash == key.1)
            {
                Arc::make_mut(state).members[index].avatar = image;
                changed = true;
            }
        }
        if !self.busy {
            let next = state.members.iter().take(256).find(|m| {
                !m.hash.is_empty()
                    && m.avatar.is_none()
                    && !self.failed.iter().any(|k| k.0 == m.id && k.1 == m.hash)
            });
            self.busy =
                next.is_some_and(|m| self.send.try_send((m.id.clone(), m.hash.clone())).is_ok());
            self.pending = self.busy;
        }
        changed
    }
}

#[test]
fn denied_consent_or_invalid_token_never_retries() {
    for reason in [
        rpc_error("AUTHORIZE", &json!({"code":5000, "error":"access_denied"})),
        rpc_error("AUTHORIZE", &Value::Null),
        rpc_error("AUTHENTICATE", &json!({"code":4009})),
        rpc_error("SUBSCRIBE", &json!({"code":4006})),
        service_web::DISCORD_REJECTED,
        INVALID,
    ] {
        assert_eq!(retry_after(reason, RECHECK, RECHECK), None);
    }
}

#[test]
fn reconnect_backs_off_across_short_sessions_and_resets_after_stable_access() {
    let mut delay = Duration::ZERO;
    for reason in [pipe::ABSENT, TIMEOUT, service_web::NETWORK, pipe::CLOSED] {
        let next = retry_after(reason, delay, Duration::from_secs(1)).unwrap();
        assert!(next > delay);
        delay = next;
    }
    assert_eq!(
        retry_after(pipe::CLOSED, delay, RECHECK),
        Some(Duration::from_secs(1))
    );
    assert_eq!(retry_after(RENEW, delay, RECHECK), Some(Duration::ZERO));
    let starting = rpc_error("AUTHORIZE", &json!({"code":1000}));
    assert_eq!(
        retry_after(starting, Duration::ZERO, Duration::ZERO),
        Some(Duration::from_secs(1))
    );
    assert_eq!(
        retry_after(pipe::ABSENT, RECHECK, Duration::ZERO),
        Some(Duration::from_secs(2))
    );
    let stale = rpc_error("SUBSCRIBE", &json!({"code":4005}));
    assert_eq!(
        retry_after(stale, Duration::ZERO, Duration::ZERO),
        Some(Duration::from_secs(1))
    );
    for seconds in [60, 120, 240, 300, 300] {
        delay = retry_after(service_web::DISCORD_LIMIT, delay, Duration::ZERO).unwrap();
        assert_eq!(delay, Duration::from_secs(seconds));
    }
}

#[test]
fn actions_target_only_current_peers_and_bound_volume() {
    use super::Member;
    let mut state = Snapshot::default();
    state.members.push(Member {
        id: "2".into(),
        ..Default::default()
    });
    assert_eq!(
        control_request(&state, Action::Volume("2".into(), 400))
            .unwrap()
            .1,
        json!({"user_id":"2","volume":200})
    );
    assert!(control_request(&state, Action::Mute("3".into())).is_err());
    state.members[0].me = true;
    assert!(control_request(&state, Action::Mute("2".into())).is_err());
    assert_eq!(
        control_request(&state, Action::Leave).unwrap().1["channel_id"],
        Value::Null
    );
}
