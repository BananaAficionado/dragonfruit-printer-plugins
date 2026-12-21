//! Per-printer network passwords.
//!
//! DragonFruit's network panels send only the printer address, so the Halot
//! password lives in a small JSON file the user edits:
//!
//! ```json
//! { "passwords": { "192.168.1.50": "secret", "*": "fallback" } }
//! ```
//!
//! `*` applies to any printer without its own entry. The file is read on every
//! request, so an edit takes effect without restarting DragonFruit.

use std::path::PathBuf;

pub const ENV_OVERRIDE: &str = "DF_HALOT_CONFIG";

/// Where the config file lives on this platform.
pub fn config_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(ENV_OVERRIDE) {
        return Some(PathBuf::from(p));
    }
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }?;
    Some(base.join("dragonfruit-creality-halot").join("printers.json"))
}

/// The password for `host` (address without port), if one is configured.
pub fn password_for(host: &str) -> Option<String> {
    let text = std::fs::read_to_string(config_path()?).ok()?;
    password_from(&text, host)
}

pub fn password_from(text: &str, host: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let passwords = value.get("passwords")?;
    let pick = |key: &str| passwords.get(key).and_then(|v| v.as_str()).filter(|s| !s.is_empty());
    pick(host).or_else(|| pick("*")).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_host_then_fallback() {
        let text = r#"{"passwords":{"10.0.0.5":"one","*":"any"}}"#;
        assert_eq!(password_from(text, "10.0.0.5").as_deref(), Some("one"));
        assert_eq!(password_from(text, "10.0.0.6").as_deref(), Some("any"));
        assert_eq!(password_from("{}", "10.0.0.6"), None);
        assert_eq!(password_from("not json", "10.0.0.6"), None);
        // An empty entry (the template) counts as not set.
        let template = r#"{"passwords":{"10.0.0.5":""}}"#;
        assert_eq!(password_from(template, "10.0.0.5"), None);
    }
}
