use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use reqwest::Url;

use crate::error::CoreError;
use crate::models::{BotConfig, RoomConfig, ToolPermissions, CURRENT_SCHEMA_VERSION};

const MAX_BOT_ID_LEN: usize = 48;
const MAX_ROOM_ID_LEN: usize = 48;
pub const MAX_CONFIG_BYTES: usize = 256 * 1024;
pub const MAX_ROOM_CONFIG_BYTES: usize = 128 * 1024;
pub const MAX_MARKDOWN_BYTES: usize = 2 * 1024 * 1024;
const MAX_ROUTINES: usize = 100;
const MAX_ROOM_MEMBERS: usize = 24;

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Converts user display text into a safe lowercase slug.
pub fn sanitize_bot_id(input: &str) -> Result<String, CoreError> {
    slugify_folder_id(input, "Bot", MAX_BOT_ID_LEN)
        .map_err(|reason| CoreError::InvalidBotId { id: input.to_string(), reason })
}

/// Strictly validates an existing or explicitly requested `<bot_id>` to prevent path traversal or OS issues.
pub fn validate_bot_id(id: &str) -> Result<(), CoreError> {
    check_folder_id(id, "Bot", MAX_BOT_ID_LEN)
        .map_err(|reason| CoreError::InvalidBotId { id: id.to_string(), reason })
}

/// Converts user display text into a safe lowercase room folder slug.
pub fn sanitize_room_id(input: &str) -> Result<String, CoreError> {
    slugify_folder_id(input, "Room", MAX_ROOM_ID_LEN)
        .map_err(|reason| CoreError::InvalidRoomId { id: input.to_string(), reason })
}

/// Strictly validates a `<room_id>` folder name to prevent path traversal or OS issues.
pub fn validate_room_id(id: &str) -> Result<(), CoreError> {
    check_folder_id(id, "Room", MAX_ROOM_ID_LEN)
        .map_err(|reason| CoreError::InvalidRoomId { id: id.to_string(), reason })
}

fn slugify_folder_id(input: &str, noun: &str, max_len: usize) -> Result<String, String> {
    let trimmed = input.trim().to_lowercase();
    if trimmed.is_empty() {
        return Err(format!("{noun} ID cannot be empty"));
    }

    let mut slug = String::with_capacity(trimmed.len().min(max_len));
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

        if slug.len() >= max_len {
            break;
        }
    }

    let cleaned = slug.trim_matches(|c| c == '-' || c == '_').to_string();
    if cleaned.is_empty() {
        return Err(format!(
            "{noun} name must include at least one ASCII letter or digit (or provide a custom Folder ID)"
        ));
    }

    check_folder_id(&cleaned, noun, max_len)?;
    Ok(cleaned)
}

fn check_folder_id(id: &str, noun: &str, max_len: usize) -> Result<(), String> {
    if id.is_empty() {
        return Err(format!("{noun} ID cannot be empty"));
    }

    if id.len() > max_len {
        return Err(format!("{noun} ID must be at most {max_len} characters"));
    }

    if id == "." || id == ".." || id.contains("..") || id.contains('/') || id.contains('\\') {
        return Err(format!(
            "{noun} ID cannot contain path separators or traversal segments"
        ));
    }

    let Some(first) = id.chars().next() else {
        return Err(format!("{noun} ID cannot be empty"));
    };

    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return Err(format!("{noun} ID must start with a lowercase letter or digit"));
    }

    if id.ends_with('-') || id.ends_with('_') {
        return Err(format!("{noun} ID cannot end with '-' or '_'"));
    }

    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(format!(
            "{noun} ID may only contain lowercase letters, digits, '-', and '_'"
        ));
    }

    if WINDOWS_RESERVED_NAMES.contains(&id) {
        return Err(format!("{noun} ID uses a reserved OS filename"));
    }

    Ok(())
}

/// Resolves `bots_dir/<bot_id>` safely after validating the bot ID.
pub fn safe_bot_dir(bots_dir: &Path, bot_id: &str) -> Result<PathBuf, CoreError> {
    validate_bot_id(bot_id)?;
    Ok(bots_dir.join(bot_id))
}

