//! One direct, anonymous GET per isolated WinHTTP session. Pin the resolver
//! result, leaving the original hostname in place for TLS and HTTP.

use super::{Kind, MAX_URL, PublicUrl};
use std::{
    ffi::c_void,
    mem::size_of_val,
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    ptr::{from_ref, null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{RecvTimeoutError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::Networking::{
        WinHttp::*,
        WinSock::{AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6},
    },
    core::{HSTRING, PCWSTR, w},
};

type Result<T> = std::result::Result<T, &'static str>;
const CONNECTION: &str = "Could not reach the publisher securely.";
const BLOCKED: &str = "The publisher address is not a public destination.";
const TIMEOUT: &str = "The publisher did not respond in time.";
const CANCELLED: &str = "Request cancelled.";
const PIN: &str = "Windows could not verify the publisher's network destination.";

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !matches!(
            v4.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 168, ..]
                | [192, 0, 0 | 2, _]
                | [192, 88, 99, _]
                | [198, 18 | 19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
                | [168, 63, 129, 16]
        ),
        // Only global unicast. Exclude protocol assignments, documentation
        // and 6to4 tunnels, including encodings of otherwise blocked IPv4.
        IpAddr::V6(v6) => {
            let [first, second, ..] = v6.segments();
            (0x2000..=0x3fff).contains(&first)
                && !matches!(
                    (first, second),
                    (0x2001, 0..=0x01ff | 0x0db8) | (0x2002, _) | (0x3fff, 0..=0x0fff)
                )
        }
    }
}

fn destination(addresses: impl IntoIterator<Item = SocketAddr>) -> Result<IpAddr> {
    let mut selected: Option<IpAddr> = None;
    for (i, address) in addresses.into_iter().enumerate() {
        let ip = address.ip();
        if i >= 64
            || address.port() != 443
            || !public(ip)
            || matches!(address, SocketAddr::V6(v6) if v6.scope_id() != 0)
        {
            return Err(BLOCKED);
        }
        if selected.is_none_or(|old| old.is_ipv6() && ip.is_ipv4()) {
            selected = Some(ip);
        }
    }
    selected.ok_or(CONNECTION)
}

// Windows resolver and socket calls can outlive a timeout. Bound outstanding
// operations even across cancelled refreshes. Never close a borrowed handle
// or free an in-use buffer from a timeout callback on another thread.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
struct Permit;

impl Drop for Permit {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Budget {
    end: Instant,
    cancelled: AtomicBool,
}

impl Budget {
    fn remaining(&self) -> Result<Duration> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(CANCELLED);
        }
        self.end
            .checked_duration_since(Instant::now())
            .ok_or(TIMEOUT)
    }
}

fn checked<T: Send + 'static>(
    url: &PublicUrl,
    timeout: Duration,
    cancel: &AtomicBool,
    operation: impl FnOnce(&PublicUrl, IpAddr, &Budget) -> Result<T> + Send + 'static,
) -> Result<T> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED);
    }
    let previous = ACTIVE.fetch_add(1, Ordering::Relaxed);
    let permit = Permit;
    if previous >= 8 {
        return Err("Too many publisher requests are still pending.");
    }
    let budget = Arc::new(Budget {
        end: Instant::now() + timeout,
        cancelled: AtomicBool::new(false),
    });
    let active = budget.clone();
    let url = url.clone();
    let (sender, receiver) = sync_channel(1);
    thread::Builder::new()
        .name("Glass publisher".into())
        .spawn(move || {
            let _permit = permit;
            let run = || {
                active.remaining()?;
                // The final dot prevents expansion with a machine's DNS suffixes.
                let name = format!("{}.", url.host());
                let answers = (name.as_str(), 443)
                    .to_socket_addrs()
                    .map_err(|_| CONNECTION)?;
                let ip = destination(answers)?;
                active.remaining()?;
                operation(&url, ip, &active)
            };
            let _ = sender.send(run());
        })
        .map_err(|_| CONNECTION)?;
    loop {
        if cancel.load(Ordering::Acquire) {
            budget.cancelled.store(true, Ordering::Release);
        }
        let wait = budget.remaining()?.min(Duration::from_millis(50));
        match receiver.recv_timeout(wait) {
            Ok(result) => {
                budget.remaining()?;
                return if cancel.load(Ordering::Acquire) {
                    Err(CANCELLED)
                } else {
                    result
                };
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(CONNECTION),
        }
    }
}

pub fn check_destination(url: &PublicUrl, cancel: &AtomicBool) -> std::result::Result<(), String> {
    checked(url, Kind::Article.timeout(), cancel, |_, _, _| Ok(())).map_err(str::to_owned)
}

