use super::{Outcome, http};
use crate::service_web::{Proof, random_token};
use std::{
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    core::{HSTRING, PCWSTR, w},
};

const REDIRECT: &str = "http%3A%2F%2F127.0.0.1%3A43817%2Fcallback";
const DENIED: &str = "Spotify did not authorise this request.";
const LOOPBACK: &str = "Cannot receive Spotify sign-in on 127.0.0.1:43817.";

pub(super) struct SignInUrl(String);

fn scopes(playback: bool) -> &'static str {
    if playback {
        "playlist-read-private%20playlist-read-collaborative%20user-modify-playback-state"
    } else {
        "playlist-read-private%20playlist-read-collaborative"
    }
}

pub(super) struct Login {
    listener: TcpListener,
    client: String,
    proof: Proof,
    state: String,
}

impl Login {
    pub(super) fn new(client: &str) -> Outcome<Self> {
        if !super::valid_client_id(client) {
            return Err("Enter the 32-character Spotify client ID.");
        }
        let proof = Proof::new()?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 43817)).map_err(|_| LOOPBACK)?;
        listener.set_nonblocking(true).map_err(|_| LOOPBACK)?;
        Ok(Self {
            listener,
            client: client.to_owned(),
            proof,
            state: random_token()?,
        })
    }

    pub(super) fn url(&self, playback: bool) -> SignInUrl {
        SignInUrl(format!(
            "https://accounts.spotify.com/authorize?client_id={}&response_type=code\
             &redirect_uri={REDIRECT}&scope={}\
             &state={}&code_challenge_method=S256&code_challenge={}",
            self.client,
            scopes(playback),
            self.state,
            self.proof.challenge,
        ))
    }

    pub(super) fn authorize(self, cancel: &AtomicBool) -> Outcome<serde_json::Value> {
        let code = wait(self.listener, &self.state, cancel)?;
        let form = format!(
            "grant_type=authorization_code&client_id={}&redirect_uri={REDIRECT}&code={code}&code_verifier={}",
            self.client, self.proof.verifier,
        );
        http::exchange(&form, cancel)
    }
}

pub(super) fn open(url: &SignInUrl) -> Outcome<()> {
    // SAFETY: Only Login::url supplies this fixed HTTPS target. Strings live through the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url.0.as_str()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err("Could not open the Spotify sign-in page.")
    }
}

fn wait(listener: TcpListener, state: &str, cancel: &AtomicBool) -> Outcome<String> {
    let deadline = Instant::now() + Duration::from_secs(120);
    while Instant::now() < deadline && !cancel.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((mut socket, peer)) if peer.ip() == Ipv4Addr::LOCALHOST => {
                if let Some(result) = receive(&mut socket, state, cancel, deadline) {
                    return result;
                }
            }
            Ok(_) => continue,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                thread::park_timeout(Duration::from_millis(75))
            }
            Err(_) => return Err(LOOPBACK),
        }
    }
    Err("Spotify sign-in timed out. Connect again.")
}

fn receive(
    socket: &mut TcpStream,
    state: &str,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Option<Outcome<String>> {
    socket.set_nonblocking(false).ok()?;
    socket
        .set_read_timeout(Some(Duration::from_millis(250)))
        .ok()?;
    socket
        .set_write_timeout(Some(Duration::from_millis(250)))
        .ok()?;
    let mut buffer = [0; 16384];
    let mut used = 0;
    let until = deadline.min(Instant::now() + Duration::from_secs(2));
    while !buffer[..used].ends_with(b"\r\n\r\n") {
        if cancel.load(Ordering::Acquire) || Instant::now() >= until {
            return None;
        }
        let read = socket.read(&mut buffer[used..]).ok()?;
        if read == 0 {
            return None;
        }
        used += read;
    }
    let result = callback(std::str::from_utf8(&buffer[..used]).ok()?, state)?;
    // Closing the tab cannot invalidate an already received, state-checked callback.
    let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\nReturn to Glass to check Spotify sign-in.");
    Some(result.map(str::to_owned))
}

fn callback<'a>(request: &'a str, expected: &str) -> Option<Outcome<&'a str>> {
    let mut lines = request.trim_end_matches("\r\n").split("\r\n");
    let query = lines
        .next()?
        .strip_prefix("GET /callback?")?
        .strip_suffix(" HTTP/1.1")?;
    let mut host = None;
    for header in lines {
        let (key, value) = header.split_once(':')?;
        if key.eq_ignore_ascii_case("host") && host.replace(value.trim()).is_some() {
            return None;
        }
    }
    if host? != "127.0.0.1:43817" {
        return None;
    }
    let (mut state, mut code, mut error) = (None, None, None);
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=')?;
        let field = match key {
            "state" => &mut state,
            "code" => &mut code,
            "error" => &mut error,
            _ => continue,
        };
        if field.replace(value).is_some() {
            return None;
        }
    }
    if state? != expected {
        return None;
    }
    match (code, error) {
        (Some(value), None) if valid_form_code(value) => Some(Ok(value)),
        (None, Some(_)) => Some(Err(DENIED)),
        _ => None,
    }
}

// Reuse the encoded form value without allowing extra fields or raw control characters.
fn valid_form_code(value: &str) -> bool {
    if value.is_empty() || value.len() > 4096 {
        return false;
    }
    let mut bytes = value.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            if !(0..2).all(|_| bytes.next().is_some_and(|c| c.is_ascii_hexdigit())) {
                return false;
            }
        } else if !b.is_ascii_alphanumeric() && !b"-._~+".contains(&b) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_adds_one_explicit_grant_to_private_and_collaborative_read_access() {
        assert_eq!(
            scopes(false),
            "playlist-read-private%20playlist-read-collaborative"
        );
        assert_eq!(
            scopes(true),
            format!("{}%20{}", scopes(false), super::super::PLAYBACK_SCOPE)
        );
    }

    #[test]
    fn callback_is_bound_to_the_loopback_path_host_and_transaction() {
        let request =
            "GET /callback?state=abc&code=a%2Bb HTTP/1.1\r\nHost: 127.0.0.1:43817\r\n\r\n";
        assert_eq!(callback(request, "abc"), Some(Ok("a%2Bb")));
        assert_eq!(callback(request, "other"), None);
        for (from, to) in [
            ("callback", "callback/"),
            ("127.0.0.1", "localhost"),
            ("abc", "abc&state=abc"),
            ("code=", "error=x&code="),
            ("code=", "code=x&code="),
            ("%2B", "%XX"),
        ] {
            assert_eq!(callback(&request.replace(from, to), "abc"), None);
        }
        assert_eq!(
            callback(&request.replace("code=", "error="), "abc"),
            Some(Err(DENIED))
        );
        assert_eq!(
            REDIRECT,
            super::super::REDIRECT_URI
                .replace(':', "%3A")
                .replace('/', "%2F")
        );
    }
}
