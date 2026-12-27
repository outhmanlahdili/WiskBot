//! GitHub Device Flow OAuth (RFC 8628) — zero client_secret, zero server, 100% local.
use super::{client, entry, validate, Result};
use crate::{connectors::update_meta, AppState};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::Duration;
use tauri::State;
use tokio_util::sync::CancellationToken;

const DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
const ACCESS_TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const USER_URL: &str = "https://api.github.com/user";
const REPOS_URL: &str = "https://api.github.com/user/repos?per_page=50&sort=updated&affiliation=owner,collaborator";
const KEYRING_SERVICE: &str = "WiskBot.GitHub";
const CLIENT_ID_KEY: &str = "oauth_client_id";
const ACCOUNT_TOKEN_KEY: &str = "oauth_account_token";

static DEVICE_CANCEL: Mutex<Option<CancellationToken>> = Mutex::new(None);

#[derive(Clone, Debug, Serialize)]
pub struct GitHubOAuthAppStatus {
    pub configured: bool,
    pub from_env: bool,
    pub client_id_preview: Option<String>,
    pub account_login: Option<String>,
    pub has_account_token: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceFlowStart {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct GitHubRepoItem {
    pub full_name: String,
    pub description: Option<String>,
    pub private: bool,
}

fn client_id_entry() -> Result<keyring::Entry> {
    keyring::Entry::new(KEYRING_SERVICE, CLIENT_ID_KEY)
        .map_err(|_| "Could not open Windows Credential Manager.".into())
}

fn account_token_entry() -> Result<keyring::Entry> {
    keyring::Entry::new(KEYRING_SERVICE, ACCOUNT_TOKEN_KEY)
        .map_err(|_| "Could not open Windows Credential Manager.".into())
}

fn env_client_id() -> Option<String> {
    std::env::var("WISKBOT_GITHUB_CLIENT_ID")
        .ok()
        .or_else(|| option_env!("WISKBOT_GITHUB_CLIENT_ID").map(str::to_owned))
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn load_client_id() -> Result<(Option<String>, bool)> {
    if let Ok(saved) = client_id_entry()?.get_password() {
        let trimmed = saved.trim().to_owned();
        if !trimmed.is_empty() {
            return Ok((Some(trimmed), false));
        }
    }
    if let Some(id) = env_client_id() {
        return Ok((Some(id), true));
    }
    Ok((None, false))
}

fn validate_client_id(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 8
        || trimmed.len() > 128
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("Enter a valid GitHub OAuth App Client ID (e.g. Ov23li…).".into());
    }
    Ok(trimmed.to_owned())
}

fn mask_id(id: &str) -> String {
    let head: String = id.chars().take(8).collect();
    if id.chars().count() > 8 {
        format!("{head}…")
    } else {
        head
    }
}

pub(super) fn load_account_token() -> Option<String> {
    account_token_entry()
        .ok()?
        .get_password()
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

pub(super) fn load_repo_or_account_token(repo: &str) -> Option<String> {
    if validate(repo).is_ok() {
        if let Some(repo_tok) = entry(repo)
            .ok()
            .and_then(|e| e.get_password().ok())
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
        {
            return Some(repo_tok);
        }
    }
    load_account_token()
}

#[tauri::command]
pub fn github_oauth_app_status(state: State<'_, AppState>) -> Result<GitHubOAuthAppStatus> {
    let (id, from_env) = load_client_id()?;
    let meta = crate::connectors::load_meta(&state.data_dir).unwrap_or_default();
    let has_account_token = load_account_token().is_some();
    Ok(GitHubOAuthAppStatus {
        configured: id.is_some(),
        from_env,
        client_id_preview: id.as_deref().map(mask_id),
        account_login: if has_account_token {
            meta.github_account
        } else {
            None
        },
        has_account_token,
    })
}

#[tauri::command]
pub fn github_oauth_app_save(
    state: State<'_, AppState>,
    client_id: String,
) -> Result<GitHubOAuthAppStatus> {
    let valid = validate_client_id(&client_id)?;
    client_id_entry()?
        .set_password(&valid)
        .map_err(|_| "Could not save GitHub OAuth Client ID.".to_string())?;
    github_oauth_app_status(state)
}

#[tauri::command]
pub fn github_oauth_app_clear(state: State<'_, AppState>) -> Result<GitHubOAuthAppStatus> {
    match client_id_entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(_) => return Err("Could not clear GitHub OAuth Client ID.".into()),
    }
    github_oauth_app_status(state)
}

#[tauri::command]
pub fn github_device_cancel() -> Result<()> {
    if let Ok(mut guard) = DEVICE_CANCEL.lock() {
        if let Some(tok) = guard.take() {
            tok.cancel();
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn github_device_start(client_id: Option<String>) -> Result<DeviceFlowStart> {
    let cid = match client_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let valid = validate_client_id(raw)?;
            client_id_entry()?
                .set_password(&valid)
                .map_err(|_| "Could not save GitHub OAuth Client ID.".to_string())?;
            valid
        }
        None => load_client_id()?.0.ok_or(
            "Enter a GitHub OAuth App Client ID with Device Flow enabled first.".to_string(),
        )?,
    };

    let http = client()?;
    let resp = http
        .post(DEVICE_CODE_URL)
        .header("Accept", "application/json")
        .form(&[("client_id", cid.as_str()), ("scope", "public_repo")])
        .send()
        .await
        .map_err(|_| "Could not reach GitHub OAuth.")?;

    if !resp.status().is_success() {
        return Err(format!(
            "GitHub returned {}. Make sure Device Flow is enabled on your OAuth App.",
            resp.status()
        ));
    }

    #[derive(Deserialize)]
    struct RawDeviceResp {
        device_code: Option<String>,
        user_code: Option<String>,
        verification_uri: Option<String>,
        expires_in: Option<u64>,
        interval: Option<u64>,
        error_description: Option<String>,
        error: Option<String>,
    }

    let raw: RawDeviceResp = resp
        .json()
        .await
        .map_err(|_| "Unexpected response from GitHub Device Flow.")?;
    if let Some(err) = raw.error {
        return Err(raw
            .error_description
            .unwrap_or_else(|| format!("GitHub Device Flow error: {err}")));
    }

    let device_code = raw
        .device_code
        .filter(|s| !s.is_empty())
        .ok_or("GitHub did not return a device code.")?;
    let user_code = raw
        .user_code
        .filter(|s| !s.is_empty())
        .ok_or("GitHub did not return a user code.")?;
    let verification_uri = raw
        .verification_uri
        .filter(|s| s.starts_with("https://github.com/"))
        .unwrap_or_else(|| "https://github.com/login/device".into());

    let _ = crate::commands::open_external_url(verification_uri.clone()).await;

    Ok(DeviceFlowStart {
        device_code,
        user_code,
        verification_uri,
        expires_in: raw.expires_in.unwrap_or(900),
        interval: raw.interval.unwrap_or(5).clamp(3, 30),
    })
}

#[tauri::command]
pub async fn github_device_poll(
    state: State<'_, AppState>,
    device_code: String,
    interval: Option<u64>,
) -> Result<String> {
    let cid = load_client_id()?
        .0
        .ok_or("GitHub OAuth App Client ID is missing.")?;

    let cancel = CancellationToken::new();
    if let Ok(mut guard) = DEVICE_CANCEL.lock() {
        if let Some(prev) = guard.replace(cancel.clone()) {
            prev.cancel();
        }
    }

    let http = client()?;
    let mut wait_secs = interval.unwrap_or(5).clamp(3, 30);

    #[derive(Deserialize)]
    struct TokenResp {
        access_token: Option<String>,
        error: Option<String>,
        error_description: Option<String>,
        interval: Option<u64>,
    }

    let token_res: Result<String> = async {
        for _ in 0..90 {
            tokio::select! {
                _ = cancel.cancelled() => return Err("GitHub sign-in cancelled.".into()),
                _ = tokio::time::sleep(Duration::from_secs(wait_secs)) => {}
            }

            let resp = http
                .post(ACCESS_TOKEN_URL)
                .header("Accept", "application/json")
                .form(&[
                    ("client_id", cid.as_str()),
                    ("device_code", device_code.trim()),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ])
                .send()
                .await
                .map_err(|_| "Could not reach GitHub while waiting for authorization.")?;

            let body: TokenResp = resp
                .json()
                .await
                .map_err(|_| "Unexpected response from GitHub.")?;

            if let Some(tok) = body.access_token.filter(|s| !s.trim().is_empty()) {
                return Ok(tok);
            }

            match body.error.as_deref() {
                Some("authorization_pending") => continue,
                Some("slow_down") => {
                    wait_secs = body.interval.unwrap_or(wait_secs + 5).clamp(5, 30);
                    continue;
                }
                Some("expired_token") => {
                    return Err("GitHub code expired. Click Sign in with GitHub again.".into());
                }
                Some("access_denied") => {
                    return Err("GitHub sign-in was cancelled in the browser.".into());
                }
                Some(other) => {
                    return Err(body
                        .error_description
                        .unwrap_or_else(|| format!("GitHub sign-in failed: {other}")));
                }
                None => continue,
            }
        }
        Err("GitHub sign-in timed out. Try again.".into())
    }
    .await;

    if let Ok(mut guard) = DEVICE_CANCEL.lock() {
        guard.take();
    }

    let access_token = token_res?;
    account_token_entry()?
        .set_password(&access_token)
        .map_err(|_| "Could not save GitHub token in Windows Credential Manager.")?;

    // Fetch login name for clear UI identity.
    #[derive(Deserialize)]
    struct GhUser {
        login: Option<String>,
    }
    let login = match http.get(USER_URL).bearer_auth(&access_token).send().await {
        Ok(r) if r.status().is_success() => r
            .json::<GhUser>()
            .await
            .ok()
            .and_then(|u| u.login)
            .filter(|s| !s.trim().is_empty()),
        _ => None,
    };

    let _ = update_meta(&state.data_dir, |m| {
        m.github_account = login.clone();
        Ok(())
    });

    Ok(login.unwrap_or_else(|| "GitHub user".into()))
}

#[tauri::command]
pub async fn github_sign_out(state: State<'_, AppState>) -> Result<()> {
    let acc_tok = load_account_token();
    match account_token_entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(_) => return Err("Could not remove GitHub account token.".into()),
    }
    // Remove any legacy copied account token stored in the currently watched repo entry.
    if let (Some(tok), Ok(Some(w))) = (acc_tok, super::load(&state.data_dir)) {
        if let Ok(repo_entry) = entry(&w.repo) {
            if repo_entry
                .get_password()
                .ok()
                .is_some_and(|saved| saved.trim() == tok)
            {
                let _ = repo_entry.delete_credential();
            }
        }
    }
    update_meta(&state.data_dir, |m| {
        m.github_account = None;
        Ok(())
    })?;
    Ok(())
}

#[tauri::command]
pub async fn github_list_repos(state: State<'_, AppState>) -> Result<Vec<GitHubRepoItem>> {
    let tok = load_account_token()
        .or_else(|| {
            super::load(&state.data_dir)
                .ok()
                .flatten()
                .and_then(|w| entry(&w.repo).ok()?.get_password().ok())
                .filter(|t| !t.trim().is_empty())
        })
        .ok_or("Sign in with GitHub or save a token first to browse repositories.")?;

    let resp = client()?
        .get(REPOS_URL)
        .bearer_auth(tok)
        .send()
        .await
        .map_err(|_| "Could not reach GitHub.")?;
    if !resp.status().is_success() {
        return Err(format!("GitHub returned {}.", resp.status()));
    }
    #[derive(Deserialize)]
    struct RawRepo {
        full_name: String,
        description: Option<String>,
        private: Option<bool>,
    }
    let rows: Vec<RawRepo> = resp
        .json()
        .await
        .map_err(|_| "Unexpected repository list response.")?;
    Ok(rows
        .into_iter()
        .filter(|r| !r.private.unwrap_or(false))
        .take(50)
        .map(|r| GitHubRepoItem {
            full_name: r.full_name,
            description: r.description.map(|d| d.chars().take(120).collect()),
            private: r.private.unwrap_or(false),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_masks_github_client_id() {
        assert!(validate_client_id("Ov23liAbCdEf1234").is_ok());
        assert!(validate_client_id("short").is_err());
        assert!(validate_client_id("bad id!").is_err());
        assert_eq!(mask_id("Ov23liAbCdEf1234"), "Ov23liAb…");
    }
}
