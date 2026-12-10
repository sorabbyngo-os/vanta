use std::{
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use vanta_system::{
    bluetooth::BluetoothSnapshot,
    network::NetworkSnapshot,
    power::{BatteryInfo, PowerSnapshot},
    storage::StorageSnapshot,
    SystemBus,
};

#[derive(Debug, Clone)]
pub struct OverviewData {
    pub network: String,
    pub bluetooth: String,
    pub power: String,
    pub storage: String,
}

pub fn start_overview_monitor() -> Receiver<OverviewData> {
    let (sender, receiver) = mpsc::channel();

    thread::Builder::new()
        .name("vanta-settings-overview".to_owned())
        .spawn(move || loop {
            match SystemBus::connect() {
                Ok(bus) => {
                    let data = OverviewData {
                        network: network_text(bus.network_snapshot()),
                        bluetooth: bluetooth_text(bus.bluetooth_snapshot()),
                        power: power_text(bus.power_snapshot()),
                        storage: storage_text(bus.storage_snapshot()),
                    };

                    if sender.send(data).is_err() {
                        break;
                    }
                }
                Err(error) => {
                    let unavailable = format!("System services unavailable: {error}");
                    if sender
                        .send(OverviewData {
                            network: unavailable.clone(),
                            bluetooth: unavailable.clone(),
                            power: unavailable.clone(),
                            storage: unavailable,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }

            thread::sleep(Duration::from_secs(8));
        })
        .expect("failed to start Settings overview worker");

    receiver
}

fn network_text(result: Result<NetworkSnapshot, String>) -> String {
    match result {
        Ok(snapshot) => {
            let connected = snapshot
                .devices
                .iter()
                .filter(|device| device.link_connected == Some(true))
                .count();

            format!(
                "{}\n{} interface(s) · {} connected\nWi-Fi: {}",
                network_state(&snapshot),
                snapshot.devices.len(),
                connected,
                if snapshot.wifi_enabled { "On" } else { "Off" }
            )
        }
        Err(error) => format!("Network information unavailable\n{error}"),
    }
}

fn network_state(snapshot: &NetworkSnapshot) -> &'static str {
    use vanta_system::network::NetworkManagerState;

    match snapshot.manager_state {
        NetworkManagerState::ConnectedGlobal => "Connected to the internet",
        NetworkManagerState::ConnectedSite => "Connected to network",
        NetworkManagerState::ConnectedLocal => "Connected locally",
        NetworkManagerState::Connecting => "Connecting",
        NetworkManagerState::Disconnecting => "Disconnecting",
        NetworkManagerState::Disconnected => "Disconnected",
        NetworkManagerState::Asleep => "Networking asleep",
        NetworkManagerState::Unknown | NetworkManagerState::Other(_) => "Status unknown",
    }
}

fn bluetooth_text(result: Result<BluetoothSnapshot, String>) -> String {
    match result {
        Ok(snapshot) => {
            let powered = snapshot
                .adapters
                .iter()
                .filter(|adapter| adapter.powered)
                .count();
            let connected = snapshot
                .devices
                .iter()
                .filter(|device| device.connected)
                .count();

            format!(
                "{} adapter(s) · {} powered\n{} paired/known device(s) · {} connected",
                snapshot.adapters.len(),
                powered,
                snapshot.devices.len(),
                connected
            )
        }
        Err(error) => format!("Bluetooth information unavailable\n{error}"),
    }
}

fn power_text(result: Result<PowerSnapshot, String>) -> String {
    match result {
        Ok(snapshot) => {
            let batteries: Vec<&BatteryInfo> = snapshot
                .batteries
                .iter()
                .filter(|battery| battery.present)
                .collect();

            if batteries.is_empty() {
                return if snapshot.on_battery {
                    "Running on battery\nBattery percentage unavailable".to_owned()
                } else {
                    "No battery detected\nSystem is using external power".to_owned()
                };
            }

            let details = batteries
                .iter()
                .map(|battery| {
                    format!(
                        "{:.0}% · {}",
                        battery.percentage,
                        battery_state(battery.state)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");

            format!(
                "{}\n{}",
                if snapshot.on_battery {
                    "Running on battery"
                } else {
                    "External power"
                },
                details
            )
        }
        Err(error) => format!("Power information unavailable\n{error}"),
    }
}

fn battery_state(state: vanta_system::power::BatteryState) -> &'static str {
    use vanta_system::power::BatteryState;

    match state {
        BatteryState::Charging => "Charging",
        BatteryState::Discharging => "Discharging",
        BatteryState::Empty => "Empty",
        BatteryState::FullyCharged => "Fully charged",
        BatteryState::PendingCharge => "Charge pending",
        BatteryState::PendingDischarge => "Discharge pending",
        BatteryState::Unknown => "Status unknown",
    }
}

fn storage_text(result: Result<StorageSnapshot, String>) -> String {
    match result {
        Ok(snapshot) => {
            let total_bytes = snapshot
                .drives
                .iter()
                .map(|drive| drive.size_bytes)
                .sum::<u64>();

            format!(
                "{} drive(s) detected\n{} block device(s) · {}",
                snapshot.drives.len(),
                snapshot.block_devices.len(),
                format_bytes(total_bytes)
            )
        }
        Err(error) => format!("Storage information unavailable\n{error}"),
    }
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;

    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    format!("{value:.1} {}", UNITS[unit])
}
