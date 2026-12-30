use std::{env, fs, io, path::PathBuf};

const MAX_ALARMS: usize = 12;
const MAX_LABEL_CHARS: usize = 48;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alarm {
    pub id: u64,
    pub hour: u8,
    pub minute: u8,
    pub label: String,
    pub enabled: bool,
    /// Monday is bit 0; Sunday is bit 6.
    pub days: u8,
    pub last_fired_date: Option<String>,
}

impl Alarm {
    pub fn time_text(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    pub fn days_text(&self) -> String {
        const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        if self.days == 0x7f {
            return "Every day".to_owned();
        }
        if self.days == 0b0001_1111 {
            return "Weekdays".to_owned();
        }
        if self.days == 0b0110_0000 {
            return "Weekends".to_owned();
        }
        NAMES
            .iter()
            .enumerate()
            .filter_map(|(index, name)| (self.days & (1 << index) != 0).then_some(*name))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn is_valid(&self) -> bool {
        self.hour < 24
            && self.minute < 60
            && !self.label.trim().is_empty()
            && self.label.chars().count() <= MAX_LABEL_CHARS
            && self.days != 0
            && self.days & !0x7f == 0
    }
}

#[derive(Debug, Clone, Default)]
pub struct AlarmPreferences {
    pub alarms: Vec<Alarm>,
    next_id: u64,
}

impl AlarmPreferences {
    fn path() -> PathBuf {
        let base = env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .unwrap_or_else(|| PathBuf::from(".config"));

        base.join("vanta").join("alarms.json")
    }

    pub fn load() -> Self {
        let Ok(contents) = fs::read_to_string(Self::path()) else {
            return Self::default();
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&contents) else {
            return Self::default();
        };

        let Some(items) = value.get("alarms").and_then(serde_json::Value::as_array) else {
            return Self::default();
        };

        let mut preferences = Self::default();

        for item in items.iter().take(MAX_ALARMS) {
            let Some(id) = item.get("id").and_then(serde_json::Value::as_u64) else {
                continue;
            };
            let (Some(hour), Some(minute), Some(label), Some(enabled)) = (
                item.get("hour").and_then(serde_json::Value::as_u64),
                item.get("minute").and_then(serde_json::Value::as_u64),
                item.get("label").and_then(serde_json::Value::as_str),
                item.get("enabled").and_then(serde_json::Value::as_bool),
            ) else {
                continue;
            };

            if hour >= 24 || minute >= 60 {
                continue;
            }

            let alarm = Alarm {
                id,
                hour: hour as u8,
                minute: minute as u8,
                label: label.trim().to_owned(),
                enabled,
                days: item
                    .get("days")
                    .and_then(serde_json::Value::as_u64)
                    .map(|value| value as u8)
                    .unwrap_or(0x7f),
                last_fired_date: item
                    .get("last_fired_date")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
            };

            if alarm.is_valid() && !preferences.alarms.iter().any(|entry| entry.id == id) {
                preferences.next_id = preferences.next_id.max(id);
                preferences.alarms.push(alarm);
            }
        }

        preferences
    }

    pub fn add(&mut self, hour: u8, minute: u8, label: &str) -> Option<u64> {
        self.add_with_days(hour, minute, label, 0x7f)
    }

    pub fn add_with_days(&mut self, hour: u8, minute: u8, label: &str, days: u8) -> Option<u64> {
        let label = label.trim();
        if self.alarms.len() >= MAX_ALARMS
            || hour >= 24
            || minute >= 60
            || label.is_empty()
            || label.chars().count() > MAX_LABEL_CHARS
            || days == 0
            || days & !0x7f != 0
        {
            return None;
        }

        self.next_id = self.next_id.saturating_add(1).max(1);
        let id = self.next_id;

        self.alarms.push(Alarm {
            id,
            hour,
            minute,
            label: label.to_owned(),
            enabled: true,
            days,
            last_fired_date: None,
        });

        Some(id)
    }

    pub fn toggle(&mut self, index: usize) -> bool {
        let Some(alarm) = self.alarms.get_mut(index) else {
            return false;
        };
        alarm.enabled = !alarm.enabled;
        true
    }

    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.alarms.len() {
            return false;
        }
        self.alarms.remove(index);
        true
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::path();
        let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        fs::create_dir_all(parent)?;

        let data = serde_json::json!({
            "alarms": self.alarms.iter().map(|alarm| {
                serde_json::json!({
                    "id": alarm.id,
                    "hour": alarm.hour,
                    "minute": alarm.minute,
                    "label": alarm.label,
                    "enabled": alarm.enabled,
                    "days": alarm.days,
                    "last_fired_date": alarm.last_fired_date,
                })
            }).collect::<Vec<_>>()
        });

        let bytes = serde_json::to_vec_pretty(&data).map_err(io::Error::other)?;
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, bytes)?;
        fs::rename(temporary, path)
    }
}
