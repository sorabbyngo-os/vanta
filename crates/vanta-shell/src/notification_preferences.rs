use std::{env, fs, io, path::PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationPreferences {
    pub volume_percent: u32,
    pub duration_ms: u32,
    pub mode: String,
}

impl Default for NotificationPreferences {
    fn default() -> Self {
        Self {
            volume_percent: 65,
            duration_ms: 450,
            mode: "silent".to_string(),
        }
    }
}

impl NotificationPreferences {
    fn path() -> PathBuf {
        let base = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .unwrap_or_else(|| PathBuf::from(".config"));

        base.join("vanta").join("notifications.json")
    }

    pub fn load() -> Self {
        let defaults = Self::default();
        let value = fs::read_to_string(Self::path())
            .ok()
            .and_then(|data| serde_json::from_str::<serde_json::Value>(&data).ok());

        let Some(value) = value else {
            return defaults;
        };

        Self {
            volume_percent: value
                .get("volume_percent")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(defaults.volume_percent as u64)
                .clamp(0, 100) as u32,
            duration_ms: value
                .get("duration_ms")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(defaults.duration_ms as u64)
                .clamp(200, 1000) as u32,
            mode: match value.get("mode").and_then(serde_json::Value::as_str) {
                Some("sound") => "sound".to_string(),
                _ => "silent".to_string(),
            },
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::path();
        let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        fs::create_dir_all(parent)?;

        let data = serde_json::to_vec_pretty(&serde_json::json!({
            "volume_percent": self.volume_percent.clamp(0, 100),
            "duration_ms": self.duration_ms.clamp(200, 1000),
            "mode": self.mode.as_str(),
        }))
        .map_err(io::Error::other)?;

        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, data)?;
        fs::rename(temporary, path)
    }
}
