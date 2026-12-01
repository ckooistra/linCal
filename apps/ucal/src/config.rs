//! `~/.config/ucal/config.toml`: options of the terminal app only.
//!
//! ```toml
//! theme = "quiet-grid"     # see `ucal themes`
//! week_start = "monday"    # or "sunday"
//! ```
//!
//! A missing file, or a missing key, means the default. Saving a choice
//! (the theme picker) changes only that key: comments and everything else
//! in the file stay as they were.

use std::path::{Path, PathBuf};

use chrono::Weekday;
use serde::Deserialize;

pub const FILE: &str = "config.toml";

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub theme: String,
    pub week_start: Weekday,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: crate::theme::DEFAULT.to_owned(),
            week_start: Weekday::Mon,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    theme: Option<String>,
    week_start: Option<String>,
}

/// `UCAL_CONFIG_DIR`, else `$XDG_CONFIG_HOME/ucal`, else `~/.config/ucal`.
pub fn dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("UCAL_CONFIG_DIR") {
        return Some(dir.into());
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("ucal"))
}

/// The configuration in `dir`, and what was wrong with the file, if
/// anything (the defaults are used for what can't be read).
pub fn load(dir: Option<&Path>) -> (Config, Option<String>) {
    let mut config = Config::default();
    let Some(path) = dir.map(|d| d.join(FILE)) else {
        return (config, None);
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (config, None),
        Err(e) => return (config, Some(format!("{}: {e}", path.display()))),
    };
    let raw: RawConfig = match toml::from_str(&text) {
        Ok(raw) => raw,
        Err(e) => {
            let e = e.to_string();
            return (config, Some(format!("{}: {}", path.display(), e.trim())));
        }
    };
    if let Some(theme) = raw.theme.filter(|t| !t.trim().is_empty()) {
        config.theme = theme.trim().to_owned();
    }
    let mut problem = None;
    match raw
        .week_start
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        None | Some("monday" | "mon") => {}
        Some("sunday" | "sun") => config.week_start = Weekday::Sun,
        Some(other) => {
            problem = Some(format!(
                "{}: week_start: “{other}” is not monday or sunday",
                path.display()
            ));
        }
    }
    (config, problem)
}

/// Sets `key = "value"` in the file in `dir`, creating it if needed and
/// keeping the rest of it as it is.
pub fn save(dir: &Path, key: &str, value: &str) -> Result<(), String> {
    let path = dir.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut document: toml_edit::DocumentMut =
        text.parse().map_err(|e: toml_edit::TomlError| {
            format!("{}: {}", path.display(), e.to_string().trim())
        })?;
    document[key] = toml_edit::value(value);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Written next to the file, then renamed: a crash never leaves half a file.
    let partial = dir.join(format!(".{FILE}.new"));
    std::fs::write(&partial, document.to_string())
        .and_then(|()| std::fs::rename(&partial, &path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ucal-config-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn missing_file_means_defaults() {
        let dir = scratch("missing");
        assert_eq!(load(Some(&dir)), (Config::default(), None));
        assert_eq!(load(None), (Config::default(), None));
    }

    #[test]
    fn saving_keeps_comments_and_other_keys() {
        let dir = scratch("keep");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(FILE),
            "# my settings\nweek_start = \"sunday\"  # US style\ntheme = \"terminal\"\n",
        )
        .unwrap();
        save(&dir, "theme", "paper-ledger").unwrap();
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert_eq!(
            text,
            "# my settings\nweek_start = \"sunday\"  # US style\ntheme = \"paper-ledger\"\n"
        );
        let (config, problem) = load(Some(&dir));
        assert_eq!(problem, None);
        assert_eq!(config.theme, "paper-ledger");
        assert_eq!(config.week_start, Weekday::Sun);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_file_is_created_and_mistakes_are_named() {
        let dir = scratch("new");
        save(&dir, "theme", "quiet-grid").unwrap();
        assert_eq!(load(Some(&dir)).0.theme, "quiet-grid");
        std::fs::write(dir.join(FILE), "week_start = \"friday\"\n").unwrap();
        let (config, problem) = load(Some(&dir));
        assert_eq!(config.week_start, Weekday::Mon);
        assert!(
            problem
                .unwrap()
                .contains("“friday” is not monday or sunday")
        );
        std::fs::write(dir.join(FILE), "theem = \"x\"\n").unwrap();
        assert!(load(Some(&dir)).1.unwrap().contains("theem"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
