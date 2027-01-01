//! Shared SSRF IP classification and ephemeral public-only HTTP CONNECT proxy.
//! Used by both `web.rs` / `browser.rs` (headless web tools) and the desktop interactive browser.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::error::CoreError;
use crate::web::validate_public_web_url;

const MAX_PROXY_HEADER_BYTES: usize = 16 * 1024;
const MAX_CONCURRENT_TUNNELS: usize = 64;
const UPSTREAM_CONNECT_TIMEOUT_SECS: u64 = 12;

fn is_non_public_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback() // 127.0.0.0/8
        || ip.is_private() // 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16
        || ip.is_link_local() // 169.254.0.0/16
        || ip.is_broadcast() // 255.255.255.255
        || ip.is_documentation() // 192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24
        || ip.is_unspecified() // 0.0.0.0
        || ip.is_multicast() // 224.0.0.0/4
        || o[0] == 0 // 0.0.0.0/8 ("this network")
        || (o[0] == 100 && (64..=127).contains(&o[1])) // CGNAT / Tailscale 100.64.0.0/10
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // IETF Protocol Assignments 192.0.0.0/24
        || (o[0] == 198 && matches!(o[1], 18 | 19)) // Benchmarking 198.18.0.0/15
        || o[0] >= 240 // Reserved for future use 240.0.0.0/4
}

fn is_non_public_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_non_public_ipv4(v4);
    }
    let segs = ip.segments();
    ip.is_loopback() // ::1
        || ip.is_unspecified() // ::
        || ip.is_multicast() // ff00::/8
        || (segs[0] & 0xfe00) == 0xfc00 // Unique Local Address fc00::/7
        || (segs[0] & 0xffc0) == 0xfe80 // Link-local fe80::/10
        || segs[0] == 0x2002 // 6to4 relay 2002::/16 (embeds arbitrary IPv4)
        || (segs[0] == 0x2001 && segs[1] == 0x0db8) // Documentation 2001:db8::/32
        || (segs[0] & 0xe000) != 0x2000 // Strictly require Global Unicast 2000::/3 (blocks NAT64 64:ff9b::/96, deprecated ::a.b.c.d, etc.)
}

/// Returns `true` if `ip` is loopback, private, link-local, CGNAT, documentation, benchmarking,
/// reserved, multicast, unspecified, IPv4-mapped non-public, 6to4, or non-global-unicast IPv6.
pub fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_non_public_ipv4(v4),
        IpAddr::V6(v6) => is_non_public_ipv6(v6),
    }
}

/// Convenience inverse of [`is_non_public_ip`].
pub fn is_public_ip(ip: IpAddr) -> bool {
    !is_non_public_ip(ip)
}

fn denied(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, msg)
}

enum ProxyRequest {
    Connect {
        host: String,
        port: u16,
    },
    PlainHttp {
        host: String,
        port: u16,
        forwarded_request: Vec<u8>,
    },
}

fn split_authority_host_port(authority: &str) -> io::Result<(&str, u16)> {
    if authority.is_empty()
        || authority.chars().any(|c| {
            c.is_control()
                || matches!(c, '/' | '\\' | '@' | '?' | '#' | ' ' | '\t')
        })
    {
        return Err(denied("Invalid CONNECT authority"));
    }
    let (host, port_str) = if let Some(rest) = authority.strip_prefix('[') {
        let (addr, after) = rest
            .split_once("]:")
            .ok_or_else(|| denied("Invalid IPv6 CONNECT authority"))?;
        (addr, after)
    } else {
        authority
            .rsplit_once(':')
            .ok_or_else(|| denied("CONNECT authority must include port"))?
    };
    if host.is_empty() {
        return Err(denied("Empty CONNECT host"));
    }
    let port = port_str
        .parse::<u16>()
        .map_err(|_| denied("Invalid CONNECT port"))?;
    Ok((host, port))
}

