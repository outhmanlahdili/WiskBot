use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use reqwest::Url;

use crate::error::CoreError;
use crate::models::{BotConfig, CURRENT_SCHEMA_VERSION};

const MAX_BOT_ID_LEN: usize = 48;
pub const MAX_CONFIG_BYTES: usize = 256 * 1024;
pub const MAX_MARKDOWN_BYTES: usize = 2 * 1024 * 1024;
const MAX_ROUTINES: usize = 100;

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Converts user display text into a safe lowercase slug.
pub fn sanitize_bot_id(input: &str) -> Result<String, CoreError> {
    let trimmed = input.trim().to_lowercase();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidBotId {
            id: input.to_string(),
            reason: "Bot ID cannot be empty".to_string(),
        });
    }

    let mut slug = String::with_capacity(trimmed.len().min(MAX_BOT_ID_LEN));
    let mut last_was_sep = false;

    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            last_was_sep = false;
        } else if (ch == '-' || ch == '_' || ch.is_whitespace()) && !slug.is_empty() && !last_was_sep
        {
            slug.push('-');
            last_was_sep = true;
        }

        if slug.len() >= MAX_BOT_ID_LEN {
            break;
        }
    }

    let cleaned = slug.trim_matches(|c| c == '-' || c == '_').to_string();
    if cleaned.is_empty() {
        return Err(CoreError::InvalidBotId {
            id: input.to_string(),
            reason: "Bot name must include at least one ASCII letter or digit (or provide a custom Folder ID)".to_string(),
        });
    }

    validate_bot_id(&cleaned)?;
    Ok(cleaned)
}

/// Strictly validates an existing or explicitly requested `<bot_id>` to prevent path traversal or OS issues.
pub fn validate_bot_id(id: &str) -> Result<(), CoreError> {
    if id.is_empty() {
        return Err(CoreError::InvalidBotId {
            id: id.to_string(),
            reason: "Bot ID cannot be empty".to_string(),
        });
    }

    if id.len() > MAX_BOT_ID_LEN {
        return Err(CoreError::InvalidBotId {
            id: id.to_string(),
            reason: format!("Bot ID must be at most {MAX_BOT_ID_LEN} characters"),
        });
    }

    if id == "." || id == ".." || id.contains("..") || id.contains('/') || id.contains('\\') {
        return Err(CoreError::InvalidBotId {
            id: id.to_string(),
            reason: "Bot ID cannot contain path separators or traversal segments".to_string(),
        });
    }

    let Some(first) = id.chars().next() else {
        return Err(CoreError::InvalidBotId {
            id: id.to_string(),
            reason: "Bot ID cannot be empty".to_string(),
        });
    };

    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return Err(CoreError::InvalidBotId {
            id: id.to_string(),
            reason: "Bot ID must start with a lowercase letter or digit".to_string(),
        });
    }

    if id.ends_with('-') || id.ends_with('_') {
        return Err(CoreError::InvalidBotId {
            id: id.to_string(),
            reason: "Bot ID cannot end with '-' or '_'".to_string(),
        });
    }

    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(CoreError::InvalidBotId {
            id: id.to_string(),
            reason: "Bot ID may only contain lowercase letters, digits, '-', and '_'".to_string(),
        });
    }

    if WINDOWS_RESERVED_NAMES.contains(&id) {
        return Err(CoreError::InvalidBotId {
            id: id.to_string(),
            reason: "Bot ID uses a reserved OS filename".to_string(),
        });
    }

    Ok(())
}

/// Resolves `bots_dir/<bot_id>` safely after validating the bot ID.
pub fn safe_bot_dir(bots_dir: &Path, bot_id: &str) -> Result<PathBuf, CoreError> {
    validate_bot_id(bot_id)?;
    Ok(bots_dir.join(bot_id))
}

/// Returns true if a Windows reparse tag is a non-name-surrogate OneDrive / Cloud Files placeholder
/// (not a symlink, NTFS junction, AppExecLink, or mount point redirect).
#[cfg(any(windows, test))]
pub(crate) fn is_onedrive_cloud_reparse_tag(tag: u32) -> bool {
    const IO_REPARSE_TAG_NAME_SURROGATE_BIT: u32 = 0x2000_0000;
    const IO_REPARSE_TAG_CLOUD_MASK: u32 = 0xFFFF_0FFF;
    const IO_REPARSE_TAG_CLOUD: u32 = 0x9000_001A;
    const IO_REPARSE_TAG_ONEDRIVE: u32 = 0x8000_0021;
    (tag & IO_REPARSE_TAG_NAME_SURROGATE_BIT) == 0
        && ((tag & IO_REPARSE_TAG_CLOUD_MASK) == IO_REPARSE_TAG_CLOUD
            || tag == IO_REPARSE_TAG_ONEDRIVE)
}

