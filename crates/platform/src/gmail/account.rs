//! Desktop OAuth with a one-use loopback receiver and separate count and alert grants.
use super::{
    INVALID, Outcome, SIGN_IN,
    history::{self, Reading, Snapshot},
};
use crate::service_web::{
    Endpoint, GMAIL_REVOKED, Proof, bearer,
    loopback::Loopback,
    vault::{GMAIL, GMAIL_ALERTS, Vault, commit, valid_refresh_token},
};
use serde_json::Value;
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

const LABELS: &str = "https://www.googleapis.com/auth/gmail.labels";
const METADATA: &str = "https://www.googleapis.com/auth/gmail.metadata";

fn scope(alerts: bool) -> &'static str {
    if alerts { METADATA } else { LABELS }
}

fn vault(alerts: bool) -> &'static Vault {
    if alerts { &GMAIL_ALERTS } else { &GMAIL }
}

pub(super) struct Login {
    listener: Loopback,
    proof: Proof,
    alerts: bool,
}

fn authorization_url(
    client: &str,
    redirect: &str,
    state: &str,
    challenge: &str,
    alerts: bool,
) -> String {
    let scope = scope(alerts).replace(':', "%3A").replace('/', "%2F");
    format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={client}\
             &response_type=code&redirect_uri={redirect}&scope={scope}\
             &state={state}&code_challenge_method=S256&code_challenge={challenge}\
             &access_type=offline&prompt=select_account%20consent"
    )
}

impl Login {
    pub fn prepare(client: &str, alerts: bool) -> Outcome<(Self, String)> {
        let listener = Loopback::bind(0, "/", "Cannot receive Google sign-in on this PC.")?;
        let proof = Proof::new()?;
        let url = authorization_url(
            client,
            &listener.redirect(),
            listener.state(),
            &proof.challenge,
            alerts,
        );
        Ok((
            Self {
                listener,
                proof,
                alerts,
            },
            url,
        ))
    }

    fn exchange(self, client: &str, cancel: &AtomicBool) -> Outcome<Session> {
        let redirect = self.listener.redirect();
        let code = self.listener.wait(cancel)?;
        let form = format!(
            "grant_type=authorization_code&client_id={client}&redirect_uri={redirect}\
                            &code={code}&code_verifier={}",
            self.proof.verifier
        );
        exchange(client, &form, self.alerts, false, cancel)
    }
}

#[derive(Clone)]
pub(super) struct Session {
    token: Arc<str>,
    expires: Instant,
    pub remembered: bool,
    alerts: bool,
    snapshot: Option<Snapshot>,
}

impl Session {
    fn parse(body: &Value, alerts: bool, renewing: bool) -> Outcome<Self> {
        // A refresh may omit an unchanged scope. Its token comes exclusively
        // from the vault bound to this mode, package, Windows user and client.
        match body.get("scope") {
            Some(Value::String(granted)) if granted.trim() == scope(alerts) => {}
            None if renewing => {}
            _ => return Err("Google did not grant the requested Gmail access. Connect again."),
        }
        let (token, expires) = bearer(body, 3600).ok_or(INVALID)?;
        Ok(Self {
            token: token.into(),
            expires,
            remembered: false,
            alerts,
            snapshot: None,
        })
    }

    #[cfg(test)]
    pub(super) fn synthetic(alerts: bool) -> Self {
        Self {
            token: "synthetic".into(),
            expires: Instant::now() + Duration::from_secs(3600),
            remembered: true,
            alerts,
            snapshot: None,
        }
    }

    pub(super) fn alerts(&self) -> bool {
        self.alerts
    }

    pub fn active(&self) -> bool {
        self.expires > Instant::now()
    }

    fn read(&mut self, cancel: &AtomicBool) -> Outcome<Reading> {
        let deadline = self.expires.min(Instant::now() + Duration::from_secs(15));
        if self.alerts {
            return history::poll(&self.token, &mut self.snapshot, |endpoint| {
                endpoint.send(deadline, cancel)
            });
        }
        let bytes = Endpoint::GmailUnread(&self.token).send(deadline, cancel)?;
        Ok(Reading {
            count: unread(&bytes)?,
            ..Reading::default()
        })
    }
}

pub(super) fn unread(bytes: &[u8]) -> Outcome<u32> {
    #[derive(serde::Deserialize)]
    struct Count {
        #[serde(rename = "messagesUnread")]
        unread: u32,
    }
    serde_json::from_slice::<Count>(bytes)
        .map(|c| c.unread)
        .map_err(|_| INVALID)
}

fn exchange(
    client: &str,
    form: &str,
    alerts: bool,
    renewing: bool,
    cancel: &AtomicBool,
) -> Outcome<Session> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let reply = Endpoint::GoogleToken(form).send(deadline, cancel);
    if renewing && matches!(reply, Err(GMAIL_REVOKED)) {
        commit(cancel, || vault(alerts).clear())?;
    }
    let body: Value = serde_json::from_slice(&reply?).map_err(|_| INVALID)?;
    let mut session = Session::parse(&body, alerts, renewing)?;
    session.remembered = if let Some(value) = body.get("refresh_token") {
        let token = value
            .as_str()
            .filter(|t| valid_refresh_token(t))
            .ok_or(INVALID)?;
        commit(cancel, || vault(alerts).save(client, token)).is_ok()
    } else {
        renewing
    };
    Ok(session)
}