fn parse_connect_line(line: &str, allowed_ports: &[u16]) -> io::Result<(String, u16)> {
    let rest = line
        .strip_prefix("CONNECT ")
        .ok_or_else(|| denied("Not a CONNECT request"))?;
    let authority = rest
        .strip_suffix(" HTTP/1.1")
        .or_else(|| rest.strip_suffix(" HTTP/1.0"))
        .ok_or_else(|| denied("Unsupported HTTP version"))?;
    let (raw_host, port) = split_authority_host_port(authority)?;
    if !allowed_ports.contains(&port) {
        return Err(denied("Target port is not allowed"));
    }
    let scheme = if port == 443 { "https" } else { "http" };
    let synthetic = if raw_host.contains(':') {
        format!("{scheme}://[{raw_host}]:{port}")
    } else {
        format!("{scheme}://{raw_host}:{port}")
    };
    let url = validate_public_web_url(&synthetic).map_err(|_| denied("Blocked CONNECT target"))?;
    let clean_host = url
        .host_str()
        .ok_or_else(|| denied("Missing CONNECT host"))?
        .trim_matches(['[', ']'])
        .to_string();
    Ok((clean_host, port))
}

fn parse_plain_http_request(
    raw_head: &[u8],
    allowed_ports: &[u16],
) -> io::Result<(String, u16, Vec<u8>)> {
    let head_str =
        std::str::from_utf8(raw_head).map_err(|_| denied("Invalid UTF-8 in HTTP request"))?;
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next().ok_or_else(|| denied("Empty HTTP request"))?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next().ok_or_else(|| denied("Missing HTTP method"))?;
    let target = parts.next().ok_or_else(|| denied("Missing HTTP target"))?;
    let version = parts.next().ok_or_else(|| denied("Missing HTTP version"))?;
    if parts.next().is_some() || !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
        return Err(denied("Malformed HTTP request line"));
    }
    if !matches!(method, "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS") {
        return Err(denied("Unsupported HTTP proxy method"));
    }
    let url = validate_public_web_url(target).map_err(|_| denied("Blocked HTTP proxy target"))?;
    if url.scheme() != "http" {
        return Err(denied("Plain HTTP proxy only supports http:// targets"));
    }
    let port = url.port_or_known_default().unwrap_or(80);
    if !allowed_ports.contains(&port) {
        return Err(denied("Target HTTP port is not allowed"));
    }
    let host = url
        .host_str()
        .ok_or_else(|| denied("Missing HTTP host"))?
        .trim_matches(['[', ']'])
        .to_string();

    let origin_target = match url.query() {
        Some(q) => format!("{}?{q}", url.path()),
        None => url.path().to_string(),
    };

    let mut rebuilt = String::with_capacity(head_str.len());
    rebuilt.push_str(&format!("{method} {origin_target} {version}\r\n"));
    let mut saw_host = false;
    for header in lines {
        if header.is_empty() {
            break;
        }
        let lower = header.to_ascii_lowercase();
        if lower.starts_with("proxy-connection:")
            || lower.starts_with("proxy-authorization:")
            || lower.starts_with("connection:")
        {
            continue;
        }
        if lower.starts_with("host:") {
            saw_host = true;
        }
        rebuilt.push_str(header);
        rebuilt.push_str("\r\n");
    }
    if !saw_host {
        if port == 80 {
            rebuilt.push_str(&format!("Host: {host}\r\n"));
        } else {
            rebuilt.push_str(&format!("Host: {host}:{port}\r\n"));
        }
    }
    rebuilt.push_str("Connection: close\r\n\r\n");
    Ok((host, port, rebuilt.into_bytes()))
}

