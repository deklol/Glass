//! Short-lived desktop OAuth redirects. Each transaction binds one IPv4 loopback
//! listener and verifies its exact host, port, path and unpredictable state.
use super::{Outcome, random_token};
use std::{
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const DENIED: &str = "Sign-in was not approved.";

struct Expected {
    path: &'static str,
    host: String,
    state: String,
}

pub(crate) struct Loopback {
    listener: TcpListener,
    expected: Expected,
}

impl Loopback {
    pub(crate) fn bind(port: u16, path: &'static str, unavailable: &'static str) -> Outcome<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|_| unavailable)?;
        listener.set_nonblocking(true).map_err(|_| unavailable)?;
        let host = listener.local_addr().map_err(|_| unavailable)?.to_string();
        Ok(Self {
            listener,
            expected: Expected {
                path,
                host,
                state: random_token()?,
            },
        })
    }

    pub(crate) fn state(&self) -> &str {
        &self.expected.state
    }

    pub(crate) fn redirect(&self) -> String {
        format!("http://{}{}", self.expected.host, self.expected.path)
            .replace(':', "%3A")
            .replace('/', "%2F")
    }

    pub(crate) fn wait(self, cancel: &AtomicBool) -> Outcome<String> {
        let deadline = Instant::now() + Duration::from_secs(120);
        while Instant::now() < deadline && !cancel.load(Ordering::Acquire) {
            match self.listener.accept() {
                Ok((mut socket, peer)) if peer.ip() == Ipv4Addr::LOCALHOST => {
                    if let Some(result) = self.receive(&mut socket, cancel, deadline) {
                        return result;
                    }
                }
                Ok(_) => continue,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    thread::park_timeout(Duration::from_millis(75))
                }
                Err(_) => return Err("The sign-in listener stopped."),
            }
        }
        Err("Sign-in timed out. Connect again.")
    }

    fn receive(
        &self,
        socket: &mut TcpStream,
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
        let result = self
            .expected
            .callback(std::str::from_utf8(&buffer[..used]).ok()?)?;
        // Closing the tab cannot invalidate an already received, state-checked callback.
        let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\nReturn to Glass to check your sign-in.");
        Some(result.map(str::to_owned))
    }
}

impl Expected {
    fn callback<'a>(&self, request: &'a str) -> Option<Outcome<&'a str>> {
        let mut lines = request.trim_end_matches("\r\n").split("\r\n");
        let query = lines
            .next()?
            .strip_prefix("GET ")?
            .strip_prefix(self.path)?
            .strip_prefix('?')?
            .strip_suffix(" HTTP/1.1")?;
        let mut host = None;
        for header in lines {
            let (key, value) = header.split_once(':')?;
            if key.eq_ignore_ascii_case("host") && host.replace(value.trim()).is_some() {
                return None;
            }
        }
        if host? != self.host {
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
        if state? != self.state {
            return None;
        }
        match (code, error) {
            (Some(value), None) if valid_form_code(value) => Some(Ok(value)),
            (None, Some(_)) => Some(Err(DENIED)),
            _ => None,
        }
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
    fn callback_is_bound_to_the_loopback_path_host_and_transaction() {
        let local = Expected {
            path: "/callback",
            host: "127.0.0.1:43817".into(),
            state: "abc".into(),
        };
        let request =
            "GET /callback?state=abc&code=a%2Bb HTTP/1.1\r\nHost: 127.0.0.1:43817\r\n\r\n";
        assert_eq!(local.callback(request), Some(Ok("a%2Bb")));
        assert_eq!(
            local.callback(&request.replace("state=abc", "state=other")),
            None
        );
        for (from, to) in [
            ("callback", "callback/"),
            ("127.0.0.1", "localhost"),
            ("abc", "abc&state=abc"),
            ("code=", "error=x&code="),
            ("code=", "code=x&code="),
            ("%2B", "%XX"),
        ] {
            assert_eq!(local.callback(&request.replace(from, to)), None);
        }
        assert_eq!(
            local.callback(&request.replace("code=", "error=")),
            Some(Err(DENIED))
        );
    }

    #[test]
    fn google_root_redirect_matches_only_the_allocated_port_and_path() {
        let local = Expected {
            path: "/",
            host: "127.0.0.1:53609".into(),
            state: "session".into(),
        };
        let request = "GET /?state=session&code=4%2F0safe&scope=gmail.labels&prompt=consent HTTP/1.1\r\nHost: 127.0.0.1:53609\r\n\r\n";
        assert_eq!(local.callback(request), Some(Ok("4%2F0safe")));
        for (from, to) in [
            ("53609", "43817"),
            ("/?", "/callback?"),
            ("4%2F0safe", "broken%"),
        ] {
            assert!(local.callback(&request.replace(from, to)).is_none());
        }
    }
}