fn restore(
    client: &str,
    alerts: bool,
    snapshot: Option<Snapshot>,
    cancel: &AtomicBool,
) -> Outcome<Session> {
    let vault = vault(alerts);
    let saved = vault.load(client)?.ok_or(SIGN_IN)?;
    let form = vault.refresh_form(client, &saved)?;
    let mut session = exchange(client, &form, alerts, true, cancel)?;
    session.snapshot = snapshot;
    Ok(session)
}

pub(super) struct Update {
    pub session: Session,
    pub count: Outcome<u32>,
    pub arrivals: u32,
    pub reset: bool,
}

pub(super) fn check(
    client: &str,
    login: Option<Login>,
    current: Option<Session>,
    alerts: bool,
    cancel: &AtomicBool,
) -> Outcome<Update> {
    let current = current.filter(|s| s.alerts() == alerts);
    let snapshot = current.as_ref().and_then(|s| s.snapshot);
    let current = current.filter(Session::active);
    let can_retry = login.is_none() && current.as_ref().is_some_and(|s| s.remembered);
    let mut session = if let Some(login) = login {
        login.exchange(client, cancel)?
    } else if let Some(session) = current {
        session
    } else {
        restore(client, alerts, snapshot, cancel)?
    };
    let mut result = session.read(cancel);
    if can_retry && matches!(result, Err(GMAIL_REVOKED)) {
        session = restore(client, alerts, snapshot, cancel)?;
        result = session.read(cancel);
    }
    let (count, arrivals, reset) = match result {
        Ok(reading) => (Ok(reading.count), reading.arrivals, reading.reset),
        Err(error) => (Err(error), 0, false),
    };
    Ok(Update {
        session,
        count,
        arrivals,
        reset,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn desktop_grant_is_limited_to_labels_and_bound_to_one_pkce_challenge() {
        let url = authorization_url("id", "loopback", "state-value", "challenge", false);
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        assert!(url.contains("&scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fgmail.labels&"));
        assert!(
            url.contains("&state=state-value&code_challenge_method=S256&code_challenge=challenge&")
        );
        assert!(url.contains("&access_type=offline&"));
        for field in [
            "client_secret",
            "code_verifier",
            "gmail.metadata",
            "gmail.readonly",
        ] {
            assert!(!url.contains(field));
        }
        let mut body =
            json!({"token_type":"Bearer","expires_in":3600,"access_token":"test","scope":LABELS});
        assert!(Session::parse(&body, false, false).unwrap().active());
        body["scope"] = json!(format!("{LABELS}.wrong"));
        assert!(Session::parse(&body, false, false).is_err());
        body["scope"] = json!(LABELS);
        body["access_token"] = json!("test\r\nother");
        assert!(Session::parse(&body, false, false).is_err());
    }

    #[test]
    fn alerts_request_only_metadata_and_validate_scope_before_use() {
        let url = authorization_url("id", "target", "state", "challenge", true);
        assert!(url.contains("&scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fgmail.metadata&"));
        assert!(!url.contains("gmail.labels") && !url.contains("gmail.readonly"));
        let mut body = json!({"token_type":"Bearer","expires_in":3600,"access_token":"test"});
        assert!(Session::parse(&body, true, false).is_err());
        assert!(Session::parse(&body, true, true).unwrap().alerts());
        body["scope"] = json!(LABELS);
        assert!(Session::parse(&body, true, true).is_err());
        body["scope"] = json!(METADATA);
        assert!(Session::parse(&body, true, false).unwrap().alerts());
        assert!(Session::parse(&body, false, false).is_err());
        body["scope"] = json!(format!("{METADATA} {LABELS}"));
        assert!(Session::parse(&body, true, false).is_err());
    }

    #[test]
    fn active_count_schedules_one_refresh_and_pausing_releases_it() {
        let mut gmail = crate::gmail::Gmail::default();
        let before = Instant::now();
        let session = Session::synthetic(false);
        gmail.accept(Update {
            session,
            count: Ok(0),
            arrivals: 0,
            reset: false,
        });
        assert_eq!(gmail.unread(), Some(0));
        assert!(gmail.connected() && gmail.remembered());
        assert!(gmail.next.unwrap() >= before + crate::gmail::INTERVAL);
        assert!(!gmail.poll() && !gmail.busy());
        gmail.pause();
        assert!(gmail.remembered() && !gmail.connected());
        assert!(gmail.unread().is_none() && gmail.next.is_none());
    }

    #[test]
    fn unread_uses_message_count_and_never_invents_a_zero() {
        assert_eq!(
            unread(br#"{"messagesUnread":37,"threadsUnread":2}"#),
            Ok(37)
        );
        assert_eq!(unread(br#"{"messagesUnread":0}"#), Ok(0));
        for data in [
            "{}",
            "bad",
            r#"{"messagesUnread":"2"}"#,
            r#"{"messagesUnread":-1}"#,
            r#"{"messagesUnread":4294967296}"#,
        ] {
            assert!(unread(data.as_bytes()).is_err());
        }
    }
}