fn parse_proxy_request(raw_head: &[u8], allowed_ports: &[u16]) -> io::Result<ProxyRequest> {
    let head_str =
        std::str::from_utf8(raw_head).map_err(|_| denied("Invalid UTF-8 proxy request"))?;
    let first_line = head_str
        .split("\r\n")
        .next()
        .ok_or_else(|| denied("Empty proxy request"))?;
    if first_line.starts_with("CONNECT ") {
        let (host, port) = parse_connect_line(first_line, allowed_ports)?;
        Ok(ProxyRequest::Connect { host, port })
    } else {
        let (host, port, forwarded_request) = parse_plain_http_request(raw_head, allowed_ports)?;
        Ok(ProxyRequest::PlainHttp {
            host,
            port,
            forwarded_request,
        })
    }
}

async fn resolve_and_connect_public(host: &str, port: u16) -> io::Result<TcpStream> {
    let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host, port)).await?.collect();
    if addresses.is_empty() || !addresses.iter().all(|a| is_public_ip(a.ip())) {
        return Err(denied("Resolved address is non-public"));
    }
    TcpStream::connect(&addresses[..]).await
}

async fn handle_client(mut client: TcpStream, allowed_ports: Arc<[u16]>) {
    let mut head = Vec::with_capacity(512);
    let read_res = tokio::time::timeout(Duration::from_secs(UPSTREAM_CONNECT_TIMEOUT_SECS), async {
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() >= MAX_PROXY_HEADER_BYTES {
                return Err(denied("Proxy header too large"));
            }
            head.push(client.read_u8().await?);
        }
        Ok::<(), io::Error>(())
    })
    .await;

    if !matches!(read_res, Ok(Ok(()))) {
        let _ = client
            .write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n")
            .await;
        return;
    }

    let req = match parse_proxy_request(&head, &allowed_ports) {
        Ok(r) => r,
        Err(_) => {
            let _ = client
                .write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n")
                .await;
            return;
        }
    };

    match req {
        ProxyRequest::Connect { host, port } => {
            let upstream = tokio::time::timeout(
                Duration::from_secs(UPSTREAM_CONNECT_TIMEOUT_SECS),
                resolve_and_connect_public(&host, port),
            )
            .await;
            let Ok(Ok(mut upstream)) = upstream else {
                let _ = client
                    .write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n")
                    .await;
                return;
            };
            if client
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .is_ok()
            {
                let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
            }
        }
        ProxyRequest::PlainHttp {
            host,
            port,
            forwarded_request,
        } => {
            let upstream = tokio::time::timeout(
                Duration::from_secs(UPSTREAM_CONNECT_TIMEOUT_SECS),
                resolve_and_connect_public(&host, port),
            )
            .await;
            let Ok(Ok(mut upstream)) = upstream else {
                let _ = client
                    .write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n")
                    .await;
                return;
            };
            if upstream.write_all(&forwarded_request).await.is_ok() {
                let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
            }
        }
    }
}

/// Starts an ephemeral loopback HTTP/CONNECT proxy that only connects to resolved public IPs
/// on `allowed_ports` (e.g. `&[443]` or `&[443, 80]`). Stops immediately when `stop` is cancelled.
pub async fn start_connect_proxy(
    allowed_ports: &[u16],
    stop: CancellationToken,
) -> io::Result<SocketAddr> {
    if allowed_ports.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "allowed_ports cannot be empty",
        ));
    }
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let ports: Arc<[u16]> = Arc::from(allowed_ports.to_vec());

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
            let stop_child = stop.clone();
            let ports_child = Arc::clone(&ports);
            tokio::spawn(async move {
                let _permit = permit;
                tokio::select! {
                    _ = stop_child.cancelled() => {},
                    _ = handle_client(client, ports_child) => {},
                }
            });
        }
    });

    Ok(addr)
}

/// RAII wrapper around [`start_connect_proxy`] that tears down the listener and active tunnels on drop.
pub struct ScopedWebProxy {
    addr: SocketAddr,
    stop: CancellationToken,
}

