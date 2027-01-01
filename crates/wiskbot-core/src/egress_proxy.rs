//! Authenticated per-bot filtered HTTPS CONNECT proxy for isolated desktop containers.
//! Allows only public HTTPS (port 443), blocks loopback/LAN/private/link-local IPs,
//! and enforces an optional per-bot domain allowlist.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::daemon::constant_time_eq;
use crate::error::CoreError;
use crate::sandbox::decode_base64;
use crate::web::validate_public_web_url;
use crate::web_proxy::is_public_ip;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_CONCURRENT_TUNNELS: usize = 64;
const CONNECT_TIMEOUT_SECS: u64 = 12;
const PROXY_USER: &str = "wisk";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EgressProxyConfig {
    pub auth_token: String,
    pub allowed_domains: Vec<String>,
}

fn denied(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, msg)
}

/// Validates and normalizes an optional list of allowed HTTPS domains.
/// Accepts clean hostnames (`example.com`) or leading wildcards (`*.example.com`).
/// Rejects schemes, paths, ports, IP literals, whitespace, and control characters.
pub fn normalize_domain_list(domains: &[String]) -> Result<Vec<String>, CoreError> {
    let mut out = Vec::new();
    for raw in domains {
        let trimmed = raw.trim().to_ascii_lowercase();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.len() > 253
            || trimmed.contains("://")
            || trimmed.chars().any(|c| {
                c.is_whitespace()
                    || c.is_control()
                    || matches!(c, '/' | '\\' | '?' | '#' | '@' | ':')
            })
        {
            return Err(CoreError::Validation(format!(
                "Invalid allowed domain '{raw}'. Enter a hostname like example.com or *.example.com."
            )));
        }
        let (is_wildcard, bare) = if let Some(rest) = trimmed.strip_prefix("*.") {
            (true, rest)
        } else {
            if trimmed.contains('*') {
                return Err(CoreError::Validation(format!(
                    "Wildcard is only supported at the start ('*.example.com'): '{raw}'."
                )));
            }
            (false, trimmed.as_str())
        };
        let bare = bare.trim_end_matches('.');
        if bare.is_empty()
            || !bare.contains('.')
            || bare.parse::<IpAddr>().is_ok()
            || bare.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(CoreError::Validation(format!(
                "Invalid allowed domain '{raw}'. Use a valid public domain name."
            )));
        }
        let normalized = if is_wildcard {
            format!("*.{bare}")
        } else {
            bare.to_string()
        };
        if !out.contains(&normalized) {
            out.push(normalized);
        }
    }
    if out.len() > 100 {
        return Err(CoreError::Validation(
            "Too many allowed domains (max 100).".to_string(),
        ));
    }
    Ok(out)
}

/// Returns `true` if `host` is allowed by `allowlist`.
/// An empty allowlist allows any validated public HTTPS host.
pub fn domain_allowed(host: &str, allowlist: &[String]) -> bool {
    if allowlist.is_empty() {
        return true;
    }
    let clean = host
        .trim()
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean.is_empty() {
        return false;
    }
    allowlist.iter().any(|entry| {
        let entry = entry.trim().trim_end_matches('.').to_ascii_lowercase();
        if let Some(base) = entry.strip_prefix("*.") {
            clean == base
                || clean
                    .strip_suffix(base)
                    .is_some_and(|prefix| prefix.ends_with('.'))
        } else {
            clean == entry
                || clean
                    .strip_suffix(entry.as_str())
                    .is_some_and(|prefix| prefix.ends_with('.'))
        }
    })
}

fn parse_connect_host(line: &str) -> io::Result<String> {
    let authority = line
        .strip_prefix("CONNECT ")
        .and_then(|s| {
            s.strip_suffix(" HTTP/1.1")
                .or_else(|| s.strip_suffix(" HTTP/1.0"))
        })
        .ok_or_else(|| denied("Only HTTPS CONNECT requests are allowed"))?;
    if !authority.ends_with(":443")
        || authority.contains(['/', '\\', '@', '?', '#', ' ', '\t'])
        || authority.chars().any(char::is_control)
    {
        return Err(denied("Only public HTTPS on port 443 is allowed"));
    }
    let url = validate_public_web_url(&format!("https://{authority}"))
        .map_err(|_| denied("Destination blocked by SSRF policy"))?;
    Ok(url
        .host_str()
        .ok_or_else(|| denied("Missing CONNECT host"))?
        .trim_matches(['[', ']'])
        .to_string())
}