pub(super) fn get(
    url: &PublicUrl,
    kind: Kind,
    cancel: &AtomicBool,
) -> std::result::Result<Vec<u8>, String> {
    checked(url, kind.timeout(), cancel, move |url, ip, budget| {
        fetch(url, ip, kind.limit(), budget)
    })
    .map_err(str::to_owned)
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() {
            Err(CONNECTION)
        } else {
            Ok(Self(raw))
        }
    }

    fn option(&self, key: u32, value: u32) -> Result<()> {
        // SAFETY: All keys passed here copy a DWORD during the call.
        unsafe { WinHttpSetOption(Some(self.0), key, Some(&value.to_ne_bytes())) }
            .map_err(|_| CONNECTION)
    }

    fn pin(&self, ip: IpAddr) -> Result<()> {
        let name = match ip {
            IpAddr::V4(address) => address.to_string(),
            IpAddr::V6(address) => format!("[{address}]"),
        };
        let wide: Vec<_> = name
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_ne_bytes)
            .collect();
        // SAFETY: WinHTTP copies the NUL-terminated resolution override from
        // this live byte buffer. Never retry using an unpinned hostname.
        unsafe {
            WinHttpSetOption(
                Some(self.0),
                WINHTTP_OPTION_RESOLUTION_HOSTNAME,
                Some(&wide),
            )
        }
        .map_err(|_| PIN)
    }

    fn verify_peer(&self, expected: IpAddr) -> Result<()> {
        let mut size = size_of::<WINHTTP_CONNECTION_INFO>() as u32;
        let mut info = WINHTTP_CONNECTION_INFO {
            cbSize: size,
            ..Default::default()
        };
        // SAFETY: The option fills a local, sized structure. SOCKADDR_STORAGE
        // accommodates both layouts. Read the union matching the returned family.
        let peer = unsafe {
            WinHttpQueryOption(
                self.0,
                WINHTTP_OPTION_CONNECTION_INFO,
                Some((&raw mut info).cast()),
                &mut size,
            )
            .map_err(|_| PIN)?;
            if size as usize != size_of::<WINHTTP_CONNECTION_INFO>() {
                return Err(PIN);
            }
            let raw = from_ref(&info.RemoteAddress);
            match info.RemoteAddress.ss_family {
                AF_INET => {
                    let addr = &*raw.cast::<SOCKADDR_IN>();
                    (
                        IpAddr::from(addr.sin_addr.S_un.S_addr.to_ne_bytes()),
                        addr.sin_port,
                    )
                }
                AF_INET6 => {
                    let addr = &*raw.cast::<SOCKADDR_IN6>();
                    (
                        IpAddr::from(addr.sin6_addr.u.Byte).to_canonical(),
                        addr.sin6_port,
                    )
                }
                _ => return Err(PIN),
            }
        };
        if peer == (expected, 443_u16.to_be()) {
            Ok(())
        } else {
            Err(PIN)
        }
    }

    fn verify_url(&self, url: &PublicUrl) -> Result<()> {
        let mut text = [0u16; MAX_URL + 8];
        let mut bytes = size_of_val(&text) as u32;
        // SAFETY: The destination is writable UTF-16 storage, length in bytes.
        unsafe {
            WinHttpQueryOption(
                self.0,
                WINHTTP_OPTION_URL,
                Some(text.as_mut_ptr().cast()),
                &mut bytes,
            )
        }
        .map_err(|_| PIN)?;
        let end = text.iter().position(|&unit| unit == 0).ok_or(PIN)?;
        let actual = String::from_utf16(&text[..end]).map_err(|_| PIN)?;
        let actual = PublicUrl::parse(&actual).ok_or(PIN)?;
        if actual.host() == url.host() && actual.resource() == url.resource() {
            Ok(())
        } else {
            Err(PIN)
        }
    }

    fn status(&self) -> Result<u32> {
        let mut code = 0u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: The numeric query writes one DWORD, with no header name or index.
        unsafe {
            WinHttpQueryHeaders(
                self.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut code).cast()),
                &mut size,
                null_mut(),
            )
        }
        .map_err(|_| CONNECTION)?;
        Ok(code)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Each non-null handle has one owner on this worker. The
        // request, connection and session drop in reverse creation order.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn fetch(url: &PublicUrl, ip: IpAddr, limit: usize, budget: &Budget) -> Result<Vec<u8>> {
    let host = HSTRING::from(url.host());
    let path = HSTRING::from(url.resource());
    let none = PCWSTR::null();
    // SAFETY: All strings and owned synchronous handles remain live for
    // their consecutive calls. No request body, callback, proxy or referrer.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("Glass/0.1"),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            none,
            none,
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 2500, 3500, 3500, 4000).map_err(|_| CONNECTION)?;
        session.option(WINHTTP_OPTION_CONNECT_RETRIES, 1)?;
        session.option(WINHTTP_OPTION_DISABLE_GLOBAL_POOLING, 1)?;
        session.option(
            WINHTTP_OPTION_SECURE_PROTOCOLS,
            WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
        )?;
        let connection = Handle::new(WinHttpConnect(session.0, &host, 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &path,
            none,
            none,
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        request.pin(ip)?;
        request.option(
            WINHTTP_OPTION_AUTOLOGON_POLICY,
            WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
        )?;
        request.option(
            WINHTTP_OPTION_REDIRECT_POLICY,
            WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        )?;
        request.option(
            WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_AUTHENTICATION
                | WINHTTP_DISABLE_REDIRECTS
                | WINHTTP_DISABLE_KEEP_ALIVE,
        )?;
        request.option(WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE, 32 * 1024)?;
        budget.remaining()?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|_| CONNECTION)?;
        budget.remaining()?;
        WinHttpReceiveResponse(request.0, null_mut()).map_err(|_| CONNECTION)?;
        budget.remaining()?;
        accept(request.status()?)?;
        request.verify_peer(ip)?;
        request.verify_url(url)?;
        read_body(limit, |chunk| {
            budget.remaining()?;
            let mut count = 0;
            WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut count,
            )
            .map_err(|_| CONNECTION)?;
            Ok(count as usize)
        })
    }
}

