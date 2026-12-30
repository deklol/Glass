//! Desktop consent uses IPC. Only Discord's token endpoint receives the one-time code.
use crate::service_web::{Endpoint, Proof, bearer};
use serde_json::{Value, json};
use std::{
    fmt::Write,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

type Outcome<T> = Result<T, &'static str>;
const INVALID: &str = "Unexpected Discord sign-in response. Connect again.";
const SCOPES: [&str; 2] = ["rpc", "identify"];

pub(super) struct Grant<'a>(Proof, &'a str);

impl<'a> Grant<'a> {
    pub(super) fn new(application: &'a str) -> Outcome<Self> {
        if !super::valid_application(application) {
            return Err("Invalid Discord application ID.");
        }
        Ok(Self(Proof::new()?, application))
    }

    pub(super) fn args(&self, interactive: bool) -> Value {
        // Desktop RPC uses the registered default. Send the URI only during exchange.
        let mut args = json!({
            "client_id": self.1,
            "scopes": SCOPES,
            "response_type": "code",
            "code_challenge": self.0.challenge,
            "code_challenge_method": "S256",
        });
        if !interactive {
            args["prompt"] = json!("none");
        }
        args
    }

    fn form(&self, code: &str) -> Outcome<String> {
        if code.is_empty() || code.len() > 4096 || !code.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(INVALID);
        }
        let mut form = format!(
            "client_id={}&grant_type=authorization_code&redirect_uri={}&code_verifier={}&code=",
            self.1,
            super::REDIRECT_URI.replace(':', "%3A").replace('/', "%2F"),
            self.0.verifier
        );
        for byte in code.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                form.push(char::from(byte));
            } else {
                write!(form, "%{byte:02X}").map_err(|_| INVALID)?;
            }
        }
        Ok(form)
    }

    pub(super) fn exchange(self, code: &str, cancel: &AtomicBool) -> Outcome<(String, Instant)> {
        let form = self.form(code)?;
        let deadline = Instant::now() + Duration::from_secs(15);
        let bytes = Endpoint::DiscordToken(&form).send(deadline, cancel)?;
        let data = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
        session(&data)
    }
}

fn session(data: &Value) -> Outcome<(String, Instant)> {
    let scopes = data["scope"]
        .as_str()
        .ok_or(INVALID)?
        .split_ascii_whitespace();
    if scopes.clone().count() != SCOPES.len()
        || !SCOPES
            .iter()
            .all(|expected| scopes.clone().any(|s| s == *expected))
    {
        return Err("Discord did not confirm the requested permissions.");
    }
    let (token, expires) = bearer(data, 7 * 86400).ok_or(INVALID)?;
    Ok((token.to_owned(), expires))
}

fn valid_avatar(id: &str, hash: &str) -> bool {
    let digest = hash.strip_prefix("a_").unwrap_or(hash);
    id.len() <= 20
        && !id.starts_with('0')
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok()
        && digest.len() == 32
        && digest.bytes().all(|b| b.is_ascii_hexdigit())
}

fn bounded_png(bytes: &[u8], limit: u32) -> bool {
    bytes.len() >= 45
        && bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        && bytes.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
        && bytes[16..24]
            .chunks_exact(4)
            .all(|n| (1..=limit).contains(&u32::from_be_bytes([n[0], n[1], n[2], n[3]])))
}

pub(super) fn avatar(id: &str, hash: &str, cancel: &AtomicBool) -> Option<Arc<[u8]>> {
    if !valid_avatar(id, hash) {
        return None;
    }
    picture(Endpoint::DiscordAvatar { id, hash }, 64, cancel)
}

pub(super) fn banner(id: &str, hash: &str, cancel: &AtomicBool) -> Option<Arc<[u8]>> {
    if !valid_avatar(id, hash) {
        return None;
    }
    picture(Endpoint::DiscordBanner { id, hash }, 512, cancel)
}

