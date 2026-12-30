//! Bounded WinHTTP for fixed service endpoints. No automatic redirects or cookies.
pub(crate) mod loopback;
pub(crate) mod vault;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::Value;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Networking::WinHttp::*,
        Security::Cryptography::{
            BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, BCryptHash,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

type Outcome<T> = Result<T, &'static str>;
pub(crate) const NETWORK: &str = "Cannot reach the service securely. Check your connection.";
pub(crate) const TIMEOUT: &str = "The request timed out.";
pub(crate) const DISCORD_LIMIT: &str = "Discord rate limit reached. Retrying later.";
pub(crate) const DISCORD_REJECTED: &str = "Discord rejected the request. Connect again.";
pub(crate) const SPOTIFY_LIMIT: &str = "Spotify rate limit reached. Try again later.";
pub(crate) const SPOTIFY_REVOKED: &str = "Spotify authorisation expired. Connect again.";
pub(crate) const SPOTIFY_SIGN_IN: &str = "Spotify rejected the sign-in. Connect again.";
pub(crate) const GMAIL_REVOKED: &str = "Gmail access expired. Connect again.";
pub(crate) const GMAIL_LIMIT: &str = "Gmail is limiting requests. Try again later.";
pub(crate) const GMAIL_ACCESS: &str = "Check Gmail API access and Google test users.";
pub(crate) const GMAIL_HISTORY_GAP: &str = "Gmail history is no longer available.";
static SPOTIFY_RETRY: Mutex<Option<Instant>> = Mutex::new(None);
const CRYPTO: &str = "Windows could not secure the sign-in.";

pub(crate) fn random_token() -> Outcome<String> {
    let mut random = [0; 32];
    // SAFETY: Windows fills the entire private buffer synchronously.
    unsafe { BCryptGenRandom(None, &mut random, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(|_| CRYPTO)?;
    Ok(URL_SAFE_NO_PAD.encode(random))
}

pub(crate) struct Proof {
    pub verifier: String,
    pub challenge: String,
}

impl Proof {
    pub fn new() -> Outcome<Self> {
        let verifier = random_token()?;
        let mut digest = [0; 32];
        // SAFETY: The SHA-256 pseudo-handle is process-wide. The digest has exactly 32 bytes.
        unsafe {
            BCryptHash(
                BCRYPT_SHA256_ALG_HANDLE,
                None,
                verifier.as_bytes(),
                &mut digest,
            )
        }
        .ok()
        .map_err(|_| CRYPTO)?;
        Ok(Self {
            verifier,
            challenge: URL_SAFE_NO_PAD.encode(digest),
        })
    }
}

pub(crate) fn bearer(json: &Value, max_seconds: u64) -> Option<(&str, Instant)> {
    let token = json["access_token"].as_str()?;
    let seconds = json["expires_in"].as_u64()?.min(max_seconds);
    if !json["token_type"].as_str()?.eq_ignore_ascii_case("bearer")
        || seconds <= 10
        || token.is_empty()
        || token.len() > 8192
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
    {
        return None;
    }
    Some((
        token,
        Instant::now().checked_add(Duration::from_secs(seconds - 10))?,
    ))
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Outcome<Self> {
        if raw.is_null() {
            Err(NETWORK)
        } else {
            Ok(Self(raw))
        }
    }

    fn option(&self, option: u32, value: u32) -> Outcome<()> {
        // SAFETY: All options used here copy one DWORD synchronously from the calling thread.
        unsafe { WinHttpSetOption(Some(self.0), option, Some(&value.to_ne_bytes())) }
            .map_err(|_| NETWORK)
    }

    fn header_number(&self, header: u32) -> Option<u32> {
        let mut value = 0u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: Numeric queries write one DWORD into the caller's live value slot.
        unsafe {
            WinHttpQueryHeaders(
                self.0,
                header | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut value).cast()),
                &mut size,
                null_mut(),
            )
        }
        .ok()
        .map(|()| value)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Every non-null WinHTTP handle has one owner. Child handles drop first.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub(crate) enum Endpoint<'a> {
    GoogleToken(&'a str),
    GmailUnread(&'a str),
    GmailProfile(&'a str),
    GmailHistory {
        token: &'a str,
        start: u64,
        page: Option<&'a str>,
    },
    SpotifyToken(&'a str),
    SpotifyPlaylists {
        token: &'a str,
        offset: usize,
        limit: usize,
    },
    SpotifyItems {
        token: &'a str,
        id: &'a str,
        offset: usize,
        limit: usize,
    },
    SpotifyPlay {
        token: &'a str,
        body: &'a str,
    },
    SpotifyState(&'a str),
    SpotifyControl {
        token: &'a str,
        change: crate::spotify::PlaybackChange,
    },
    DiscordToken(&'a str),
    DiscordProfile(&'a str),
    DiscordBanner {
        id: &'a str,
        hash: &'a str,
    },
    DiscordDefaultAvatar(u8),
    DiscordAvatar {
        id: &'a str,
        hash: &'a str,
    },
}

impl<'a> Endpoint<'a> {
    fn spotify_api(&self) -> bool {
        matches!(
            self,
            Self::SpotifyPlaylists { .. }
                | Self::SpotifyItems { .. }
                | Self::SpotifyPlay { .. }
                | Self::SpotifyState(_)
                | Self::SpotifyControl { .. }
        )
    }

    fn spotify_status(&self, status: u32) -> Outcome<()> {
        match (self, status) {
            (Self::SpotifyState(_), 204) => {
                Err("Start playback on a Spotify device, then refresh.")
            }
            (Self::SpotifyState(_), 403) => {
                Err("Spotify declined playback access. Check your account permissions.")
            }
            (Self::SpotifyControl { .. }, 200 | 400) => {
                Err("Spotify did not accept that playback mode.")
            }
            (Self::SpotifyPlay { .. } | Self::SpotifyControl { .. }, 204) => Ok(()),
            (Self::SpotifyPlay { .. }, 200 | 400) => Err("Spotify could not play this selection."),
            (Self::SpotifyPlay { .. } | Self::SpotifyControl { .. }, 403) => {
                Err("Playback blocked. Check Premium and device access.")
            }
            (Self::SpotifyPlay { .. } | Self::SpotifyControl { .. }, 404) => {
                Err("Start music on a Spotify device, then try again.")
            }
            (Self::SpotifyItems { .. }, 403 | 404) => {
                Err("Songs unavailable here. Open the playlist in Spotify.")
            }
            (Self::SpotifyItems { .. }, 400) => {
                Err("Spotify rejected the playlist. Refresh and try again.")
            }
            _ => spotify_status(status),
        }
    }

    pub fn send(self, deadline: Instant, cancel: &AtomicBool) -> Outcome<Vec<u8>> {
        let check = || {
            if cancel.load(Ordering::Acquire) {
                Err("Request cancelled.")
            } else if Instant::now() >= deadline {
                Err(TIMEOUT)
            } else {
                Ok(())
            }
        };
        check()?;
        if self.spotify_api()
            && SPOTIFY_RETRY
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some_and(|until| Instant::now() < until)
        {
            return Err(SPOTIFY_LIMIT);
        }
        let form_post = |host, path: &str, form: &'a str| {
            (
                host,
                w!("POST"),
                HSTRING::from(path),
                "Content-Type: application/x-www-form-urlencoded\r\n".to_owned(),
                Some(form.as_bytes()),
                64 * 1024,
            )
        };
        let gmail = |token: &str, resource: &str, limit| {
            (
                w!("gmail.googleapis.com"),
                w!("GET"),
                HSTRING::from(format!("/gmail/v1/users/me/{resource}")),
                format!("Authorization: Bearer {token}\r\n"),
                None,
                limit,
            )
        };
        let (host, verb, path, headers, body, limit) = match self {
            Self::GoogleToken(form) => form_post(w!("oauth2.googleapis.com"), "/token", form),
            Self::GmailUnread(token) => gmail(token, "labels/INBOX?fields=messagesUnread", 4096),
            Self::GmailProfile(token) => gmail(token, "profile?fields=historyId", 4096),
            Self::GmailHistory { token, start, page } => {
                gmail(token, &history_path(start, page)?, 128 * 1024)
            }
            Self::SpotifyToken(form) => form_post(w!("accounts.spotify.com"), "/api/token", form),
            Self::DiscordToken(form) => form_post(w!("discord.com"), "/api/v10/oauth2/token", form),
            Self::DiscordProfile(token) => (
                w!("discord.com"),
                w!("GET"),
                HSTRING::from("/api/v10/users/@me"),
                format!("Authorization: Bearer {token}\r\n"),
                None,
                32 * 1024,
            ),
            Self::DiscordBanner { id, hash } => (
                w!("cdn.discordapp.com"),
                w!("GET"),
                HSTRING::from(format!("/banners/{id}/{hash}.png?size=512")),
                String::new(),
                None,
                384 * 1024,
            ),
            Self::DiscordDefaultAvatar(index) => (
                w!("cdn.discordapp.com"),
                w!("GET"),
                HSTRING::from(format!("/embed/avatars/{index}.png")),
                String::new(),
                None,
                96 * 1024,
            ),
            Self::DiscordAvatar { id, hash } => (
                w!("cdn.discordapp.com"),
                w!("GET"),
                HSTRING::from(format!("/avatars/{id}/{hash}.png?size=64")),
                String::new(),
                None,
                64 * 1024,
            ),
            Self::SpotifyPlaylists {
                token,
                offset,
                limit,
            } => (
                w!("api.spotify.com"),
                w!("GET"),
                HSTRING::from(format!("/v1/me/playlists?limit={limit}&offset={offset}")),
                format!("Authorization: Bearer {token}\r\n"),
                None,
                1024 * 1024,
            ),
            Self::SpotifyItems {
                token,
                id,
                offset,
                limit,
            } => (
                w!("api.spotify.com"),
                w!("GET"),
                HSTRING::from(format!(
                    "/v1/playlists/{id}/items?limit={limit}&offset={offset}\
                    &fields=offset,total,items(is_local,item(id,type,name,is_local,is_playable,artists(name)))"
                )),
                format!("Authorization: Bearer {token}\r\n"),
                None,
                1024 * 1024,
            ),
            Self::SpotifyPlay { token, body } => (
                w!("api.spotify.com"),
                w!("PUT"),
                HSTRING::from("/v1/me/player/play"),
                format!("Authorization: Bearer {token}\r\nContent-Type: application/json\r\n"),
                Some(body.as_bytes()),
                0,
            ),
            Self::SpotifyState(token) => (
                w!("api.spotify.com"),
                w!("GET"),
                HSTRING::from("/v1/me/player"),
                format!("Authorization: Bearer {token}\r\n"),
                None,
                128 * 1024,
            ),
            Self::SpotifyControl { token, change } => (
                w!("api.spotify.com"),
                w!("PUT"),
                HSTRING::from(change.path()),
                format!("Authorization: Bearer {token}\r\n"),
                None,
                0,
            ),
        };
        let headers: Vec<u16> = headers.encode_utf16().collect();
        let length = body.map_or(0, |bytes| bytes.len() as u32);
        let payload = body.map(|bytes| bytes.as_ptr().cast());
        let none = PCWSTR::null();
        // SAFETY: Synchronous WinHTTP handles stay on this worker. Hosts and verbs are
        // static and the path, headers and optional body outlive response processing.
        let (_session, _connection, request) = unsafe {
            let session = Handle::new(WinHttpOpen(
                w!("Glass/0.1"),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                none,
                none,
                0,
            ))?;
            WinHttpSetTimeouts(session.0, 3000, 4000, 4000, 5000).map_err(|_| NETWORK)?;
            session.option(WINHTTP_OPTION_CONNECT_RETRIES, 1)?;
            session.option(
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
            )?;
            let connection = Handle::new(WinHttpConnect(session.0, host, 443, 0))?;
            let request = Handle::new(WinHttpOpenRequest(
                connection.0,
                verb,
                &path,
                none,
                none,
                null(),
                WINHTTP_FLAG_SECURE,
            ))?;
            request.option(
                WINHTTP_OPTION_REDIRECT_POLICY,
                WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
            )?;
            request.option(
                WINHTTP_OPTION_DISABLE_FEATURE,
                WINHTTP_DISABLE_REDIRECTS
                    | WINHTTP_DISABLE_COOKIES
                    | WINHTTP_DISABLE_AUTHENTICATION,
            )?;
            request.option(WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE, 32 * 1024)?;
            check()?;
            WinHttpSendRequest(
                request.0,
                (!headers.is_empty()).then_some(headers.as_slice()),
                payload,
                length,
                length,
                0,
            )
            .map_err(|_| NETWORK)?;
            check()?;
            WinHttpReceiveResponse(request.0, null_mut()).map_err(|_| NETWORK)?;
            (session, connection, request)
        };
        let status = request
            .header_number(WINHTTP_QUERY_STATUS_CODE)
            .ok_or(NETWORK)?;
        if self.spotify_api() && status == 429 {
            // Pause both quota and rate-limit errors. Never replay playback requests.
            let seconds = request
                .header_number(WINHTTP_QUERY_RETRY_AFTER)
                .unwrap_or(60)
                .max(1);
            *SPOTIFY_RETRY.lock().unwrap_or_else(|e| e.into_inner()) =
                Instant::now().checked_add(Duration::from_secs(seconds.into()));
            return Err(SPOTIFY_LIMIT);
        }
        let token_error =
            matches!(self, Self::SpotifyToken(_) | Self::GoogleToken(_)) && status == 400;
        match self {
            _ if token_error => {}
            Self::GoogleToken(_) if status == 401 => {
                return Err("Check the Google Desktop app client ID.");
            }
            Self::GmailHistory { .. } if status == 404 => return Err(GMAIL_HISTORY_GAP),
            Self::GoogleToken(_)
            | Self::GmailUnread(_)
            | Self::GmailProfile(_)
            | Self::GmailHistory { .. } => google_status(status)?,
            Self::SpotifyToken(_) => spotify_status(status)?,
            _ if self.spotify_api() => self.spotify_status(status)?,
            _ if status == 429 => return Err(DISCORD_LIMIT),
            _ if status == 408 || (500..=599).contains(&status) => return Err(NETWORK),
            _ if status != 200 => return Err(DISCORD_REJECTED),
            _ => {}
        }
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            check()?;
            let mut count = 0;
            // SAFETY: Synchronous reads are bounded by the supplied writable slice.
            unsafe {
                WinHttpReadData(
                    request.0,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut count,
                )
            }
            .map_err(|_| NETWORK)?;
            if count == 0 {
                break;
            }
            if bytes.len() + count as usize > limit {
                if matches!(self, Self::GmailHistory { .. }) {
                    return Err(GMAIL_HISTORY_GAP);
                }
                return Err("Response too large.");
            }
            bytes.extend_from_slice(&buffer[..count as usize]);
        }
        check()?;
        if token_error {
            if matches!(self, Self::GoogleToken(_)) {
                return Err(google_grant_error(&bytes));
            }
            return Err(spotify_grant_error(&bytes));
        }
        Ok(bytes)
    }
}

fn history_path(start: u64, page: Option<&str>) -> Outcome<String> {
    use std::fmt::Write;

    let mut path = format!(
        "history?startHistoryId={start}&labelId=INBOX&historyTypes=messageAdded&maxResults=100\
        &fields=historyId%2CnextPageToken%2Chistory%28id%2CmessagesAdded%28message%28id%2ClabelIds%29%29%29"
    );
    if let Some(token) = page {
        if !(1..=1024).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("Unexpected Gmail page token.");
        }
        path.push_str("&pageToken=");
        for b in token.bytes() {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                path.push(char::from(b));
            } else {
                write!(&mut path, "%{b:02X}").expect("writing to String");
            }
        }
    }
    Ok(path)
}

fn google_grant_error(bytes: &[u8]) -> &'static str {
    let body = serde_json::from_slice::<Value>(bytes).unwrap_or_default();
    match body["error"].as_str() {
        Some("invalid_grant") => GMAIL_REVOKED,
        Some("invalid_client" | "invalid_request") => {
            "Google rejected this Desktop client. Check its configuration."
        }
        _ => "Google did not approve Gmail access.",
    }
}

fn google_status(status: u32) -> Outcome<()> {
    match status {
        200 => Ok(()),
        401 => Err(GMAIL_REVOKED),
        403 => Err(GMAIL_ACCESS),
        408 | 500..=599 => Err(NETWORK),
        429 => Err(GMAIL_LIMIT),
        _ => Err("Gmail request failed. Check the connection."),
    }
}

fn spotify_grant_error(bytes: &[u8]) -> &'static str {
    if serde_json::from_slice::<Value>(bytes).is_ok_and(|body| body["error"] == "invalid_grant") {
        SPOTIFY_REVOKED
    } else {
        "Spotify rejected the request. Check the client ID and redirect URI."
    }
}

fn spotify_status(status: u32) -> Outcome<()> {
    match status {
        200 => Ok(()),
        300..=399 => Err("Blocked a Spotify redirect."),
        400 => Err("Spotify rejected the request. Check the client ID and redirect URI."),
        401 => Err(SPOTIFY_SIGN_IN),
        403 => Err("This Spotify account lacks playlist access."),
        408 | 500..=599 => Err(NETWORK),
        429 => Err(SPOTIFY_LIMIT),
        _ => Err("Spotify request failed. Try again later."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_only_requests_inbox_additions_and_escapes_the_opaque_page_token() {
        let path = history_path(39, None).unwrap();
        assert!(
            path.starts_with("history?startHistoryId=39&labelId=INBOX&historyTypes=messageAdded&")
        );
        assert!(path.ends_with("historyId%2CnextPageToken%2Chistory%28id%2CmessagesAdded%28message%28id%2ClabelIds%29%29%29"));
        let next = history_path(39, Some("abc+=&fields=*")).unwrap();
        assert_eq!(next, format!("{path}&pageToken=abc%2B%3D%26fields%3D%2A"));
        for bad in ["", "a\nb", &"a".repeat(1025)] {
            assert!(history_path(39, Some(bad)).is_err());
        }
    }

    #[test]
    fn google_rejects_redirects_and_keeps_provider_error_text_private() {
        assert!(google_status(200).is_ok());
        for status in [204, 301, 302, 303, 307, 308] {
            assert!(google_status(status).is_err());
        }
        assert_eq!(google_status(403), Err(GMAIL_ACCESS));
        assert_eq!(google_status(429), Err(GMAIL_LIMIT));
        assert_eq!(
            google_grant_error(br#"{"error":"invalid_grant"}"#),
            GMAIL_REVOKED
        );
        let message =
            google_grant_error(br#"{"error":"invalid_client","error_description":"private"}"#);
        assert_ne!(message, GMAIL_REVOKED);
        assert!(!message.contains("private"));
    }

    #[test]
    fn only_an_explicit_invalid_grant_clears_the_saved_session() {
        assert_eq!(
            spotify_grant_error(br#"{"error":"invalid_grant"}"#),
            SPOTIFY_REVOKED
        );
        for input in ["", "invalid_grant", r#"{"error":"invalid_client"}"#] {
            assert_ne!(spotify_grant_error(input.as_bytes()), SPOTIFY_REVOKED);
        }
        assert_eq!(spotify_status(429), Err(SPOTIFY_LIMIT));
        assert_eq!(spotify_status(503), Err(NETWORK));
    }

    #[test]
    fn only_success_can_supply_playlist_or_token_data() {
        assert!(spotify_status(200).is_ok());
        for status in [204, 301, 302, 303, 307, 308, 401, 403, 429, 500] {
            assert!(spotify_status(status).is_err());
        }
    }

    #[test]
    fn playback_needs_no_content_and_has_its_own_device_errors() {
        let play = Endpoint::SpotifyPlay {
            token: "",
            body: "",
        };
        let songs = Endpoint::SpotifyItems {
            token: "",
            id: "",
            offset: 0,
            limit: 100,
        };
        assert!(play.spotify_status(204).is_ok());
        assert!(play.spotify_status(200).is_err());
        assert!(songs.spotify_status(204).is_err());
        assert!(songs.spotify_status(200).is_ok());
        assert!(play.spotify_status(404).unwrap_err().contains("device"));
        assert!(play.spotify_status(403).unwrap_err().contains("Premium"));
        assert!(songs.spotify_status(404).unwrap_err().contains("playlist"));
        let state = Endpoint::SpotifyState("");
        let change = Endpoint::SpotifyControl {
            token: "",
            change: crate::spotify::PlaybackChange::Shuffle(true),
        };
        assert!(state.spotify_status(200).is_ok());
        assert!(state.spotify_status(204).unwrap_err().contains("device"));
        assert!(
            state
                .spotify_status(403)
                .unwrap_err()
                .contains("permissions")
        );
        assert!(change.spotify_status(204).is_ok());
        assert!(change.spotify_status(200).is_err());
        assert!(change.spotify_status(400).is_err());
        assert!(change.spotify_status(403).unwrap_err().contains("Premium"));
        assert!(change.spotify_status(404).unwrap_err().contains("device"));
        for endpoint in [play, songs, state, change] {
            assert_eq!(endpoint.spotify_status(401), Err(SPOTIFY_SIGN_IN));
            assert_eq!(endpoint.spotify_status(429), Err(SPOTIFY_LIMIT));
            assert!(endpoint.spotify_status(307).is_err());
        }
    }
}