fn accept(code: u32) -> Result<()> {
    match code {
        200 => Ok(()),
        300..=399 => Err("Publisher redirects are blocked. Use the final HTTPS address."),
        _ => Err("The publisher did not return a complete document."),
    }
}

fn read_body(limit: usize, mut read: impl FnMut(&mut [u8]) -> Result<usize>) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let size = buffer.len().min(limit - data.len() + 1);
        let count = read(&mut buffer[..size])?;
        if count == 0 {
            return if data.is_empty() {
                Err("The publisher returned no data.")
            } else {
                Ok(data)
            };
        }
        if count > size || count > limit - data.len() {
            return Err("The publisher response exceeds the size limit.");
        }
        data.extend_from_slice(&buffer[..count]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_answers_must_all_be_public_without_tunnel_or_loopback_aliases() {
        let good: SocketAddr = "93.184.216.34:443".parse().unwrap();
        let v6: SocketAddr = "[2606:2800:220:1:248:1893:25c8:1946]:443".parse().unwrap();
        assert_eq!(destination([v6, good]), Ok(good.ip()));
        assert_eq!(destination([v6]), Ok(v6.ip()));
        assert_eq!(destination([]), Err(CONNECTION));
        assert_eq!(destination([good; 65]), Err(BLOCKED));
        assert_eq!(destination([SocketAddr::new(good.ip(), 80)]), Err(BLOCKED));
        for literal in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.255.255",
            "127.0.0.1",
            "169.254.169.254",
            "172.31.0.1",
            "192.0.0.1",
            "192.0.2.1",
            "192.168.1.1",
            "198.19.1.1",
            "198.51.100.9",
            "203.0.113.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "64:ff9b::a00:1",
            "2001::1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "3fff::1",
            "fc00::1",
            "fe80::1",
            "ff02::1",
        ] {
            let denied = SocketAddr::new(literal.parse().unwrap(), 443);
            assert_eq!(destination([good, denied]), Err(BLOCKED), "{literal}");
        }
    }

    #[test]
    fn response_limits_apply_without_a_content_length_or_complete_final_chunk() {
        assert_eq!(Kind::Image.limit(), 480_000);
        assert_eq!(Kind::Article.limit(), 1_600_000);
        assert_eq!(Kind::Feed.limit(), 3_000_000);
        let stream = |mut input: &[u8]| {
            read_body(5, |chunk| {
                let n = input.len().min(chunk.len()).min(2);
                chunk[..n].copy_from_slice(&input[..n]);
                input = &input[n..];
                Ok(n)
            })
        };
        assert_eq!(stream(b"12345").unwrap(), b"12345");
        assert!(stream(b"123456").is_err());
        assert!(stream(b"").is_err());
        let mut chunks = [Ok(1), Err(CANCELLED)].into_iter();
        assert_eq!(read_body(8, |_| chunks.next().unwrap()), Err(CANCELLED));
    }

    #[test]
    fn reject_redirects_partial_documents_and_expired_work() {
        assert!(accept(200).is_ok());
        for status in [204, 206, 301, 302, 303, 307, 308, 401, 429, 503] {
            assert!(accept(status).is_err());
        }
        assert_eq!(Kind::Feed.timeout(), Duration::from_secs(9));
        assert_eq!(Kind::Data.timeout(), Duration::from_secs(12));
        let budget = Budget {
            end: Instant::now() - Duration::from_millis(1),
            cancelled: AtomicBool::new(false),
        };
        assert_eq!(budget.remaining(), Err(TIMEOUT));
        budget.cancelled.store(true, Ordering::Release);
        assert_eq!(budget.remaining(), Err(CANCELLED));
    }
}
