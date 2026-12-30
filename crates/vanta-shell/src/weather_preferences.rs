use std::{fs, io, path::PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WeatherLocation {
    pub name: String,
    pub country: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl WeatherLocation {
    pub fn display_name(&self) -> String {
        format!("{}, {}", self.name, self.country)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WeatherCurrent {
    pub temperature: f64,
    pub feels_like: f64,
    pub humidity: u32,
    pub precipitation: f64,
    pub wind_speed: f64,
    pub weather_code: u32,
    pub is_day: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WeatherDay {
    pub date: String,
    pub weather_code: u32,
    pub high: f64,
    pub low: f64,
    pub precipitation_probability: u32,
    pub uv_index: f64,
    #[serde(default)]
    pub humidity_mean: u32,
    #[serde(default)]
    pub sunrise: String,
    #[serde(default)]
    pub sunset: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WeatherHour {
    pub time: String,
    pub temperature: f64,
    pub humidity: u32,
    pub precipitation_probability: u32,
    pub precipitation: f64,
    pub cloud_cover: u32,
    pub weather_code: u32,
    pub is_day: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WeatherSnapshot {
    pub location: WeatherLocation,
    pub fetched_at: u64,
    #[serde(default)]
    pub current_time: String,
    pub current: WeatherCurrent,
    pub days: Vec<WeatherDay>,
    #[serde(default)]
    pub hours: Vec<WeatherHour>,
}

impl WeatherSnapshot {
    // Find the first forecast entry in the current local hour or later.
    pub fn current_hour_index(&self) -> usize {
        let Some(current_hour) = self.current_time.get(..13) else {
            return 0;
        };

        self.hours
            .iter()
            .position(|hour| hour.time.get(..13).unwrap_or(&hour.time) >= current_hour)
            .unwrap_or_else(|| self.hours.len().saturating_sub(1))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherPreferences {
    pub location: Option<WeatherLocation>,
    pub snapshot: Option<WeatherSnapshot>,
}

impl WeatherPreferences {
    fn path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));

        base.join("vanta").join("weather.json")
    }

    pub fn load() -> Self {
        fs::read(Self::path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::path();
        let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        fs::create_dir_all(parent)?;

        let temporary = path.with_extension("json.tmp");
        let contents = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        fs::write(&temporary, contents)?;
        fs::rename(temporary, path)
    }
}
