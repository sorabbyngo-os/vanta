use std::{
    io,
    process::Command,
    sync::mpsc,
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use smithay_client_toolkit::reexports::calloop::channel;

use crate::weather_preferences::{
    WeatherCurrent, WeatherDay, WeatherHour, WeatherLocation, WeatherPreferences, WeatherSnapshot,
};

const REFRESH_INTERVAL: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Debug)]
pub struct WeatherSearchResult {
    pub location: WeatherLocation,
    pub region: Option<String>,
}

impl WeatherSearchResult {
    pub fn details(&self) -> String {
        match &self.region {
            Some(region) if !region.is_empty() => {
                format!("{}, {}", region, self.location.country)
            }
            _ => self.location.country.clone(),
        }
    }
}

#[derive(Debug)]
pub struct WeatherSearchEvent {
    pub query: String,
    pub results: Vec<WeatherSearchResult>,
    pub error: Option<String>,
}

#[derive(Debug)]
pub enum WeatherWorkerEvent {
    Snapshot(WeatherSnapshot),
    Search(WeatherSearchEvent),
    Status(String),
}

pub enum WeatherCommand {
    Search(String),
    Select(WeatherLocation),
    Refresh,
}

pub struct WeatherWorker {
    _worker: JoinHandle<()>,
}