pub(super) fn default_avatar(index: u8, cancel: &AtomicBool) -> Option<Arc<[u8]>> {
    if index >= 6 {
        return None;
    }
    picture(Endpoint::DiscordDefaultAvatar(index), 256, cancel)
}

fn picture(endpoint: Endpoint<'_>, limit: u32, cancel: &AtomicBool) -> Option<Arc<[u8]>> {
    let bytes = endpoint
        .send(Instant::now() + Duration::from_secs(8), cancel)
        .ok()?;
    bounded_png(&bytes, limit).then(|| bytes.into())
}

pub(super) fn profile(token: &str, id: &str, cancel: &AtomicBool) -> Option<super::Profile> {
    let bytes = Endpoint::DiscordProfile(token)
        .send(Instant::now() + Duration::from_secs(6), cancel)
        .ok()?;
    let data = serde_json::from_slice(&bytes).ok()?;
    super::Profile::parse(&data, id, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_and_verifier_stay_on_separate_requests() {
        for id in [
            "",
            "123",
            "000000000000000000",
            "12345678901234567&",
            "18446744073709551616",
        ] {
            assert!(Grant::new(id).is_err());
        }
        let id = "123456789012345678";
        let grant = Grant::new(id).unwrap();
        let args = grant.args(true);
        assert!(args.get("prompt").is_none());
        assert_eq!(grant.args(false)["prompt"], "none");
        assert_eq!(args["client_id"], id);
        assert_eq!(args["scopes"], json!(["rpc", "identify"]));
        assert_eq!(args["code_challenge"].as_str().unwrap().len(), 43);
        assert_eq!(args["code_challenge_method"], "S256");
        assert!(args.get("redirect_uri").is_none() && args.get("code_verifier").is_none());
        let form = grant.form("a+b%&x=1").unwrap();
        assert!(form.starts_with(&format!("client_id={id}&")));
        assert!(form.ends_with("&code=a%2Bb%25%26x%3D1"));
        assert!(form.contains("redirect_uri=http%3A%2F%2F127.0.0.1%2Fcallback&"));
        assert!(grant.form("").is_err() && grant.form("a\r\nb").is_err());
    }

    #[test]
    fn discord_requires_exact_scopes_and_a_live_bearer() {
        let mut data = json!({"token_type":"Bearer","expires_in":604800,"access_token":"sample","scope":"identify rpc"});
        assert!(session(&data).is_ok());
        for value in [
            "identify",
            "rpc rpc",
            "rpc identify email",
            "rpc.voice.read identify",
        ] {
            data["scope"] = json!(value);
            assert!(session(&data).is_err());
        }
        data["scope"] = json!("rpc identify");
        data["expires_in"] = json!(0);
        assert!(session(&data).is_err());
    }

    #[test]
    fn avatar_fields_cannot_change_the_request_or_expand_a_decode() {
        let digest = "0123456789abcdef0123456789abcdef";
        assert!(valid_avatar("12", digest));
        assert!(valid_avatar("12", &format!("a_{digest}")));
        for id in ["", "0", "+12", "1/2", "18446744073709551616"] {
            assert!(!valid_avatar(id, digest));
        }
        assert!(!valid_avatar("12", &format!("{digest}?other")));
        assert!(avatar("12", digest, &AtomicBool::new(true)).is_none());
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0@\0\0\0@".to_vec();
        png.resize(40, 0);
        png.extend_from_slice(b"\0\0\0\0IEND\xaeB\x60\x82");
        assert!(bounded_png(&png, 64));
        png[19] = 65;
        assert!(!bounded_png(&png, 64));
        assert!(bounded_png(&png, 512));
        assert!(default_avatar(6, &AtomicBool::new(false)).is_none());
        assert!(banner("12", "../", &AtomicBool::new(false)).is_none());
        assert!(!bounded_png(&png[..14], 512));
    }
}
