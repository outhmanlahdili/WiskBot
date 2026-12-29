use super::{Result, Service};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_util::sync::CancellationToken;

const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
const CALLBACK: &str = "/oauth/google/callback";
const OAUTH_APP_KEY: &str = "oauth_app";
const TOKEN_SKEW: Duration = Duration::from_secs(60);

struct CachedToken {
    access_token: String,
    expires_at: Instant,
}

static CALENDAR_CANCEL: Mutex<Option<CancellationToken>> = Mutex::new(None);
static GMAIL_CANCEL: Mutex<Option<CancellationToken>> = Mutex::new(None);
static CALENDAR_TOKEN_CACHE: Mutex<Option<CachedToken>> = Mutex::new(None);
static GMAIL_TOKEN_CACHE: Mutex<Option<CachedToken>> = Mutex::new(None);

fn token_cache(service: Service) -> &'static Mutex<Option<CachedToken>> {
    match service {
        Service::Calendar => &CALENDAR_TOKEN_CACHE,
        Service::Gmail => &GMAIL_TOKEN_CACHE,
    }
}

pub(super) fn invalidate_cached_token(service: Service) {
    if let Ok(mut guard) = token_cache(service).lock() {
        *guard = None;
    }
}

fn cache_token(service: Service, token: &str, expires_in_secs: Option<u64>) {
    let ttl = Duration::from_secs(expires_in_secs.unwrap_or(3600).max(120));
    let expires_at = Instant::now() + ttl.saturating_sub(TOKEN_SKEW);
    if let Ok(mut guard) = token_cache(service).lock() {
        *guard = Some(CachedToken {
            access_token: token.to_owned(),
            expires_at,
        });
    }
}

fn read_cached_token(service: Service) -> Option<String> {
    let guard = token_cache(service).lock().ok()?;
    let cached = guard.as_ref()?;
    (Instant::now() < cached.expires_at).then(|| cached.access_token.clone())
}

#[derive(Deserialize, Serialize)]
pub(super) struct OAuthApp {
    pub(super) client_id: String,
    pub(super) client_secret: String,
}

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
    expires_in: Option<u64>,
}

fn cancel_slot(service: Service) -> &'static Mutex<Option<CancellationToken>> {
    match service {
        Service::Calendar => &CALENDAR_CANCEL,
        Service::Gmail => &GMAIL_CANCEL,
    }
}

pub(super) fn cancel_connect(service: Service) {
    if let Ok(mut guard) = cancel_slot(service).lock() {
        if let Some(tok) = guard.take() {
            tok.cancel();
        }
    }
}

fn app_entry() -> Result<keyring::Entry> {
    keyring::Entry::new("WiskBot.Google", OAUTH_APP_KEY)
        .map_err(|_| "Could not open Windows Credential Manager.".into())
}

pub(super) fn validate_oauth_app(client_id: &str, client_secret: &str) -> Result<OAuthApp> {
    let client_id = client_id.trim();
    let client_secret = client_secret.trim();
    if !client_id.ends_with(".apps.googleusercontent.com")
        || client_id.len() > 256
        || client_secret.is_empty()
        || client_secret.len() > 256
    {
        return Err("Enter a valid Google Desktop OAuth client ID and secret.".into());
    }
    Ok(OAuthApp {
        client_id: client_id.to_owned(),
        client_secret: client_secret.to_owned(),
    })
}

