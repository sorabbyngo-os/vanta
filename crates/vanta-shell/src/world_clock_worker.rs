use std::{
    io,
    process::Command,
    sync::mpsc,
    thread::{self, JoinHandle},
    time::Duration,
};

use smithay_client_toolkit::reexports::calloop::channel;

use crate::{render::calendar::WorldClockEntry, world_clock_preferences::WorldClockCity};

const REFRESH_INTERVAL: Duration = Duration::from_secs(15);

pub struct WorldClockWorker {
    _worker: JoinHandle<()>,
}

impl WorldClockWorker {
    pub fn new(
        event_sender: channel::Sender<Vec<WorldClockEntry>>,
        initial_cities: Vec<WorldClockCity>,
        command_receiver: mpsc::Receiver<Vec<WorldClockCity>>,
    ) -> io::Result<Self> {
        let worker = thread::Builder::new()
            .name("vanta-shell-world-clock".into())
            .spawn(move || {
                let mut cities = initial_cities;

                loop {
                    let clocks = read_world_clocks(&cities);
                    eprintln!("VANTA_WORLD_CLOCK: worker sampled {} cities", clocks.len());

                    if event_sender.send(clocks).is_err() {
                        return;
                    }

                    match command_receiver.recv_timeout(REFRESH_INTERVAL) {
                        Ok(updated_cities) => cities = updated_cities,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
            })?;

        Ok(Self { _worker: worker })
    }
}

fn read_world_clocks(cities: &[WorldClockCity]) -> Vec<WorldClockEntry> {
    cities
        .iter()
        .map(|city| read_city_clock(&city.city, &city.timezone))
        .collect()
}

fn read_city_clock(city: &str, timezone: &str) -> WorldClockEntry {
    let output = Command::new("date")
        .env("TZ", timezone)
        .env("LC_ALL", "C")
        .arg("+%H:%M|%a, %d %b|%z")
        .output();

    let (time, date, utc_offset) = match output {
        Ok(output) if output.status.success() => {
            let value = String::from_utf8_lossy(&output.stdout);
            let mut parts = value.trim().split('|');

            let time = parts.next().unwrap_or("--:--").to_owned();
            let date = parts.next().unwrap_or("Date unavailable").to_owned();
            let offset = parts
                .next()
                .map(format_utc_offset)
                .unwrap_or_else(|| "UTC".into());

            (time, date, offset)
        }
        _ => ("--:--".into(), "Time unavailable".into(), "UTC".into()),
    };

    WorldClockEntry {
        city: city.to_owned(),
        timezone: timezone.to_owned(),
        time,
        date,
        utc_offset,
    }
}

fn format_utc_offset(value: &str) -> String {
    let bytes = value.as_bytes();

    if bytes.len() == 5
        && (bytes[0] == b'+' || bytes[0] == b'-')
        && bytes[1..].iter().all(u8::is_ascii_digit)
    {
        format!("UTC{}{}:{}", &value[0..1], &value[1..3], &value[3..5])
    } else {
        "UTC".into()
    }
}
