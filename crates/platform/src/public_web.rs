//! User-initiated publisher reads. Parsing never resolves or contacts a host.

mod https;
pub use https::check_destination;

use std::{fmt::Write, sync::atomic::AtomicBool, time::Duration};
use windows::{
    Win32::{
        System::Com::{
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{HSTRING, PCWSTR, w},
};

const HTTPS: &str = "https://";
const MAX_URL: usize = 2048;

pub(crate) const GMAIL_INBOX: &str = "https://mail.google.com/";
pub(crate) const GOOGLE_CLIENTS: &str = "https://console.cloud.google.com/auth/clients";

fn account_link(url: &str) -> bool {
    matches!(url, GMAIL_INBOX | GOOGLE_CLIENTS)
        || (url
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'"' | b'\\'))
            && (url.starts_with("https://accounts.spotify.com/authorize?")
                || url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?")))
}

/// Only explicit account actions use these fixed destinations. No server or
/// plugin supplies a link, browser arguments, or a working directory.
pub(crate) fn open_account_link(url: &str) -> bool {
    account_link(url) && open_browser(url)
}

pub fn open_author_profile(profile: &str) -> bool {
    let url = match profile {
        "github" => "https://github.com/deklol",
        "website" => "https://dek.cx/",
        "twitter" => "https://x.com/digitalm1nd",
        _ => return false,
    };
    open_browser(url)
}

fn open_browser(url: &str) -> bool {
    // SAFETY: The validated HTTPS string lives through the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    result.0 as isize > 32
}

#[test]
fn account_actions_only_open_fixed_browser_targets() {
    for url in [
        GMAIL_INBOX,
        GOOGLE_CLIENTS,
        "https://accounts.google.com/o/oauth2/v2/auth?client_id=abc",
        "https://accounts.spotify.com/authorize?client_id=abc",
    ] {
        assert!(account_link(url));
    }
    for url in [
        "https://mail.google.com/other",
        "https://mail.google.com.example/",
        "https://accounts.google.com/o/oauth2/v2/auth?bad\r\n",
        "http://mail.google.com/",
    ] {
        assert!(!account_link(url));
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublicUrl {
    value: String,
    host_end: usize,
}

impl PublicUrl {
    pub fn parse(input: &str) -> Option<Self> {
        let (scheme, rest) = checked(input)?.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        let (authority, tail) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
        let host = authority
            .strip_suffix(":443")
            .unwrap_or(authority)
            .to_ascii_lowercase();
        if !public_host(&host) {
            return None;
        }
        let mut value = format!("{HTTPS}{host}");
        let host_end = value.len();
        let tail = tail.replace("&amp;", "&");
        let (path, extra) = tail.split_at(tail.find(['?', '#']).unwrap_or(tail.len()));
        if extra.split(['?', '#', '&', ';']).any(credential) {
            return None;
        }
        let path = normal_path(path)?;
        encode(&mut value, &path)?;
        encode(&mut value, extra)?;
        (value.len() <= MAX_URL).then_some(Self { value, host_end })
    }

    pub fn resolve(&self, input: &str) -> Option<Self> {
        let link = checked(input)?;
        if link.starts_with("//") {
            return Self::parse(&format!("https:{link}"));
        }
        if link.split(['/', '?', '#']).next()?.contains(':') {
            return Self::parse(link);
        }
        let base = self.as_str().split('#').next()?;
        let path = base.split('?').next()?;
        let prefix = if link.starts_with('#') {
            base
        } else if link.starts_with('?') {
            path
        } else if link.starts_with('/') {
            &path[..self.host_end]
        } else {
            &path[..=path.rfind('/')?]
        };
        Self::parse(&format!("{prefix}{link}"))
    }

    pub fn as_str(&self) -> &str {
        &self.value
    }

    pub fn host(&self) -> &str {
        &self.value[HTTPS.len()..self.host_end]
    }

    fn resource(&self) -> &str {
        let tail = &self.value[self.host_end..];
        tail.split_once('#').map_or(tail, |(path, _)| path)
    }

    /// Only for an explicit Read article action, off the UI thread. The caller
    /// enforces publisher restrictions. The browser owns all later navigation.
    pub fn open(&self) -> Result<(), String> {
        check_destination(self, &AtomicBool::new(false))?;
        let destination = HSTRING::from(self.as_str());
        // SAFETY: Balance this worker's COM initialisation. The checked URI
        // lives through the call. No command string, arguments or directory.
        let result = unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
                .ok()
                .map_err(|_| "The browser could not be started.")?;
            let opened = ShellExecuteW(
                None,
                w!("open"),
                &destination,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            CoUninitialize();
            opened
        };
        if result.0 as isize <= 32 {
            return Err("Windows could not open the article.".into());
        }
        Ok(())
    }
}

fn checked(input: &str) -> Option<&str> {
    if input.len() > MAX_URL || input.chars().any(char::is_control) {
        return None;
    }
    let text = input.trim();
    (!text.is_empty() && !text.contains(['\\', '"', '<', '>', '|', '^', '\u{60}'])).then_some(text)
}

fn public_host(host: &str) -> bool {
    let Some((_, suffix)) = host.rsplit_once('.') else {
        return false;
    };
    host.len() <= 253
        && suffix.len() >= 2
        && suffix.bytes().all(|b| b.is_ascii_alphabetic())
        && !matches!(
            suffix,
            "local"
                | "lan"
                | "internal"
                | "localhost"
                | "home"
                | "test"
                | "invalid"
                | "localdomain"
                | "corp"
                | "onion"
                | "arpa"
                | "alt"
        )
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn percent(bytes: &[u8]) -> Option<u8> {
    let digit = |b: &u8| char::from(*b).to_digit(16).map(|n| n as u8);
    Some(digit(bytes.get(1)?)? * 16 + digit(bytes.get(2)?)?)
}

// Reject familiar credential fields before an address is offered to a browser,
// publisher or relay. An arbitrary private token cannot be detected by syntax.
fn credential(pair: &str) -> bool {
    let Some((key, _)) = pair.split_once('=') else {
        return false;
    };
    let mut bytes = key.as_bytes();
    let mut name = String::new();
    while let Some(&b) = bytes.first() {
        let byte = if b == b'%' {
            let Some(decoded) = percent(bytes) else {
                return true;
            };
            bytes = &bytes[3..];
            decoded
        } else {
            bytes = &bytes[1..];
            b
        };
        if byte.is_ascii_alphanumeric() {
            name.push(char::from(byte.to_ascii_lowercase()));
        }
    }
    matches!(
        name.as_str(),
        "token"
            | "accesstoken"
            | "refreshtoken"
            | "apikey"
            | "key"
            | "password"
            | "passwd"
            | "secret"
            | "clientsecret"
            | "authorization"
            | "auth"
            | "sessionid"
            | "session"
            | "signature"
            | "sig"
    )
}

fn normal_path(path: &str) -> Option<String> {
    let mut parts = Vec::new();
    let mut segments = path.strip_prefix('/').unwrap_or(path).split('/').peekable();
    while let Some(segment) = segments.next() {
        let dots = segment.replace("%2e", ".").replace("%2E", ".");
        match dots.as_str() {
            ".." => {
                parts.pop();
            }
            "." => {}
            _ => {
                parts.push(segment);
                continue;
            }
        }
        if segments.peek().is_none() {
            parts.push("");
        }
    }
    let path = format!("/{}", parts.join("/"));
    (!path.starts_with("//")).then_some(path)
}

fn encode(out: &mut String, text: &str) -> Option<()> {
    for (i, byte) in text.bytes().enumerate() {
        if byte == b'%' {
            let escape = percent(&text.as_bytes()[i..])?;
            if escape.is_ascii_control() || matches!(escape, b'\\' | b'"') {
                return None;
            }
        }
        if byte.is_ascii_graphic() {
            out.push(char::from(byte));
        } else {
            write!(out, "%{byte:02X}").ok()?;
        }
    }
    Some(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Feed,
    Article,
    Image,
    Data,
}

impl Kind {
    fn limit(self) -> usize {
        match self {
            Self::Feed | Self::Data => 3_000_000,
            Self::Article => 1_600_000,
            Self::Image => 480_000,
        }
    }

    fn timeout(self) -> Duration {
        Duration::from_secs(if self == Self::Data { 12 } else { 9 })
    }
}

/// Fetch one checked resource. No requests occur on parse or restoration.
pub fn get(url: &PublicUrl, kind: Kind, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    https::get(url, kind, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_and_relative_links_share_one_authority_check() {
        let base = PublicUrl::parse(" HTTPS://News.Example.org:443/a/b/feed.xml?x#old ").unwrap();
        assert_eq!(base.host(), "news.example.org");
        assert_eq!(base.resource(), "/a/b/feed.xml?x");
        for (input, expected) in [
            (
                ".././story?q=a&amp;b=c",
                "https://news.example.org/a/story?q=a&b=c",
            ),
            ("../../../../root", "https://news.example.org/root"),
            ("/a/%2E./b", "https://news.example.org/b"),
            ("?page=1", "https://news.example.org/a/b/feed.xml?page=1"),
            ("#read", "https://news.example.org/a/b/feed.xml?x#read"),
            (
                "//cdn.example.org/é a",
                "https://cdn.example.org/%C3%A9%20a",
            ),
        ] {
            assert_eq!(base.resolve(input).unwrap().as_str(), expected);
        }
        for bad in [
            "",
            "http://news.example.org/",
            "data:text/html,hi",
            "file:///a",
            "//host.local/x",
            "//a:b@news.example.org",
            "///local",
            "x\\y",
            "%0D%0A",
        ] {
            assert!(base.resolve(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn ambiguous_hosts_credentials_and_command_syntax_are_refused() {
        for bad in [
            "localhost",
            "a.LOCAL",
            "x.home.arpa",
            "b.lan",
            "c.internal",
            "d.test",
            "x.localhost",
            "e.invalid",
            "f.home",
            "g.c",
            "a..org",
            "a.org.",
            "a.-bb.org",
            "x.org:80",
            "x.org:443:443",
            "@x.org",
            "user:x@x.org",
            "x%2eorg",
            "[::1]",
            "127.1",
            "0x7f000001",
            "2130706433",
            "a.org\\@b.org",
            "a.org/\0",
            "a.org/\n",
            "a.org/%",
            "a.org/%22",
            "a.org/\" x",
            "a.org/?API_key=123",
            "a.org/#%74oken=123",
            "a.org/?a=1&amp;access-token=X",
        ] {
            assert!(
                PublicUrl::parse(&format!("https://{bad}")).is_none(),
                "{bad}"
            );
        }
        let root = "https://example.org/";
        let max = format!("{root}{}", "x".repeat(MAX_URL - root.len()));
        assert!(PublicUrl::parse(&max).is_some());
        assert!(PublicUrl::parse(&(max + "x")).is_none());
    }
}