#[cfg(windows)]
fn query_windows_reparse_tag(path: &Path) -> Option<u32> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct FileAttributeTagInfo {
        file_attributes: u32,
        reparse_tag: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *const c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: *mut c_void,
        ) -> *mut c_void;
        fn GetFileInformationByHandleEx(
            h_file: *mut c_void,
            file_information_class: i32,
            lp_file_information: *mut c_void,
            dw_buffer_size: u32,
        ) -> i32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    const FILE_SHARE_ALL: u32 = 0x0000_0001 | 0x0000_0002 | 0x0000_0004;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_ATTRIBUTE_TAG_INFO_CLASS: i32 = 9;
    let invalid_handle = (-1isize) as *mut c_void;

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            0,
            FILE_SHARE_ALL,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        );
        if handle == invalid_handle || handle.is_null() {
            return None;
        }
        let mut info = FileAttributeTagInfo {
            file_attributes: 0,
            reparse_tag: 0,
        };
        let ok = GetFileInformationByHandleEx(
            handle,
            FILE_ATTRIBUTE_TAG_INFO_CLASS,
            (&mut info as *mut FileAttributeTagInfo).cast::<c_void>(),
            std::mem::size_of::<FileAttributeTagInfo>() as u32,
        );
        let _ = CloseHandle(handle);
        if ok == 0 {
            None
        } else {
            Some(info.reparse_tag)
        }
    }
}

/// Checks whether metadata represents a symlink or (on Windows) an NTFS junction / reparse point.
pub fn is_symlink_or_reparse_metadata(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }

    false
}

/// Checks whether `path` is a symlink or unsafe reparse point, while allowing Windows OneDrive /
/// Cloud Filter placeholder tags (so folders inside OneDrive Desktop/Bureau work safely).
pub fn is_symlink_or_reparse_path(path: &Path, meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return match query_windows_reparse_tag(path) {
                Some(tag) => !is_onedrive_cloud_reparse_tag(tag),
                None => true,
            };
        }
    }
    #[cfg(not(windows))]
    let _ = path;

    false
}

/// Rejects symlinks and Windows NTFS junctions/reparse points if the path exists
/// (while permitting OneDrive Cloud Filter placeholders).
pub fn reject_symlink_or_reparse(path: &Path) -> Result<(), CoreError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse_path(path, &meta) {
                return Err(CoreError::Validation(format!(
                    "Symlinks and NTFS junctions are not allowed in bot workspace: '{}'",
                    path.to_string_lossy()
                )));
            }
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(CoreError::Io {
            path: path.to_string_lossy().to_string(),
            source,
        }),
    }
}

/// Confirms an existing bot directory is not a symlink/reparse point and resolves strictly inside `bots_dir`.
pub fn ensure_contained_bot_dir(
    bots_dir: &Path,
    bot_dir: &Path,
    bot_id: &str,
) -> Result<(), CoreError> {
    reject_symlink_or_reparse(bot_dir)?;

    let meta = match fs::symlink_metadata(bot_dir) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(CoreError::BotNotFound(bot_id.to_string()));
        }
        Err(source) => {
            return Err(CoreError::Io {
                path: bot_dir.to_string_lossy().to_string(),
                source,
            });
        }
    };

    if !meta.file_type().is_dir() {
        return Err(CoreError::BotNotFound(bot_id.to_string()));
    }

    let canonical_root = fs::canonicalize(bots_dir).map_err(|source| CoreError::Io {
        path: bots_dir.to_string_lossy().to_string(),
        source,
    })?;
    let canonical_bot = fs::canonicalize(bot_dir).map_err(|source| CoreError::Io {
        path: bot_dir.to_string_lossy().to_string(),
        source,
    })?;

    if canonical_bot.parent() != Some(canonical_root.as_path()) {
        return Err(CoreError::Validation(format!(
            "Bot directory '{}' resolves outside the workspace bots directory",
            bot_id
        )));
    }

    Ok(())
}

