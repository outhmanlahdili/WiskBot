use std::fs;
use std::path::{Path, PathBuf};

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
pub fn ensure_contained_bot_dir(bots_dir: &Path, bot_dir: &Path, bot_id: &str) -> Result<(), CoreError> {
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
    validate_single_line_field("Model ID", &cfg.model.model_id, 1, 160)?;

    if !cfg.model.temperature.is_finite() || !(0.0..=2.0).contains(&cfg.model.temperature) {
        return Err(CoreError::Validation(
            "Model temperature must be between 0.0 and 2.0".to_string(),
        ));
    }

    if let Some(url) = cfg.model.base_url.as_deref() {
        validate_base_url(url)?;
    }

    if cfg.schedule.routines.len() > MAX_ROUTINES {
        return Err(CoreError::Validation(format!(
            "Schedule may contain at most {MAX_ROUTINES} routines"
        )));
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

fn validate_base_url(raw: &str) -> Result<(), CoreError> {
    let url = raw.trim();
    if url.is_empty() {
        return Ok(());
    }
    if url.len() > 512 || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(CoreError::Validation(
            "Model base_url is invalid or too long".to_string(),
        ));
    }

    let after_scheme = if let Some(rest) = url.strip_prefix("https://") {
        rest
    } else if let Some(rest) = url.strip_prefix("http://") {
        let host_port = rest.split('/').next().unwrap_or("");
        let is_loopback = host_port.eq_ignore_ascii_case("localhost")
            || host_port.starts_with("localhost:")
            || host_port == "127.0.0.1"
            || host_port.starts_with("127.0.0.1:")
            || host_port == "[::1]"
            || host_port.starts_with("[::1]:");
        if !is_loopback {
            return Err(CoreError::Validation(
                "Plain http:// base_url is only allowed for localhost/127.0.0.1/[::1]; use https:// for remote endpoints".to_string(),
            ));
        }
        rest
    } else {
        return Err(CoreError::Validation(
            "Model base_url must start with https:// (or http:// for localhost)".to_string(),
        ));
    };

    let authority = after_scheme.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(CoreError::Validation(
            "Model base_url must include a valid host and cannot embed credentials".to_string(),
        ));
    }

    Ok(())
}
