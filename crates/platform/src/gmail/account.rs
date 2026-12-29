//! Desktop OAuth with a one-use loopback receiver. The only mailbox request
//! Glass can send reads the INBOX label's unread message count.
use super::{INVALID, Outcome, SIGN_IN};
use crate::service_web::{
    Endpoint, GMAIL_REVOKED, Proof, bearer,
    loopback::Loopback,
    vault::{GMAIL, commit, valid_refresh_token},
};
use serde_json::Value;
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

const SCOPE: &str = "https://www.googleapis.com/auth/gmail.labels";

pub(super) struct Login {
    listener: Loopback,
    proof: Proof,
}

fn authorization_url(client: &str, redirect: &str, state: &str, challenge: &str) -> String {
    let scope = SCOPE.replace(':', "%3A").replace('/', "%2F");
    format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={client}\
             &response_type=code&redirect_uri={redirect}&scope={scope}\
             &state={state}&code_challenge_method=S256&code_challenge={challenge}\
             &access_type=offline&prompt=select_account%20consent"
    )
}

impl Login {
    pub fn prepare(client: &str) -> Outcome<(Self, String)> {
        let listener = Loopback::bind(0, "/", "Cannot receive Google sign-in on this PC.")?;
        let proof = Proof::new()?;
        let url = authorization_url(
            client,
            &listener.redirect(),
            listener.state(),
            &proof.challenge,
        );
        Ok((Self { listener, proof }, url))
    }

    fn exchange(self, client: &str, cancel: &AtomicBool) -> Outcome<Session> {
        let redirect = self.listener.redirect();
        let code = self.listener.wait(cancel)?;
        let form = format!(
            "grant_type=authorization_code&client_id={client}&redirect_uri={redirect}\
                            &code={code}&code_verifier={}",
            self.proof.verifier
        );
        exchange(client, &form, false, cancel)
    }
}

#[derive(Clone)]
pub(super) struct Session {
    token: Arc<str>,
    expires: Instant,
    pub remembered: bool,
}

impl Session {
    fn parse(body: &Value) -> Outcome<Self> {
        if let Some(scopes) = body.get("scope")
            && !scopes
                .as_str()
                .is_some_and(|s| s.split_ascii_whitespace().any(|scope| scope == SCOPE))
        {
            return Err("Google did not approve Gmail label access.");
        }
        let (token, expires) = bearer(body, 3600).ok_or(INVALID)?;
        Ok(Self {
            token: token.into(),
            expires,
            remembered: false,
        })
    }

    pub fn active(&self) -> bool {
        self.expires > Instant::now()
    }

    fn count(&self, cancel: &AtomicBool) -> Outcome<u32> {
        let deadline = self.expires.min(Instant::now() + Duration::from_secs(15));
        let bytes = Endpoint::GmailUnread(&self.token).send(deadline, cancel)?;
        unread(&bytes)
    }
}

fn unread(bytes: &[u8]) -> Outcome<u32> {
    let body: Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    body["messagesUnread"]
        .as_u64()
        .and_then(|n| n.try_into().ok())
        .ok_or(INVALID)
}

fn exchange(client: &str, form: &str, renewing: bool, cancel: &AtomicBool) -> Outcome<Session> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let reply = Endpoint::GoogleToken(form).send(deadline, cancel);
    if renewing && matches!(reply, Err(GMAIL_REVOKED)) {
        commit(cancel, || GMAIL.clear())?;
    }
    let body: Value = serde_json::from_slice(&reply?).map_err(|_| INVALID)?;
    let mut session = Session::parse(&body)?;
    session.remembered = if let Some(value) = body.get("refresh_token") {
        let token = value
            .as_str()
            .filter(|t| valid_refresh_token(t))
            .ok_or(INVALID)?;
        commit(cancel, || GMAIL.save(client, token)).is_ok()
    } else {
        renewing
    };
    Ok(session)
}

fn restore(client: &str, cancel: &AtomicBool) -> Outcome<Session> {
    let saved = GMAIL.load(client)?.ok_or(SIGN_IN)?;
    let form = GMAIL.refresh_form(client, &saved)?;
    exchange(client, &form, true, cancel)
}

pub(super) struct Update {
    pub session: Session,
    pub count: Outcome<u32>,
}

pub(super) fn check(
    client: &str,
    login: Option<Login>,
    current: Option<Session>,
    cancel: &AtomicBool,
) -> Outcome<Update> {
    let current = current.filter(Session::active);
    let can_retry = login.is_none() && current.as_ref().is_some_and(|s| s.remembered);
    let mut session = if let Some(login) = login {
        login.exchange(client, cancel)?
    } else if let Some(session) = current {
        session
    } else {
        restore(client, cancel)?
    };
    let mut count = session.count(cancel);
    if can_retry && count == Err(GMAIL_REVOKED) {
        session = restore(client, cancel)?;
        count = session.count(cancel);
    }
    Ok(Update { session, count })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn desktop_grant_is_limited_to_labels_and_bound_to_one_pkce_challenge() {
        let url = authorization_url("id", "loopback", "state-value", "challenge");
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
            json!({"token_type":"Bearer","expires_in":3600,"access_token":"test","scope":SCOPE});
        assert!(Session::parse(&body).unwrap().active());
        body["scope"] = json!(format!("{SCOPE}.wrong"));
        assert!(Session::parse(&body).is_err());
        body["scope"] = json!(SCOPE);
        body["access_token"] = json!("test\r\nother");
        assert!(Session::parse(&body).is_err());
    }

    #[test]
    fn active_count_schedules_one_refresh_and_pausing_releases_it() {
        let mut gmail = crate::gmail::Gmail::default();
        let before = Instant::now();
        let session = Session {
            token: "synthetic".into(),
            expires: before + Duration::from_secs(3600),
            remembered: true,
        };
        gmail.accept(Update {
            session,
            count: Ok(0),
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