/// Validates a model identifier, preventing URL path/query injection on Gemini and malformed IDs elsewhere.
pub fn validate_model_id(provider: &str, model_id: &str) -> Result<(), CoreError> {
    let trimmed = model_id.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation("Model ID cannot be empty".to_string()));
    }
    if trimmed.len() > 160 {
        return Err(CoreError::Validation(
            "Model ID must be at most 160 characters".to_string(),
        ));
    }
    if trimmed.contains("..")
        || trimmed.contains('\\')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('%')
        || trimmed.contains('@')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(CoreError::Validation(
            "Model ID contains disallowed characters or whitespace".to_string(),
        ));
    }

    if provider == "google_ai_studio" {
        let stripped = trimmed.strip_prefix("models/").unwrap_or(trimmed);
        let Some(first) = stripped.chars().next() else {
            return Err(CoreError::Validation("Gemini model ID cannot be empty".to_string()));
        };
        if !first.is_ascii_alphanumeric()
            || stripped.len() > 128
            || !stripped
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(CoreError::Validation(
                "Gemini model ID may only contain ASCII letters, digits, '.', '_', and '-'".to_string(),
            ));
        }
    } else {
        if trimmed.starts_with('/') || trimmed.ends_with('/') || trimmed.contains("//") {
            return Err(CoreError::Validation(
                "Model ID cannot start/end with '/' or contain '//'".to_string(),
            ));
        }
        if !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '/' | '-'))
        {
            return Err(CoreError::Validation(
                "Model ID contains unsupported characters".to_string(),
            ));
        }
    }

    Ok(())
}

/// Validates semantic, safety, and size constraints on a `BotConfig`.
pub fn validate_bot_config(cfg: &BotConfig) -> Result<(), CoreError> {
    validate_bot_id(&cfg.id)?;

    if cfg.schema_version == 0 || cfg.schema_version > CURRENT_SCHEMA_VERSION {
        return Err(CoreError::Validation(format!(
            "Unsupported schema_version {} (supported: 1..={CURRENT_SCHEMA_VERSION})",
            cfg.schema_version
        )));
    }

    validate_single_line_field("Bot name", &cfg.name, 1, 120)?;
    validate_single_line_field("Role", &cfg.role, 1, 160)?;
    validate_single_line_field("Avatar ID", &cfg.avatar_id, 1, 64)?;

    if cfg.description.chars().count() > 2000 {
        return Err(CoreError::Validation(
            "Description must be at most 2000 characters".to_string(),
        ));
    }
    if cfg.description.chars().any(|c| c == '\0') {
        return Err(CoreError::Validation(
            "Description cannot contain null bytes".to_string(),
        ));
    }

    let inheriting_empty = cfg.model.inherit_workspace_default
        && cfg.model.provider.trim().is_empty()
        && cfg.model.model_id.trim().is_empty();
    if !inheriting_empty {
        validate_single_line_field("Model provider", &cfg.model.provider, 1, 120)?;
        validate_model_id(&cfg.model.provider, &cfg.model.model_id)?;
    }

    if !cfg.model.temperature.is_finite() || !(0.0..=2.0).contains(&cfg.model.temperature) {
        return Err(CoreError::Validation(
            "Model temperature must be between 0.0 and 2.0".to_string(),
        ));
    }

    if cfg.model.context_window < 1024 || cfg.model.context_window > 2_000_000 {
        return Err(CoreError::Validation(
            "Model context_window must be between 1024 and 2000000 tokens".to_string(),
        ));
    }

    if let Some(url) = cfg.model.base_url.as_deref() {
        validate_base_url(url)?;
    }

    if let Some(root) = cfg.permissions.allowed_root.as_deref() {
        let trimmed = root.trim();
        if trimmed.len() > 1024 || trimmed.chars().any(|c| c.is_control()) {
            return Err(CoreError::Validation(
                "Allowed workspace folder path is invalid or too long".to_string(),
            ));
        }
    }

    if cfg.schedule.routines.len() > MAX_ROUTINES {
        return Err(CoreError::Validation(format!(
            "Schedule may contain at most {MAX_ROUTINES} routines"
        )));
    }

    let mut seen_routine_ids = std::collections::HashSet::new();
    for routine in &cfg.schedule.routines {
        crate::schedule::validate_routine(routine)?;
        if !seen_routine_ids.insert(routine.id.trim().to_string()) {
            return Err(CoreError::Validation(format!(
                "Duplicate routine ID '{}'",
                routine.id
            )));
        }
    }

    Ok(())
}