fn verify_proxy_auth(headers: &str, expected_token: &str) -> bool {
    if expected_token.is_empty() {
        return false;
    }
    let expected = format!("{PROXY_USER}:{expected_token}");
    for line in headers.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if !name.trim().eq_ignore_ascii_case("proxy-authorization") {
            continue;
        }
        let Some(encoded) = value.trim().strip_prefix("Basic ").or_else(|| {
            value.trim().strip_prefix("basic ")
        }) else {
            return false;
        };
        let Ok(decoded) = decode_base64(encoded.trim()) else {
            return false;
        };
        let Ok(creds) = std::str::from_utf8(&decoded) else {
            return false;
        };
        return constant_time_eq(creds.as_bytes(), expected.as_bytes());
    }
    false
}

async fn read_headers(client: &mut TcpStream) -> io::Result<String> {
    let mut buf = Vec::with_capacity(512);
    while !buf.ends_with(b"\r\n\r\n") {
        if buf.len() >= MAX_HEADER_BYTES {
            return Err(denied("Proxy headers too large"));
        }
        buf.push(client.read_u8().await?);
    }
    String::from_utf8(buf).map_err(|_| denied("Invalid proxy headers"))
}

async fn handle_client(
    mut client: TcpStream,
    cfg: &EgressProxyConfig,
) -> io::Result<()> {
    let headers = match tokio::time::timeout(
        Duration::from_secs(CONNECT_TIMEOUT_SECS),
        read_headers(&mut client),
    )
    .await
    {
        Ok(Ok(h)) => h,
        _ => {
            let _ = client
                .write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n")
                .await;
            return Err(denied("Invalid or timed-out proxy request"));
        }
    };

    if !verify_proxy_auth(&headers, &cfg.auth_token) {
        let _ = client
            .write_all(
                b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"WiskBot\"\r\nConnection: close\r\n\r\n",
            )
            .await;
        return Err(denied("Proxy authentication required"));
    }

    let first_line = headers
        .lines()
        .next()
        .ok_or_else(|| denied("Empty proxy request"))?;
    let host = match parse_connect_host(first_line) {
        Ok(h) => h,
        Err(e) => {
            let _ = client
                .write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n")
                .await;
            return Err(e);
        }
    };

    if !domain_allowed(&host, &cfg.allowed_domains) {
        let _ = client
            .write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n")
            .await;
        return Err(denied("Domain is not in the bot's allowed HTTPS domains list"));
    }

    let addresses: Vec<SocketAddr> = match tokio::time::timeout(
        Duration::from_secs(CONNECT_TIMEOUT_SECS),
        tokio::net::lookup_host((host.as_str(), 443)),
    )
    .await
    {
        Ok(Ok(iter)) => iter.collect(),
        _ => {
            let _ = client
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n")
                .await;
            return Err(denied("DNS lookup failed"));
        }
    };

    if addresses.is_empty() || !addresses.iter().all(|a| is_public_ip(a.ip())) {
        let _ = client
            .write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n")
            .await;
        return Err(denied("Resolved IP blocked by SSRF policy"));
    }

    let mut upstream = match tokio::time::timeout(
        Duration::from_secs(CONNECT_TIMEOUT_SECS),
        TcpStream::connect(&addresses[..]),
    )
    .await
    {
        Ok(Ok(stream)) => stream,
        _ => {
            let _ = client
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n")
                .await;
            return Err(denied("Upstream connection failed"));
        }
    };

    client
        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        .await?;
    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
    Ok(())
}

