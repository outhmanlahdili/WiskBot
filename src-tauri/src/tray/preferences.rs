use std::{ffi::OsString, io, path::Path};
use winreg::{
    enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE},
    RegKey,
};

const SETTINGS: &str = r"Software\WiskBot";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "WiskBot";

fn optional<T>(value: io::Result<T>) -> io::Result<Option<T>> {
    match value {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

pub fn enabled(name: &str) -> io::Result<bool> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    Ok(optional(
        user.open_subkey(SETTINGS)
            .and_then(|key| key.get_value::<u32, _>(name)),
    )?
    .unwrap_or(1)
        != 0)
}

pub fn set(name: &str, enabled: bool) -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(SETTINGS)?;
    key.set_value(name, &u32::from(enabled))
}

fn command(exe: &Path) -> OsString {
    let mut value = OsString::from("\"");
    value.push(exe);
    value.push("\" --background");
    value
}

// Never replace another program's entry or a manually customized command.
fn matches_entry(value: Option<OsString>, exe: &Path) -> io::Result<bool> {
    match value {
        None => Ok(false),
        Some(v) if v == command(exe) => Ok(true),
        Some(_) => Err(io::Error::new(io::ErrorKind::AlreadyExists,
            "A different WiskBot startup entry exists. Review it in Windows before changing this setting.")),
    }
}

pub fn startup(change: Option<bool>) -> io::Result<bool> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let exe = std::env::current_exe()?;
    let key = if change.is_some() {
        user.create_subkey_with_flags(RUN, KEY_QUERY_VALUE | KEY_SET_VALUE)?
            .0
    } else if let Some(key) = optional(user.open_subkey(RUN))? {
        key
    } else {
        return Ok(false);
    };
    let current = matches_entry(optional(key.get_value(NAME))?, &exe)?;
    match change {
        Some(true) if !current => key.set_value(NAME, &command(&exe))?,
        Some(false) if current => key.delete_value(NAME)?,
        _ => {}
    }
    Ok(change.unwrap_or(current))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_is_opt_in_and_preserves_foreign_entries() {
        let path = Path::new(r"C:\Program Files\WiskBot\wiskbot.exe");
        assert!(!matches_entry(None, path).unwrap());
        assert_eq!(
            command(path),
            r#""C:\Program Files\WiskBot\wiskbot.exe" --background"#
        );
        assert!(matches_entry(Some(command(path)), path).unwrap());
        assert!(matches_entry(Some("custom.exe".into()), path).is_err());
    }
}
