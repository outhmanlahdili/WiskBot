use super::{Result, Service};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
const CALLBACK: &str = "/oauth/google/callback";

#[derive(Deserialize, Serialize)]
struct Account {
    client_id: String,
    client_secret: String,
    refresh_token: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    scope: Option<String>,
}

fn entry(service: Service) -> Result<keyring::Entry> {
    keyring::Entry::new("WiskBot.Google", service.key())
        .map_err(|_| "Could not open Windows Credential Manager.".into())
}

fn load(service: Service) -> Result<Option<Account>> {
    match entry(service)?.get_password() {
        Ok(value) => serde_json::from_str(&value)
            .map(Some)
            .map_err(|_| "Saved Google credentials are invalid. Reconnect this service.".into()),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err("Could not read the saved Google credentials.".into()),
    }
}

fn save(service: Service, account: &Account) -> Result<()> {
    let value =
        serde_json::to_string(account).map_err(|_| "Could not prepare Google credentials.")?;
    entry(service)?
        .set_password(&value)
        .map_err(|_| "Could not save Google credentials.".into())
}

pub(super) fn connected(service: Service) -> Result<bool> {
    Ok(load(service)?.is_some())
}

pub(super) fn disconnect(service: Service) -> Result<()> {
    match entry(service)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err("Could not remove the saved Google credentials.".into()),
    }
}

fn nonce() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| "Could not start a secure Google sign-in.")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

async fn exchange(
    client: &Client,
    service: Service,
    params: &[(&str, &str)],
    require_scope: bool,
) -> Result<TokenResponse> {
    let response = client
        .post(TOKEN_ENDPOINT)
        .form(params)
        .send()
        .await
        .map_err(|_| "Could not reach Google's sign-in service.")?;
    if !response.status().is_success() {
        return Err(format!(
            "Google sign-in returned {}. Check the Desktop OAuth credentials or reconnect.",
            response.status()
        ));
    }
    let grant: TokenResponse = response
        .json()
        .await
        .map_err(|_| "Unexpected Google sign-in response.")?;
    let expected_scope = service.scope();
    if grant.access_token.is_empty()
        || match grant.scope.as_deref() {
            Some(scopes) => {
                !scopes
                    .split_whitespace()
                    .any(|scope| scope == expected_scope)
                    || scopes
                        .split_whitespace()
                        .any(|scope| scope != expected_scope)
            }
            None => require_scope,
        }
    {
        return Err("Google did not grant exactly the requested read-only scope.".into());
    }
    Ok(grant)
}

async fn request_target(stream: &mut TcpStream) -> Option<String> {
    let mut request = Vec::new();
    let mut buffer = [0; 1024];
    while request.len() < 8192 {
        let count = stream.read(&mut buffer).await.ok()?;
        if count == 0 {
            return None;
        }
        request.extend_from_slice(&buffer[..count]);
        if request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
            let line = std::str::from_utf8(&request).ok()?.lines().next()?;
            let mut parts = line.split_whitespace();
            if parts.next()? == "GET" {
                return Some(parts.next()?.to_owned());
            }
            return None;
        }
    }
    None
}

async fn callback(listener: TcpListener, redirect: &str, state: &str) -> Result<String> {
    loop {
        let (mut stream, _) = listener
            .accept()
            .await
            .map_err(|_| "Google callback could not connect.")?;
        let Some(target) = timeout(Duration::from_secs(2), request_target(&mut stream))
            .await
            .ok()
            .flatten()
        else {
            continue;
        };
        let Some(query) = target
            .strip_prefix(CALLBACK)
            .and_then(|rest| rest.strip_prefix('?'))
        else {
            let _ = stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            continue;
        };
        let url =
            Url::parse(&format!("{redirect}?{query}")).map_err(|_| "Invalid Google callback.")?;
        let pairs = url.query_pairs().collect::<Vec<_>>();
        let get = |key| {
            let mut values = pairs
                .iter()
                .filter(|(name, _)| name == key)
                .map(|(_, value)| value.as_ref());
            let value = values.next()?;
            values.next().is_none().then_some(value)
        };
        if !get("state").is_some_and(|value| bool::from(value.as_bytes().ct_eq(state.as_bytes()))) {
            let _ = stream
                .write_all(
                    b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            continue;
        }
        let body = "Google response received. Return to WiskBot for the connection status.";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        if get("error").is_some() {
            return Err("Google authorization was declined or blocked.".into());
        }
        return get("code")
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or("Google did not return an authorization code.".into());
    }
}

pub(super) async fn connect(
    client: &Client,
    service: Service,
    client_id: String,
    client_secret: String,
) -> Result<()> {
    let client_id = client_id.trim().to_owned();
    let client_secret = client_secret.trim().to_owned();
    if !client_id.ends_with(".apps.googleusercontent.com")
        || client_id.len() > 256
        || client_secret.is_empty()
        || client_secret.len() > 256
    {
        return Err("Enter the client ID and secret from your Google Desktop OAuth client.".into());
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| "Could not open the local Google sign-in callback.")?;
    let port = listener
        .local_addr()
        .map_err(|_| "Could not read the local callback address.")?
        .port();
    let redirect = format!("http://127.0.0.1:{port}{CALLBACK}");
    let state = nonce()?;
    let verifier = nonce()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut authorize = Url::parse("https://accounts.google.com/o/oauth2/v2/auth")
        .map_err(|_| "Invalid Google sign-in endpoint.")?;
    authorize
        .query_pairs_mut()
        .append_pair("client_id", &client_id)
        .append_pair("redirect_uri", &redirect)
        .append_pair("response_type", "code")
        .append_pair("scope", service.scope())
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", &challenge)
        .append_pair("state", &state)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent select_account");
    crate::commands::open_external_url(authorize.into())
        .await
        .map_err(|error| error.message)?;
    let code = timeout(
        Duration::from_secs(180),
        callback(listener, &redirect, &state),
    )
    .await
    .map_err(|_| "Google sign-in timed out. Try connecting again.")??;
    let grant = exchange(
        client,
        service,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", &client_id),
            ("client_secret", &client_secret),
            ("code", &code),
            ("code_verifier", &verifier),
            ("redirect_uri", &redirect),
        ],
        true,
    )
    .await?;
    let refresh_token = grant
        .refresh_token
        .filter(|token| !token.is_empty())
        .ok_or("Google did not grant offline access. Reconnect and approve the request.")?;
    save(
        service,
        &Account {
            client_id,
            client_secret,
            refresh_token,
        },
    )
}

pub(super) async fn access_token(client: &Client, service: Service) -> Result<String> {
    let mut account = load(service)?.ok_or("Connect this Google service in Settings first.")?;
    let grant = exchange(
        client,
        service,
        &[
            ("grant_type", "refresh_token"),
            ("client_id", &account.client_id),
            ("client_secret", &account.client_secret),
            ("refresh_token", &account.refresh_token),
        ],
        false,
    )
    .await?;
    if let Some(rotated) = grant.refresh_token.filter(|token| !token.is_empty()) {
        account.refresh_token = rotated;
        save(service, &account)?;
    }
    Ok(grant.access_token)
}
