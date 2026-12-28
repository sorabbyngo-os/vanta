use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldClockCity {
    pub city: String,
    pub timezone: String,
}

pub const CITY_CATALOG: [(&str, &str); 12] = [
    ("Nairobi", "Africa/Nairobi"),
    ("London", "Europe/London"),
    ("New York", "America/New_York"),
    ("Tokyo", "Asia/Tokyo"),
    ("Sydney", "Australia/Sydney"),
    ("Singapore", "Asia/Singapore"),
    ("Dubai", "Asia/Dubai"),
    ("Paris", "Europe/Paris"),
    ("Johannesburg", "Africa/Johannesburg"),
    ("Los Angeles", "America/Los_Angeles"),
    ("Vancouver", "America/Vancouver"),
    ("Auckland", "Pacific/Auckland"),
];

pub const MAX_CITIES: usize = 6;

#[derive(Debug, Clone)]
pub struct WorldClockPreferences {
    pub cities: Vec<WorldClockCity>,
}

impl Default for WorldClockPreferences {
    fn default() -> Self {
        Self {
            cities: CITY_CATALOG[..5]
                .iter()
                .map(|(city, timezone)| WorldClockCity {
                    city: (*city).to_owned(),
                    timezone: (*timezone).to_owned(),
                })
                .collect(),
        }
    }
}

pub fn is_valid_timezone(timezone: &str) -> bool {
    if timezone.is_empty()
        || timezone.starts_with('/')
        || !timezone
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'))
        || timezone
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return false;
    }

    Path::new("/usr/share/zoneinfo").join(timezone).is_file()
}

impl WorldClockPreferences {
    fn path() -> PathBuf {
        let base = env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .unwrap_or_else(|| PathBuf::from(".config"));

        base.join("vanta").join("world-clocks.json")
    }

    pub fn load() -> Self {
        let defaults = Self::default();
        let Ok(contents) = fs::read_to_string(Self::path()) else {
            return defaults;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&contents) else {
            return defaults;
        };

        let Some(items) = value.get("cities").and_then(serde_json::Value::as_array) else {
            return defaults;
        };

        if items.is_empty() {
            return Self { cities: Vec::new() };
        }

        let mut cities = Vec::new();
        for item in items {
            let (Some(city), Some(timezone)) = (
                item.get("city").and_then(serde_json::Value::as_str),
                item.get("timezone").and_then(serde_json::Value::as_str),
            ) else {
                continue;
            };

            if !city.trim().is_empty()
                && is_valid_timezone(timezone)
                && !cities
                    .iter()
                    .any(|entry: &WorldClockCity| entry.timezone == timezone)
                && cities.len() < MAX_CITIES
            {
                cities.push(WorldClockCity {
                    city: city.to_owned(),
                    timezone: timezone.to_owned(),
                });
            }
        }

        if cities.is_empty() {
            Self {
                cities: defaults.cities,
            }
        } else {
            Self { cities }
        }
    }

    pub fn available_catalog_indices(&self) -> Vec<usize> {
        self.available_catalog_indices_matching("")
    }

    pub fn available_catalog_indices_matching(&self, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();

        CITY_CATALOG
            .iter()
            .enumerate()
            .filter_map(|(index, (city, timezone))| {
                let already_added = self.cities.iter().any(|entry| entry.timezone == *timezone);
                let matches_query = query.is_empty()
                    || city.to_lowercase().contains(&query)
                    || timezone.to_lowercase().contains(&query);

                (!already_added && matches_query).then_some(index)
            })
            .collect()
    }

    pub fn add_catalog_city(&mut self, index: usize) -> bool {
        if self.cities.len() >= MAX_CITIES {
            return false;
        }

        let Some((city, timezone)) = CITY_CATALOG.get(index) else {
            return false;
        };

        if self.cities.iter().any(|entry| entry.timezone == *timezone) {
            return false;
        }

        self.cities.push(WorldClockCity {
            city: (*city).to_owned(),
            timezone: (*timezone).to_owned(),
        });
        true
    }

    pub fn add_city(&mut self, city: &str, timezone: &str) -> bool {
        let city = city.trim();
        if city.is_empty()
            || city.chars().count() > 80
            || self.cities.len() >= MAX_CITIES
            || !is_valid_timezone(timezone)
            || self.cities.iter().any(|entry| entry.timezone == timezone)
        {
            return false;
        }

        self.cities.push(WorldClockCity {
            city: city.to_owned(),
            timezone: timezone.to_owned(),
        });
        true
    }

    pub fn remove_city(&mut self, index: usize) -> bool {
        if index >= self.cities.len() {
            return false;
        }
        self.cities.remove(index);
        true
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::path();
        let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        fs::create_dir_all(parent)?;

        let data = serde_json::json!({
            "cities": self.cities.iter().map(|city| {
                serde_json::json!({
                    "city": city.city,
                    "timezone": city.timezone,
                })
            }).collect::<Vec<_>>()
        });

        let bytes = serde_json::to_vec_pretty(&data).map_err(io::Error::other)?;
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, bytes)?;
        fs::rename(temporary, path)
    }
}