pub(super) fn parse_google_oauth_json(raw: &str) -> Result<OAuthApp> {
    let val: serde_json::Value = serde_json::from_str(raw.trim())
        .map_err(|_| "Invalid JSON file. Export your Desktop OAuth client JSON from Google Cloud Console.".to_string())?;
    let section = val
        .get("installed")
        .or_else(|| val.get("web"))
        .unwrap_or(&val);
    let client_id = section
        .get("client_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let client_secret = section
        .get("client_secret")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    validate_oauth_app(client_id, client_secret)
}

pub(super) fn load_oauth_app() -> Result<Option<OAuthApp>> {
    match app_entry()?.get_password() {
        Ok(value) => {
            if let Ok(parsed) = serde_json::from_str::<OAuthApp>(&value) {
                return Ok(Some(parsed));
            }
            return Err("Saved Google OAuth app credentials are invalid. Save them again.".into());
        }
        Err(keyring::Error::NoEntry) => {}
        Err(_) => {
            return Err("Could not read Google OAuth app credentials from Windows Credential Manager.".into());
        }
    }
    // Optional runtime or compile-time built-in OAuth app (never commit secrets to git).
    let env_id = std::env::var("WISKBOT_GOOGLE_CLIENT_ID")
        .ok()
        .or_else(|| option_env!("WISKBOT_GOOGLE_CLIENT_ID").map(str::to_owned));
    let env_secret = std::env::var("WISKBOT_GOOGLE_CLIENT_SECRET")
        .ok()
        .or_else(|| option_env!("WISKBOT_GOOGLE_CLIENT_SECRET").map(str::to_owned));
    if let (Some(id), Some(secret)) = (env_id, env_secret) {
        if let Ok(valid) = validate_oauth_app(&id, &secret) {
            return Ok(Some(valid));
        }
    }
    Ok(None)
}

pub(super) fn save_oauth_app(app: &OAuthApp) -> Result<()> {
    let value = serde_json::to_string(app).map_err(|_| "Could not serialize OAuth app config.")?;
    app_entry()?
        .set_password(&value)
        .map_err(|_| "Could not save Google OAuth app in Windows Credential Manager.".into())
}

pub(super) fn clear_oauth_app() -> Result<()> {
    match app_entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err("Could not remove Google OAuth app credentials.".into()),
    }
}

