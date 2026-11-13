//! The app's own settings (the phones keep theirs in UserDefaults /
//! DataStore; the core only reads `config.toml`).

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Highest video quality to stream.
    pub max_height: u32,
    /// Play just the sound unless asked otherwise.
    pub audio_only: bool,
    /// Subscriptions and For you leave out what you've watched.
    pub hide_watched: bool,
    /// Leave mass-produced channels out of For you, Explore and Search.
    pub hide_low_effort: bool,
    pub download_quality: u32,
    pub volume: f64,
    pub window_width: i32,
    pub window_height: i32,
    pub maximized: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            max_height: 1080,
            audio_only: false,
            hide_watched: false,
            hide_low_effort: true,
            download_quality: 720,
            volume: 1.0,
            window_width: 1280,
            window_height: 820,
            maximized: false,
        }
    }
}

impl Prefs {
    /// Defaults if the file is missing or unreadable.
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                log::warn!("{}: {e}; using default settings", path.display());
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Via a temp file, so a crash can't leave half a file.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_fills_missing_keys() {
        let dir = std::env::temp_dir().join(format!("yt-lite-gtk-prefs-{}", std::process::id()));
        let path = dir.join("gtk.json");
        assert_eq!(Prefs::load(&path), Prefs::default());

        let prefs = Prefs {
            max_height: 720,
            audio_only: true,
            ..Prefs::default()
        };
        prefs.save(&path).unwrap();
        assert_eq!(Prefs::load(&path), prefs);

        std::fs::write(&path, r#"{"hide_watched": true}"#).unwrap();
        let loaded = Prefs::load(&path);
        assert!(loaded.hide_watched);
        assert_eq!(loaded.max_height, 1080);

        std::fs::write(&path, "not json").unwrap();
        assert_eq!(Prefs::load(&path), Prefs::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
