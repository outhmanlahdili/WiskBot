//! Per-session HTTPS tunnel. Check every destination (including subresources)
//! and connect to the validated address without resolving it a second time.
use std::{
    io,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
};
use tokio_util::sync::CancellationToken;
use wiskbot_core::{validate_public_web_url, web::is_non_public_ip};

fn denied() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "Public HTTPS only")
}

fn host(line: &str) -> io::Result<String> {
    let authority = line
        .strip_prefix("CONNECT ")
        .and_then(|s| s.strip_suffix(" HTTP/1.1"))
        .ok_or_else(denied)?;
    if !authority.ends_with(":443") || authority.contains(['/', '\\', '@', '?', '#', ' ', '\t']) {
        return Err(denied());
    }
    let url = validate_public_web_url(&format!("https://{authority}")).map_err(|_| denied())?;
    Ok(url
        .host_str()
        .ok_or_else(denied)?
        .trim_matches(['[', ']'])
        .to_string())
}

fn public(ip: IpAddr) -> bool {
    if is_non_public_ip(ip) {
        return false;
    }
    match ip {
        IpAddr::V4(v) => {
            v.octets()[0] < 224 && !(v.octets()[0] == 198 && matches!(v.octets()[1], 18 | 19))
        }
        IpAddr::V6(v) => v.segments()[0] & 0xe000 == 0x2000 && v.segments()[0] != 0x2002,
    }
}

async fn connect(client: &mut TcpStream) -> io::Result<TcpStream> {
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        if request.len() >= 16384 {
            return Err(denied());
        }
        request.push(client.read_u8().await?);
    }
    let line = std::str::from_utf8(&request)
        .map_err(|_| denied())?
        .lines()
        .next()
        .ok_or_else(denied)?;
    let name = host(line)?;
    let addresses: Vec<_> = tokio::net::lookup_host((name.as_str(), 443))
        .await?
        .collect();
    if addresses.is_empty() || !addresses.iter().all(|a| public(a.ip())) {
        return Err(denied());
    }
    TcpStream::connect(&addresses[..]).await
}

pub async fn start(stop: CancellationToken) -> io::Result<SocketAddr> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        let slots = Arc::new(Semaphore::new(64));
        loop {
            let (mut client, _) = tokio::select! {
                _=stop.cancelled()=>break,
                result=listener.accept()=>match result{Ok(v)=>v,Err(_)=>break},
            };
            let Ok(permit) = slots.clone().try_acquire_owned() else {
                continue;
            };
            let stop = stop.clone();
            tokio::spawn(async move {
                let _permit = permit;
                tokio::select! {
                    _=stop.cancelled()=>{},
                    _=async{
                        let Ok(Ok(mut upstream))=tokio::time::timeout(Duration::from_secs(12),connect(&mut client)).await else{
                            let _=client.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").await;
                            return;
                        };
                        if client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await.is_ok(){
                            let _=tokio::io::copy_bidirectional(&mut client,&mut upstream).await;
                        }
                    }=>{}
                }
            });
        }
    });
    Ok(addr)
}

#[test]
fn tunnels_block_private_targets_and_non_https() {
    assert_eq!(
        host("CONNECT example.org:443 HTTP/1.1").unwrap(),
        "example.org"
    );
    for line in [
        "GET http://localhost/ HTTP/1.1",
        "CONNECT 127.0.0.1:443 HTTP/1.1",
        "CONNECT 10.0.0.1:443 HTTP/1.1",
        "CONNECT [::1]:443 HTTP/1.1",
        "CONNECT x.test:22 HTTP/1.1",
        "CONNECT example.org@localhost:443 HTTP/1.1",
    ] {
        assert!(host(line).is_err());
    }
    for ip in [
        "::ffff:127.0.0.1",
        "169.254.169.254",
        "192.168.0.10",
        "fc00::1",
        "64:ff9b::7f00:1",
    ] {
        assert!(!public(ip.parse().unwrap()));
    }
}