/// Resolves `rooms_dir/<room_id>` safely after validating the room ID.
pub fn safe_room_dir(rooms_dir: &Path, room_id: &str) -> Result<PathBuf, CoreError> {
    validate_room_id(room_id)?;
    Ok(rooms_dir.join(room_id))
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

/// Rejects symlinks and Windows NTFS junctions/reparse points if the path exists.
pub fn reject_symlink_or_reparse(path: &Path) -> Result<(), CoreError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse_metadata(&meta) {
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
    if !is_plain_child_dir(bot_dir)? {
        return Err(CoreError::BotNotFound(bot_id.to_string()));
    }
    ensure_strictly_inside(
        bots_dir,
        bot_dir,
        &format!("Bot directory '{bot_id}' resolves outside the workspace bots directory"),
    )
}

/// Confirms an existing room directory is not a symlink/reparse point and resolves strictly inside `rooms_dir`.
pub fn ensure_contained_room_dir(
    rooms_dir: &Path,
    room_dir: &Path,
    room_id: &str,
) -> Result<(), CoreError> {
    if !is_plain_child_dir(room_dir)? {
        return Err(CoreError::RoomNotFound(room_id.to_string()));
    }
    ensure_strictly_inside(
        rooms_dir,
        room_dir,
        &format!("Room directory '{room_id}' resolves outside the workspace rooms directory"),
    )
}

/// Returns whether `dir` exists as a plain directory (rejecting symlinks and NTFS junctions).
fn is_plain_child_dir(dir: &Path) -> Result<bool, CoreError> {
    reject_symlink_or_reparse(dir)?;

    let meta = match fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(CoreError::Io {
                path: dir.to_string_lossy().to_string(),
                source,
            });
        }
    };

    Ok(meta.file_type().is_dir())
}

fn ensure_strictly_inside(root: &Path, dir: &Path, message: &str) -> Result<(), CoreError> {
    let canonical_root = fs::canonicalize(root).map_err(|source| CoreError::Io {
        path: root.to_string_lossy().to_string(),
        source,
    })?;
    let canonical_dir = fs::canonicalize(dir).map_err(|source| CoreError::Io {
        path: dir.to_string_lossy().to_string(),
        source,
    })?;

    if canonical_dir.parent() != Some(canonical_root.as_path()) {
        return Err(CoreError::Validation(message.to_string()));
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

    validate_single_line_field("Model provider", &cfg.model.provider, 1, 120)?;
    validate_model_id(&cfg.model.provider, &cfg.model.model_id)?;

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

    validate_tool_permissions(&cfg.permissions)?;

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

/// Validates the scoped tool-permission fields shared by bot configs and room overrides.
pub fn validate_tool_permissions(permissions: &ToolPermissions) -> Result<(), CoreError> {
    if let Some(root) = permissions.allowed_root.as_deref() {
        let trimmed = root.trim();
        if trimmed.len() > 1024 || trimmed.chars().any(|c| c.is_control()) {
            return Err(CoreError::Validation(
                "Allowed workspace folder path is invalid or too long".to_string(),
            ));
        }
    }
    Ok(())
}

pub fn validate_room_name(name: &str) -> Result<(), CoreError> {
    validate_single_line_field("Room name", name, 1, 120)
}

/// Validates semantic, safety, and size constraints on a `RoomConfig`.
///
/// An empty `member_bot_ids` list is accepted here because deleting a member bot may leave a
/// room with no members; `create_room` / `update_room` additionally require at least one member.
pub fn validate_room_config(cfg: &RoomConfig) -> Result<(), CoreError> {
    validate_room_id(&cfg.id)?;

    if cfg.schema_version == 0 || cfg.schema_version > CURRENT_SCHEMA_VERSION {
        return Err(CoreError::Validation(format!(
            "Unsupported room schema_version {} (supported: 1..={CURRENT_SCHEMA_VERSION})",
            cfg.schema_version
        )));
    }

    validate_room_name(&cfg.name)?;

    if cfg.member_bot_ids.len() > MAX_ROOM_MEMBERS {
        return Err(CoreError::Validation(format!(
            "A room may contain at most {MAX_ROOM_MEMBERS} member bots"
        )));
    }

    let mut seen_members = std::collections::HashSet::new();
    for member in &cfg.member_bot_ids {
        validate_bot_id(member)?;
        if !seen_members.insert(member.as_str()) {
            return Err(CoreError::Validation(format!(
                "Duplicate room member bot '{member}'"
            )));
        }
    }

    if let Some(permissions) = cfg.permissions.as_ref() {
        validate_tool_permissions(permissions)?;
    }

    if let Some(speaker) = cfg.last_speaker_bot_id.as_deref() {
        if !cfg.member_bot_ids.iter().any(|member| member == speaker) {
            return Err(CoreError::Validation(format!(
                "last_speaker_bot_id '{speaker}' is not a member of room '{}'",
                cfg.id
            )));
        }
    }

    Ok(())
}

fn validate_single_line_field(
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