pub fn validate_markdown_size(content: &str, file: &str) -> Result<(), CoreError> {
    if content.len() > MAX_MARKDOWN_BYTES {
        return Err(CoreError::Validation(format!(
            "{file} exceeds maximum allowed size of {} KiB",
            MAX_MARKDOWN_BYTES / 1024
        )));
    }
    Ok(())
}

pub(crate) fn validate_single_line_field(
    label: &str,
    value: &str,
    min_chars: usize,
    max_chars: usize,
) -> Result<(), CoreError> {
    let trimmed = value.trim();
    let count = trimmed.chars().count();
    if count < min_chars {
        return Err(CoreError::Validation(format!("{label} cannot be empty")));
    }
    if count > max_chars {
        return Err(CoreError::Validation(format!(
            "{label} must be at most {max_chars} characters"
        )));
    }
    if value.chars().any(|c| c.is_control()) {
        return Err(CoreError::Validation(format!(
            "{label} cannot contain control characters or newlines"
        )));
    }
    Ok(())
}

/// Validates a model provider `base_url` with `Url::parse` to prevent SSRF, userinfo leaks, and malformed paths.
pub fn validate_base_url(raw: &str) -> Result<(), CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.len() > 512
        || trimmed.contains('\\')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(CoreError::Validation(
            "Model base_url is invalid or too long".to_string(),
        ));
    }

    let parsed = Url::parse(trimmed).map_err(|_| {
        CoreError::Validation("Model base_url must be a valid http(s) URL".to_string())
    })?;

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(CoreError::Validation(
            "Model base_url cannot embed username/password credentials".to_string(),
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(CoreError::Validation(
            "Model base_url cannot contain query parameters or fragments".to_string(),
        ));
    }

    let Some(host) = parsed.host_str() else {
        return Err(CoreError::Validation(
            "Model base_url must include a valid host".to_string(),
        ));
    };

    let host_unbracketed = host.trim_start_matches('[').trim_end_matches(']');
    let is_loopback = host_unbracketed.eq_ignore_ascii_case("localhost")
        || host_unbracketed
            .parse::<IpAddr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(false);

    match parsed.scheme() {
        "https" => {
            if let Ok(ip) = host_unbracketed.parse::<IpAddr>() {
                if is_blocked_remote_ip(ip) {
                    return Err(CoreError::Validation(
                        "Model base_url cannot target link-local, metadata, or unspecified IP addresses".to_string(),
                    ));
                }
            }
        }
        "http" => {
            if !is_loopback {
                return Err(CoreError::Validation(
                    "Plain http:// base_url is only allowed for localhost/127.0.0.1/[::1]; use https:// for remote endpoints".to_string(),
                ));
            }
        }
        _ => {
            return Err(CoreError::Validation(
                "Model base_url must start with https:// (or http:// for localhost)".to_string(),
            ));
        }
    }

    Ok(())
}

fn is_blocked_remote_ip(ip: IpAddr) -> bool {
    if ip.is_unspecified() || ip.is_multicast() {
        return true;
    }
    match ip {
        IpAddr::V4(v4) => v4.is_link_local() || v4.is_broadcast(),
        IpAddr::V6(v6) => {
            let seg0 = v6.segments()[0];
            (seg0 & 0xffc0) == 0xfe80 // fe80::/10 link-local
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onedrive_cloud_reparse_tags_allowed_and_redirects_blocked() {
        assert!(is_onedrive_cloud_reparse_tag(0x9000_001A));
        assert!(is_onedrive_cloud_reparse_tag(0x9000_101A));
        assert!(is_onedrive_cloud_reparse_tag(0x9000_601A));
        assert!(is_onedrive_cloud_reparse_tag(0x8000_0021));
        assert!(!is_onedrive_cloud_reparse_tag(0xA000_000C)); // symlink
        assert!(!is_onedrive_cloud_reparse_tag(0xA000_0003)); // junction
        assert!(!is_onedrive_cloud_reparse_tag(0xA000_001D)); // WSL symlink
        assert!(!is_onedrive_cloud_reparse_tag(0x8000_001B)); // AppExecLink
        assert!(!is_onedrive_cloud_reparse_tag(0));
    }
}