/// Starts a loopback-bound authenticated filtered HTTPS CONNECT proxy.
/// Stops automatically when `stop` is cancelled.
pub async fn start_egress_proxy(
    cfg: EgressProxyConfig,
    stop: CancellationToken,
) -> io::Result<SocketAddr> {
    if cfg.auth_token.len() < 16 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Egress proxy token must be at least 16 characters",
        ));
    }
    let normalized = normalize_domain_list(&cfg.allowed_domains)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
    let cfg = Arc::new(EgressProxyConfig {
        auth_token: cfg.auth_token,
        allowed_domains: normalized,
    });
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    tokio::spawn(async move {
        let slots = Arc::new(Semaphore::new(MAX_CONCURRENT_TUNNELS));
        loop {
            let (client, _) = tokio::select! {
                _ = stop.cancelled() => break,
                res = listener.accept() => match res {
                    Ok(pair) => pair,
                    Err(_) => break,
                },
            };
            let Ok(permit) = slots.clone().try_acquire_owned() else {
                continue;
            };
            let cfg_clone = Arc::clone(&cfg);
            let stop_clone = stop.clone();
            tokio::spawn(async move {
                let _permit = permit;
                tokio::select! {
                    _ = stop_clone.cancelled() => {},
                    _ = handle_client(client, &cfg_clone) => {},
                }
            });
        }
    });

    Ok(addr)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_basic(raw: &str) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let bytes = raw.as_bytes();
        let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
            let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push(if chunk.len() > 1 {
                TABLE[((n >> 6) & 63) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                TABLE[(n & 63) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    #[test]
    fn normalizes_and_matches_allowed_domains() {
        let list = normalize_domain_list(&[
            "  Example.COM  ".into(),
            "*.github.com".into(),
            "example.com".into(),
            "".into(),
        ])
        .unwrap();
        assert_eq!(list, vec!["example.com", "*.github.com"]);
        assert!(domain_allowed("example.com", &list));
        assert!(domain_allowed("sub.example.com", &list));
        assert!(domain_allowed("api.github.com", &list));
        assert!(!domain_allowed("evil-example.com", &list));
        assert!(!domain_allowed("google.com", &list));
        assert!(domain_allowed("anything.org", &[]));

        for bad in [
            "https://example.com",
            "example.com/path",
            "127.0.0.1",
            "example.com:443",
            "foo*bar.com",
            "localhost",
        ] {
            assert!(
                normalize_domain_list(&[bad.to_string()]).is_err(),
                "expected reject for {bad}"
            );
        }
    }

    #[tokio::test]
    async fn proxy_enforces_auth_https_443_ssrf_and_allowlist() {
        let stop = CancellationToken::new();
        let token = "0123456789abcdef0123456789abcdef".to_string();
        let auth = encode_basic(&format!("wisk:{token}"));
        let addr = start_egress_proxy(
            EgressProxyConfig {
                auth_token: token,
                allowed_domains: vec!["example.com".into()],
            },
            stop.clone(),
        )
        .await
        .unwrap();

        async fn send(addr: SocketAddr, req: &str) -> String {
            let mut stream = TcpStream::connect(addr).await.unwrap();
            stream.write_all(req.as_bytes()).await.unwrap();
            let mut resp = String::new();
            tokio::time::timeout(Duration::from_secs(3), stream.read_to_string(&mut resp))
                .await
                .unwrap()
                .unwrap();
            resp
        }

        // Missing auth -> 407
        let r1 = send(addr, "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n").await;
        assert!(r1.starts_with("HTTP/1.1 407"), "got: {r1}");

        // Wrong auth -> 407
        let bad_auth = encode_basic("wisk:wrong");
        let r2 = send(
            addr,
            &format!("CONNECT example.com:443 HTTP/1.1\r\nProxy-Authorization: Basic {bad_auth}\r\n\r\n"),
        )
        .await;
        assert!(r2.starts_with("HTTP/1.1 407"), "got: {r2}");

        // Plain HTTP / non-443 -> 403
        let r3 = send(
            addr,
            &format!("GET http://example.com/ HTTP/1.1\r\nProxy-Authorization: Basic {auth}\r\n\r\n"),
        )
        .await;
        assert!(r3.starts_with("HTTP/1.1 403"), "got: {r3}");

        // Loopback SSRF -> 403
        let r4 = send(
            addr,
            &format!("CONNECT 127.0.0.1:443 HTTP/1.1\r\nProxy-Authorization: Basic {auth}\r\n\r\n"),
        )
        .await;
        assert!(r4.starts_with("HTTP/1.1 403"), "got: {r4}");

        // Disallowed domain -> 403
        let r5 = send(
            addr,
            &format!("CONNECT blocked.example.org:443 HTTP/1.1\r\nProxy-Authorization: Basic {auth}\r\n\r\n"),
        )
        .await;
        assert!(r5.starts_with("HTTP/1.1 403"), "got: {r5}");

        stop.cancel();
    }
}