impl ScopedWebProxy {
    pub async fn start(
        allowed_ports: &[u16],
        parent_cancel: &CancellationToken,
    ) -> Result<Self, CoreError> {
        let stop = parent_cancel.child_token();
        let addr = start_connect_proxy(allowed_ports, stop.clone())
            .await
            .map_err(|e| CoreError::Validation(format!("Failed to start SSRF web proxy: {e}")))?;
        Ok(Self { addr, stop })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn proxy_url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for ScopedWebProxy {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_public_ip_blocks_all_private_special_and_non_gua_ranges() {
        for blocked in [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.255.254",
            "127.0.0.1",
            "127.255.255.254",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.254",
            "192.0.0.1",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.19.255.254",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:100.64.0.1",
            "::ffff:198.18.0.1",
            "::ffff:240.0.0.1",
            "64:ff9b::7f00:1",
            "2002:7f00:0001::1",
            "2001:db8::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "ff02::1",
        ] {
            let ip: IpAddr = blocked.parse().expect(blocked);
            assert!(is_non_public_ip(ip), "Expected {blocked} to be blocked");
            assert!(!is_public_ip(ip), "Expected {blocked} to be non-public");
        }

        for allowed in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "100.63.255.254",
            "100.128.0.1",
            "198.17.255.254",
            "198.20.0.1",
            "::ffff:8.8.8.8",
            "2606:4700:4700::1111",
            "2001:4860:4860::8888",
        ] {
            let ip: IpAddr = allowed.parse().expect(allowed);
            assert!(!is_non_public_ip(ip), "Expected {allowed} to be public");
            assert!(is_public_ip(ip), "Expected {allowed} to be public");
        }
    }

    #[test]
    fn proxy_parser_blocks_disallowed_ports_and_private_targets() {
        assert_eq!(
            parse_connect_line("CONNECT example.org:443 HTTP/1.1", &[443]).unwrap(),
            ("example.org".to_string(), 443)
        );
        assert_eq!(
            parse_connect_line("CONNECT example.org:80 HTTP/1.1", &[443, 80]).unwrap(),
            ("example.org".to_string(), 80)
        );

        for bad in [
            "CONNECT 127.0.0.1:443 HTTP/1.1",
            "CONNECT localhost:443 HTTP/1.1",
            "CONNECT 169.254.169.254:80 HTTP/1.1",
            "CONNECT 10.0.0.1:443 HTTP/1.1",
            "CONNECT [::1]:443 HTTP/1.1",
            "CONNECT example.org:22 HTTP/1.1",
            "CONNECT example.org:8080 HTTP/1.1",
            "CONNECT example.org@127.0.0.1:443 HTTP/1.1",
        ] {
            assert!(
                parse_connect_line(bad, &[443, 80]).is_err(),
                "Expected proxy parser to block: {bad}"
            );
        }
    }

    #[tokio::test]
    async fn live_ephemeral_proxy_rejects_loopback_and_disallowed_ports() {
        let cancel = CancellationToken::new();
        let proxy = ScopedWebProxy::start(&[443, 80], &cancel).await.unwrap();

        for payload in [
            "CONNECT 127.0.0.1:443 HTTP/1.1\r\nHost: 127.0.0.1:443\r\n\r\n",
            "CONNECT localhost:80 HTTP/1.1\r\nHost: localhost:80\r\n\r\n",
            "CONNECT example.com:22 HTTP/1.1\r\nHost: example.com:22\r\n\r\n",
            "GET http://127.0.0.1:80/admin HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        ] {
            let mut stream = TcpStream::connect(proxy.addr()).await.unwrap();
            stream.write_all(payload.as_bytes()).await.unwrap();
            let mut resp = [0u8; 64];
            let n = stream.read(&mut resp).await.unwrap();
            let text = String::from_utf8_lossy(&resp[..n]);
            assert!(
                text.starts_with("HTTP/1.1 403"),
                "Expected 403 for {payload:?}, got {text:?}"
            );
        }
    }
}