impl WeatherWorker {
    pub fn new(
        sender: channel::Sender<WeatherWorkerEvent>,
        initial: WeatherPreferences,
        receiver: mpsc::Receiver<WeatherCommand>,
    ) -> io::Result<Self> {
        let worker = thread::Builder::new()
            .name("vanta-shell-weather".into())
            .spawn(move || {
                let mut preferences = initial;

                if let Some(snapshot) = preferences.snapshot.clone() {
                    if sender.send(WeatherWorkerEvent::Snapshot(snapshot)).is_err() {
                        return;
                    }
                }

                let mut refresh = preferences.location.is_some();

                loop {
                    if refresh {
                        if let Some(location) = preferences.location.clone() {
                            let _ = sender
                                .send(WeatherWorkerEvent::Status("Updating forecast…".into()));

                            match fetch_forecast(&location) {
                                Ok(snapshot) => {
                                    preferences.location = Some(location);
                                    preferences.snapshot = Some(snapshot.clone());

                                    if let Err(error) = preferences.save() {
                                        eprintln!("vanta-shell: failed to cache weather: {error}");
                                    }

                                    if sender.send(WeatherWorkerEvent::Snapshot(snapshot)).is_err()
                                    {
                                        return;
                                    }

                                    let _ = sender.send(WeatherWorkerEvent::Status(String::new()));
                                }
                                Err(error) => {
                                    let message = if preferences.snapshot.is_some() {
                                        "Offline · showing saved forecast".to_owned()
                                    } else {
                                        format!("Weather unavailable: {error}")
                                    };

                                    let _ = sender.send(WeatherWorkerEvent::Status(message));
                                }
                            }
                        }

                        refresh = false;
                    }

                    let timeout = if preferences.location.is_some() {
                        REFRESH_INTERVAL
                    } else {
                        Duration::from_secs(24 * 60 * 60)
                    };

                    match receiver.recv_timeout(timeout) {
                        Ok(WeatherCommand::Refresh) => refresh = true,
                        Ok(WeatherCommand::Select(location)) => {
                            preferences.location = Some(location);
                            let _ = preferences.save();
                            refresh = true;
                        }
                        Ok(WeatherCommand::Search(query)) => {
                            let normalized = query.trim().to_lowercase();

                            let result = if normalized.is_empty() {
                                Ok(Vec::new())
                            } else {
                                search_locations(&normalized)
                            };

                            let event = match result {
                                Ok(results) => WeatherSearchEvent {
                                    query,
                                    results,
                                    error: None,
                                },
                                Err(error) => WeatherSearchEvent {
                                    query,
                                    results: Vec::new(),
                                    error: Some(error.to_string()),
                                },
                            };

                            if sender.send(WeatherWorkerEvent::Search(event)).is_err() {
                                return;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => refresh = true,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
            })?;

        Ok(Self { _worker: worker })
    }
}

fn curl_json(url: &str, args: &[(&str, String)]) -> io::Result<serde_json::Value> {
    let mut command = Command::new("curl");

    command.args([
        "--fail",
        "--silent",
        "--show-error",
        "--compressed",
        "--location",
        "--max-time",
        "12",
        "--connect-timeout",
        "4",
        "--get",
        url,
    ]);

    for (key, value) in args {
        command
            .arg("--data-urlencode")
            .arg(format!("{key}={value}"));
    }

    let output = command.output()?;

    if !output.status.success() {
        return Err(io::Error::other("Weather service request failed"));
    }

    serde_json::from_slice(&output.stdout).map_err(io::Error::other)
}

fn search_locations(query: &str) -> io::Result<Vec<WeatherSearchResult>> {
    let value = curl_json(
        "https://geocoding-api.open-meteo.com/v1/search",
        &[
            ("name", query.to_owned()),
            ("count", "8".into()),
            ("language", "en".into()),
            ("format", "json".into()),
        ],
    )?;

    let mut results = Vec::new();

    if let Some(items) = value.get("results").and_then(serde_json::Value::as_array) {
        for item in items {
            let (Some(name), Some(country), Some(latitude), Some(longitude)) = (
                item.get("name").and_then(serde_json::Value::as_str),
                item.get("country").and_then(serde_json::Value::as_str),
                item.get("latitude").and_then(serde_json::Value::as_f64),
                item.get("longitude").and_then(serde_json::Value::as_f64),
            ) else {
                continue;
            };

            results.push(WeatherSearchResult {
                location: WeatherLocation {
                    name: name.to_owned(),
                    country: country.to_owned(),
                    latitude,
                    longitude,
                },
                region: item
                    .get("admin1")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
            });
        }
    }

    Ok(results)
}

fn fetch_forecast(location: &WeatherLocation) -> io::Result<WeatherSnapshot> {
    let value = curl_json(
        "https://api.open-meteo.com/v1/forecast",
        &[
            ("latitude", location.latitude.to_string()),
            ("longitude", location.longitude.to_string()),
            (
                "current",
                "temperature_2m,relative_humidity_2m,apparent_temperature,is_day,precipitation,weather_code,wind_speed_10m".into(),
            ),
            (
                "daily",
                "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,uv_index_max,relative_humidity_2m_mean,sunrise,sunset".into(),
            ),
            (
                "hourly",
                "temperature_2m,relative_humidity_2m,precipitation_probability,precipitation,cloud_cover,weather_code,is_day".into(),
            ),
            ("timezone", "auto".into()),
            ("forecast_days", "7".into()),
        ],
    )?;

    let current = value
        .get("current")
        .ok_or_else(|| io::Error::other("Current weather missing"))?;

    let current_value = |key: &str| {
        current
            .get(key)
            .and_then(serde_json::Value::as_f64)
            .ok_or_else(|| io::Error::other(format!("Weather field missing: {key}")))
    };

    let current_time = current
        .get("time")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();

    let current_data = WeatherCurrent {
        temperature: current_value("temperature_2m")?,
        feels_like: current_value("apparent_temperature")?,
        humidity: current
            .get("relative_humidity_2m")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as u32,
        precipitation: current_value("precipitation")?,
        wind_speed: current_value("wind_speed_10m")?,
        weather_code: current
            .get("weather_code")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as u32,
        is_day: current
            .get("is_day")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(1)
            == 1,
    };

    let daily = value
        .get("daily")
        .ok_or_else(|| io::Error::other("Daily forecast missing"))?;

    let dates = strings(daily.get("time"));
    let codes = numbers(daily.get("weather_code"));
    let highs = numbers(daily.get("temperature_2m_max"));
    let lows = numbers(daily.get("temperature_2m_min"));
    let rain = numbers(daily.get("precipitation_probability_max"));
    let uv = numbers(daily.get("uv_index_max"));
    let humidity = numbers(daily.get("relative_humidity_2m_mean"));
    let sunrises = strings(daily.get("sunrise"));
    let sunsets = strings(daily.get("sunset"));

    let days = (0..dates.len().min(7))
        .filter_map(|index| {
            Some(WeatherDay {
                date: dates.get(index)?.clone(),
                weather_code: *codes.get(index)? as u32,
                high: *highs.get(index)?,
                low: *lows.get(index)?,
                precipitation_probability: *rain.get(index).unwrap_or(&0.0) as u32,
                uv_index: *uv.get(index).unwrap_or(&0.0),
                humidity_mean: *humidity
                    .get(index)
                    .unwrap_or(&(current_data.humidity as f64))
                    as u32,
                sunrise: sunrises.get(index).cloned().unwrap_or_default(),
                sunset: sunsets.get(index).cloned().unwrap_or_default(),
            })
        })
        .collect::<Vec<_>>();

    if days.is_empty() {
        return Err(io::Error::other("Forecast contained no daily data"));
    }

    let hourly = value
        .get("hourly")
        .ok_or_else(|| io::Error::other("Hourly forecast missing"))?;

    let times = strings(hourly.get("time"));
    let temperatures = numbers(hourly.get("temperature_2m"));
    let humidities = numbers(hourly.get("relative_humidity_2m"));
    let rain_probabilities = numbers(hourly.get("precipitation_probability"));
    let precipitation = numbers(hourly.get("precipitation"));
    let cloud_cover = numbers(hourly.get("cloud_cover"));
    let weather_codes = numbers(hourly.get("weather_code"));
    let day_flags = numbers(hourly.get("is_day"));

    let hour_count = times
        .len()
        .min(temperatures.len())
        .min(humidities.len())
        .min(rain_probabilities.len())
        .min(precipitation.len())
        .min(cloud_cover.len())
        .min(weather_codes.len())
        .min(day_flags.len())
        .min(168);

    let hours = (0..hour_count)
        .map(|index| WeatherHour {
            time: times[index].clone(),
            temperature: temperatures[index],
            humidity: humidities[index].clamp(0.0, 100.0) as u32,
            precipitation_probability: rain_probabilities[index].clamp(0.0, 100.0) as u32,
            precipitation: precipitation[index].max(0.0),
            cloud_cover: cloud_cover[index].clamp(0.0, 100.0) as u32,
            weather_code: weather_codes[index] as u32,
            is_day: day_flags[index] >= 1.0,
        })
        .collect::<Vec<_>>();

    if hours.is_empty() {
        return Err(io::Error::other("Forecast contained no hourly data"));
    }

    let fetched_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    Ok(WeatherSnapshot {
        location: location.clone(),
        fetched_at,
        current_time,
        current: current_data,
        days,
        hours,
    })
}

fn strings(value: Option<&serde_json::Value>) -> Vec<String> {
    value
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn numbers(value: Option<&serde_json::Value>) -> Vec<f64> {
    value
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_f64().unwrap_or(0.0))
                .collect()
        })
        .unwrap_or_default()
}
