use std::{
    io::{self, Read},
    process::{Command, Stdio},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::Duration,
};

use smithay_client_toolkit::reexports::calloop::channel;

use crate::world_clock_preferences::is_valid_timezone;

#[derive(Clone, Debug)]
pub struct WorldClockSearchResult {
    pub city: String,
    pub region: Option<String>,
    pub country: String,
    pub timezone: String,
}

impl WorldClockSearchResult {
    pub fn display_name(&self) -> String {
        format!("{}, {}", self.city, self.country)
    }

    pub fn details(&self) -> String {
        match self.region.as_deref().filter(|v| !v.is_empty()) {
            Some(region) => format!("{region} · {} · {}", self.country, self.timezone),
            None => format!("{} · {}", self.country, self.timezone),
        }
    }
}

#[derive(Debug)]
pub struct WorldClockSearchEvent {
    pub query: String,
    pub results: Vec<WorldClockSearchResult>,
    pub error: Option<String>,
}

pub struct WorldClockSearchWorker {
    _worker: JoinHandle<()>,
}

enum SearchOutcome {
    Complete(io::Result<Vec<WorldClockSearchResult>>),
    Superseded(String),
    Disconnected,
}

impl WorldClockSearchWorker {
    pub fn new(
        event_sender: channel::Sender<WorldClockSearchEvent>,
        request_receiver: mpsc::Receiver<String>,
    ) -> io::Result<Self> {
        let worker = thread::Builder::new()
            .name("vanta-world-clock-search".into())
            .spawn(move || {
                while let Ok(mut query) = request_receiver.recv() {
                    eprintln!("VANTA_WORLD_CLOCK_SEARCH: worker received query={query:?}");

                    loop {
                        // Coalesce rapid keystrokes and keep only the newest query.
                        loop {
                            match request_receiver.recv_timeout(Duration::from_millis(100)) {
                                Ok(next) => query = next,
                                Err(mpsc::RecvTimeoutError::Timeout) => break,
                                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                            }
                        }

                        let trimmed = query.trim().to_owned();

                        if trimmed.is_empty() {
                            if event_sender
                                .send(WorldClockSearchEvent {
                                    query,
                                    results: Vec::new(),
                                    error: None,
                                })
                                .is_err()
                            {
                                return;
                            }
                            break;
                        }

                        eprintln!(
                            "VANTA_WORLD_CLOCK_SEARCH: searching latest query={trimmed:?}"
                        );

                        match search(&trimmed.to_lowercase(), &request_receiver) {
                            SearchOutcome::Complete(result) => {
                                let (results, error) = match result {
                                    Ok(results) => (results, None),
                                    Err(error) => (Vec::new(), Some(error.to_string())),
                                };

                                eprintln!(
                                    "VANTA_WORLD_CLOCK_SEARCH: completed query={trimmed:?} results={} error={:?}",
                                    results.len(),
                                    error
                                );

                                if event_sender
                                    .send(WorldClockSearchEvent {
                                        query,
                                        results,
                                        error,
                                    })
                                    .is_err()
                                {
                                    eprintln!(
                                        "VANTA_WORLD_CLOCK_SEARCH: event receiver disconnected"
                                    );
                                    return;
                                }

                                break;
                            }
                            SearchOutcome::Superseded(next) => {
                                eprintln!(
                                    "VANTA_WORLD_CLOCK_SEARCH: replacing in-flight query with {next:?}"
                                );
                                // Stay in this processing loop. Do not call recv()
                                // again and lose the newest query.
                                query = next;
                            }
                            SearchOutcome::Disconnected => return,
                        }
                    }
                }
            })?;

        Ok(Self { _worker: worker })
    }
}

fn search(query: &str, requests: &mpsc::Receiver<String>) -> SearchOutcome {
    let mut child = match Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--compressed",
            "--show-error",
            "--location",
            "--max-time",
            "8",
            "--connect-timeout",
            "3",
            "--get",
            "https://geocoding-api.open-meteo.com/v1/search",
            "--data-urlencode",
            &format!("name={query}"),
            "--data",
            "count=25",
            "--data",
            "language=en",
            "--data",
            "format=json",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => return SearchOutcome::Complete(Err(error)),
    };

    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return SearchOutcome::Complete(Err(io::Error::other(
            "Failed to capture city search output",
        )));
    };

    let reader = thread::spawn(move || {
        let mut output = Vec::new();
        stdout.read_to_end(&mut output).map(|_| output)
    });

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return SearchOutcome::Complete(Err(error));
            }
        }

        match requests.try_recv() {
            Ok(next) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return SearchOutcome::Superseded(next);
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return SearchOutcome::Disconnected;
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }

        thread::sleep(Duration::from_millis(20));
    };

    let output = match reader.join() {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => return SearchOutcome::Complete(Err(error)),
        Err(_) => {
            return SearchOutcome::Complete(Err(io::Error::other(
                "City search output reader failed",
            )))
        }
    };

    if !status.success() {
        return SearchOutcome::Complete(Err(io::Error::other("City search request failed")));
    }

    SearchOutcome::Complete(parse_results(&output))
}

fn parse_results(output: &[u8]) -> io::Result<Vec<WorldClockSearchResult>> {
    let value: serde_json::Value = serde_json::from_slice(output).map_err(io::Error::other)?;

    let mut results = Vec::new();
    let Some(items) = value.get("results").and_then(serde_json::Value::as_array) else {
        return Ok(results);
    };

    for item in items {
        let (Some(city), Some(country), Some(timezone)) = (
            item.get("name").and_then(serde_json::Value::as_str),
            item.get("country").and_then(serde_json::Value::as_str),
            item.get("timezone").and_then(serde_json::Value::as_str),
        ) else {
            continue;
        };

        if !is_valid_timezone(timezone) {
            continue;
        }

        results.push(WorldClockSearchResult {
            city: city.to_owned(),
            region: item
                .get("admin1")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            country: country.to_owned(),
            timezone: timezone.to_owned(),
        });
    }

    Ok(results)
}
