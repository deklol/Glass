//! Bounded WinHTTP for the fixed native OAuth endpoints. No automatic redirects or cookies.
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::Value;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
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
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Every non-null WinHTTP handle has one owner. Child handles drop first.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub(crate) enum Endpoint<'a> {
    SpotifyToken(&'a str),
    SpotifyPlaylists {
        token: &'a str,
        offset: usize,
        limit: usize,
    },
    DiscordToken(&'a str),
    DiscordAvatar {
        id: &'a str,
        hash: &'a str,
    },
}

impl<'a> Endpoint<'a> {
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
        let (host, verb, path, headers, body, limit) = match self {
            Self::SpotifyToken(form) => form_post(w!("accounts.spotify.com"), "/api/token", form),
            Self::DiscordToken(form) => form_post(w!("discord.com"), "/api/v10/oauth2/token", form),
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
        let mut status = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: Numeric query writes one DWORD into the caller's live status slot.
        unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                none,
                Some((&raw mut status).cast()),
                &mut size,
                null_mut(),
            )
        }
        .map_err(|_| NETWORK)?;
        let token_error = matches!(self, Self::SpotifyToken(_)) && status == 400;
        match self {
            _ if token_error => {}
            Self::SpotifyToken(_) | Self::SpotifyPlaylists { .. } => spotify_status(status)?,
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
                return Err("Response too large.");
            }
            bytes.extend_from_slice(&buffer[..count as usize]);
        }
        check()?;
        if token_error {
            return Err(spotify_grant_error(&bytes));
        }
        Ok(bytes)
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
        401 => Err("Spotify rejected the sign-in. Connect again."),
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
}