pub(super) fn mask_client_id(client_id: &str) -> String {
    let trimmed = client_id.trim();
    if let Some(prefix) = trimmed.strip_suffix(".apps.googleusercontent.com") {
        let short: String = prefix.chars().take(12).collect();
        return format!("{short}…apps.googleusercontent.com");
    }
    let short: String = trimmed.chars().take(16).collect();
    format!("{short}…")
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
    invalidate_cached_token(service);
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

fn html_page(ok: bool, title: &str, subtitle: &str) -> String {
    let accent = if ok { "#4d9f46" } else { "#d9534f" };
    let symbol = if ok { "✓" } else { "!" };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title><style>body{{margin:0;min-height:100vh;display:grid;place-items:center;font-family:Inter,-apple-system,Segoe UI,sans-serif;background:#0e0e0f;color:#f5f5f5}}main{{max-width:400px;padding:32px;border-radius:16px;background:#151517;text-align:center}}.badge{{width:44px;height:44px;border-radius:999px;margin:0 auto 16px;display:grid;place-items:center;font-size:20px;font-weight:700;color:#fff;background:{accent}}}h1{{margin:0 0 8px;font-size:20px;font-weight:600}}p{{margin:0;font-size:14px;line-height:1.5;color:#a1a1aa}}</style></head><body><main><div class=\"badge\">{symbol}</div><h1>{title}</h1><p>{subtitle}</p></main></body></html>"
    )
}

async fn exchange(
    client: &Client,
    service: Service,
    params: &[(&str, &str)],
    require_scope: bool,
) -> std::result::Result<TokenResponse, (u16, String)> {
    let response = client
        .post(TOKEN_ENDPOINT)
        .form(params)
        .send()
        .await
        .map_err(|_| (0u16, "Could not reach Google's sign-in service.".to_string()))?;
    let status = response.status();
    if !status.is_success() {
        let code = status.as_u16();
        let body = response.text().await.unwrap_or_default();
        if body.contains("invalid_grant") || code == 401 {
            return Err((
                code,
                "Your Google session expired or was revoked. Click Reconnect in Settings → Connectors.".into(),
            ));
        }
        return Err((
            code,
            format!("Google sign-in returned {status}. Check the Desktop OAuth credentials or reconnect."),
        ));
    }
    let grant: TokenResponse = response
        .json()
        .await
        .map_err(|_| (0u16, "Unexpected Google sign-in response.".to_string()))?;
    let required_scopes = service.required_scopes();
    // Allow incremental/combined scopes across WiskBot's own Google Desktop OAuth app + identity scopes,
    // while still rejecting any unexpected write/admin scope.
    let known_scopes = [
        Service::CALENDAR_READ_SCOPE,
        Service::GMAIL_READ_SCOPE,
        Service::GMAIL_SEND_SCOPE,
        "openid",
        "email",
        "https://www.googleapis.com/auth/userinfo.email",
    ];
    let scope_invalid = match grant.scope.as_deref() {
        Some(scopes) => {
            let parts: Vec<&str> = scopes.split_whitespace().collect();
            required_scopes.iter().any(|req| !parts.contains(req))
                || parts.iter().any(|s| !known_scopes.contains(s))
        }
        None => require_scope,
    };
    if grant.access_token.is_empty() || scope_invalid {
        return Err((
            0u16,
            "Google did not grant the expected WiskBot permissions. Reconnect and approve the request.".into(),
        ));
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

async fn callback(
    listener: TcpListener,
    redirect: &str,
    state: &str,
    cancel: CancellationToken,
) -> Result<String> {
    loop {
        let accepted = tokio::select! {
            _ = cancel.cancelled() => return Err("Google sign-in cancelled.".into()),
            res = listener.accept() => res.map_err(|_| "Google callback could not connect.")?,
        };
        let (mut stream, _) = accepted;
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
        let is_err = get("error").is_some();
        let body = if is_err {
            html_page(
                false,
                "Sign-in not completed",
                "Google authorization was declined or blocked. Return to WiskBot to try again.",
            )
        } else {
            html_page(
                true,
                "Connected to WiskBot",
                "You can close this tab and return to WiskBot.",
            )
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        if is_err {
            return Err("Google authorization was declined or blocked.".into());
        }
        return get("code")
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or("Google did not return an authorization code.".into());
    }
}

fn build_authorize_url(
    client_id: &str,
    redirect: &str,
    scope: &str,
    challenge: &str,
    state: &str,
) -> Result<Url> {
    let mut authorize = Url::parse("https://accounts.google.com/o/oauth2/v2/auth")
        .map_err(|_| "Invalid Google sign-in endpoint.")?;
    authorize
        .query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect)
        .append_pair("response_type", "code")
        .append_pair("scope", scope)
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", challenge)
        .append_pair("state", state)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent");
    // Use RFC 3986 `%20` instead of form-encoded `+` so Google's OAuth consent screen never rejects multi-scope URLs.
    let encoded = authorize.as_str().replace('+', "%20");
    Url::parse(&encoded).map_err(|_| "Invalid Google sign-in URL.".into())
}

pub(super) async fn connect(
    client: &Client,
    service: Service,
    client_id: Option<String>,
    client_secret: Option<String>,
) -> Result<(String, bool)> {
    let app = match (
        client_id.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        client_secret.as_deref().map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (Some(id), Some(secret)) => {
            let validated = validate_oauth_app(id, secret)?;
            save_oauth_app(&validated)?;
            validated
        }
        _ => load_oauth_app()?.ok_or(
            "Save or import your Google Desktop OAuth client first in Settings → Connectors.".to_string(),
        )?,
    };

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
    let authorize = build_authorize_url(&app.client_id, &redirect, service.scope(), &challenge, &state)?;

    let cancel = CancellationToken::new();
    if let Ok(mut guard) = cancel_slot(service).lock() {
        if let Some(prev) = guard.replace(cancel.clone()) {
            prev.cancel();
        }
    }

    let open_res = crate::commands::open_external_url(authorize.into()).await;
    if let Err(err) = open_res {
        cancel_connect(service);
        return Err(err.message);
    }

    let code_res = timeout(
        Duration::from_secs(180),
        callback(listener, &redirect, &state, cancel),
    )
    .await;
    if let Ok(mut guard) = cancel_slot(service).lock() {
        guard.take();
    }
    let code = code_res
        .map_err(|_| "Google sign-in timed out. Try connecting again.")??;

    let grant = exchange(
        client,
        service,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", &app.client_id),
            ("client_secret", &app.client_secret),
            ("code", &code),
            ("code_verifier", &verifier),
            ("redirect_uri", &redirect),
        ],
        true,
    )
    .await
    .map_err(|(_, msg)| msg)?;
    let refresh_token = grant
        .refresh_token
        .filter(|token| !token.is_empty())
        .ok_or("Google did not grant offline access. Reconnect and approve the request.")?;
    save(
        service,
        &Account {
            client_id: app.client_id,
            client_secret: app.client_secret,
            refresh_token,
        },
    )?;
    let can_send = grant
        .scope
        .as_deref()
        .is_some_and(|scopes| scopes.split_whitespace().any(|s| s == Service::GMAIL_SEND_SCOPE));
    cache_token(service, &grant.access_token, grant.expires_in);
    Ok((grant.access_token, can_send))
}

pub(super) async fn access_token(
    client: &Client,
    service: Service,
    data_dir: &std::path::Path,
) -> Result<String> {
    if let Some(cached) = read_cached_token(service) {
        return Ok(cached);
    }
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
    .await
    .map_err(|(code, msg)| {
        if code == 400 || code == 401 {
            invalidate_cached_token(service);
            let _ = crate::connectors::update_meta(data_dir, |m| {
                match service {
                    Service::Calendar => m.google_calendar.needs_reconnect = true,
                    Service::Gmail => m.gmail.needs_reconnect = true,
                }
                Ok(())
            });
        }
        msg
    })?;
    if let Some(rotated) = grant.refresh_token.filter(|token| !token.is_empty()) {
        account.refresh_token = rotated;
        save(service, &account)?;
    }
    let new_can_send = if matches!(service, Service::Gmail) {
        grant.scope.as_deref().map(|scopes| {
            scopes
                .split_whitespace()
                .any(|s| s == Service::GMAIL_SEND_SCOPE)
        })
    } else {
        None
    };
    let current_meta = crate::connectors::load_meta(data_dir).unwrap_or_default();
    let needs_meta_update = match service {
        Service::Calendar => current_meta.google_calendar.needs_reconnect,
        Service::Gmail => {
            current_meta.gmail.needs_reconnect
                || new_can_send.is_some_and(|cs| cs != current_meta.gmail.can_send)
        }
    };
    if needs_meta_update {
        let _ = crate::connectors::update_meta(data_dir, |m| {
            match service {
                Service::Calendar => m.google_calendar.needs_reconnect = false,
                Service::Gmail => {
                    m.gmail.needs_reconnect = false;
                    if let Some(cs) = new_can_send {
                        m.gmail.can_send = cs;
                    }
                }
            }
            Ok(())
        });
    }
    cache_token(service, &grant.access_token, grant.expires_in);
    Ok(grant.access_token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_installed_and_web_google_oauth_json() {
        let raw = r#"{"installed":{"client_id":"12345.apps.googleusercontent.com","client_secret":"sec-abc"}}"#;
        let app = parse_google_oauth_json(raw).unwrap();
        assert_eq!(app.client_id, "12345.apps.googleusercontent.com");
        assert_eq!(app.client_secret, "sec-abc");

        let web = r#"{"web":{"client_id":"98765.apps.googleusercontent.com","client_secret":"sec-xyz"}}"#;
        assert_eq!(parse_google_oauth_json(web).unwrap().client_id, "98765.apps.googleusercontent.com");

        assert!(parse_google_oauth_json(r#"{"installed":{"client_id":"bad.example.com","client_secret":"x"}}"#).is_err());
        assert!(parse_google_oauth_json("not json").is_err());
    }

    #[test]
    fn authorize_url_has_no_plus_encoded_spaces_and_uses_pkce() {
        let url = build_authorize_url(
            "12345.apps.googleusercontent.com",
            "http://127.0.0.1:54321/oauth/google/callback",
            "https://www.googleapis.com/auth/gmail.readonly https://www.googleapis.com/auth/gmail.send",
            "challenge123",
            "state456",
        )
        .unwrap();
        let s = url.as_str();
        assert!(!s.contains('+'), "unexpected '+' in authorize URL: {s}");
        assert!(s.contains("%20"), "expected '%20' between scopes: {s}");
        assert!(s.contains("code_challenge_method=S256"));
        assert!(s.contains("prompt=consent"));
        assert!(s.contains("access_type=offline"));
    }

    #[test]
    fn masks_client_id_without_exposing_full_prefix() {
        assert_eq!(
            mask_client_id("1234567890123456.apps.googleusercontent.com"),
            "123456789012…apps.googleusercontent.com"
        );
    }
}
