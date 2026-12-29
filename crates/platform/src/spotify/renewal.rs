//! Only the Spotify token endpoint receives a refresh token. A late worker
//! cannot rewrite a saved grant after Disconnect has cleared it.
use super::{INVALID, Outcome, Session, http, valid_client_id, valid_refresh_token, vault};
use crate::service_web::SPOTIFY_REVOKED;
use serde_json::Value;
use std::{
    fmt::Write,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

static STORAGE: Mutex<()> = Mutex::new(());
const SIGN_IN: &str = "Connect Spotify to restore your playlists.";

fn commit(cancel: &AtomicBool, change: impl FnOnce() -> Outcome<()>) -> Outcome<()> {
    let _lock = STORAGE.lock().unwrap_or_else(|err| err.into_inner());
    if cancel.load(Ordering::Acquire) {
        return Err("Request cancelled.");
    }
    change()
}

pub(super) fn forget() -> Outcome<()> {
    commit(&AtomicBool::new(false), vault::clear)
}

fn form(client: &str, token: &str) -> Outcome<String> {
    if !valid_client_id(client) || !valid_refresh_token(token) {
        return Err(SIGN_IN);
    }
    let mut form = format!("grant_type=refresh_token&client_id={client}&refresh_token=");
    for byte in token.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            form.push(char::from(byte));
        } else {
            write!(&mut form, "%{byte:02X}").expect("writing to String");
        }
    }
    Ok(form)
}

pub(super) fn renew(client: &str, cancel: &AtomicBool) -> Outcome<Value> {
    let saved = vault::load(client)?.ok_or(SIGN_IN)?;
    let result = http::exchange(&form(client, &saved)?, cancel);
    if matches!(result, Err(SPOTIFY_REVOKED)) {
        commit(cancel, vault::clear)?;
    }
    result
}

fn replacement(data: &Value) -> Outcome<Option<&str>> {
    data.get("refresh_token")
        .map(|value| {
            value
                .as_str()
                .filter(|token| valid_refresh_token(token))
                .ok_or(INVALID)
        })
        .transpose()
}

pub(super) fn accept(
    client: &str,
    data: &Value,
    renewing: bool,
    cancel: &AtomicBool,
) -> Outcome<(Session, bool)> {
    let session = Session::parse(data)?;
    let remembered = match replacement(data)? {
        Some(token) => commit(cancel, || vault::save(client, token)).is_ok(),
        None => renewing,
    };
    Ok((session, remembered))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn refresh_uses_one_encoded_field_and_rejects_malformed_inputs() {
        let id = "0123456789abcdef0123456789abcdef";
        let data = form(id, "test+A=B&scope=more%/").unwrap();
        assert_eq!(
            data,
            format!(
                "grant_type=refresh_token&client_id={id}&refresh_token=test%2BA%3DB%26scope%3Dmore%25%2F"
            )
        );
        assert!(form("wrong", "test").is_err());
        for token in ["", "a\n", "a b", &"x".repeat(8193)] {
            assert!(form(id, token).is_err());
        }
    }

    #[test]
    fn tokens_rotate_only_when_a_valid_replacement_arrives() {
        let cancel = AtomicBool::new(false);
        let data = json!({"token_type":"Bearer", "expires_in":3600, "access_token":"test"});
        assert_eq!(replacement(&data), Ok(None));
        assert!(accept("test", &data, true, &cancel).unwrap().1);
        assert!(!accept("test", &data, false, &cancel).unwrap().1);
        assert_eq!(
            replacement(&json!({"refresh_token":"updated"})),
            Ok(Some("updated"))
        );
        assert_eq!(replacement(&json!({"refresh_token":""})), Err(INVALID));
        assert!(commit(&AtomicBool::new(true), || panic!("late save")).is_err());
    }
}
