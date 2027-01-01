//! Shared system controls state and hardware operations.

use serde::{Deserialize, Serialize};

use crate::audio::{InputDevice, OutputDevice};

use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal: u8,
    pub security: String,
    pub connected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BluetoothDevice {
    pub address: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EthernetDevice {
    pub interface: String,
    pub carrier_connected: bool,
    pub activated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyboardBacklightState {
    pub device: String,
    pub current: u32,
    pub maximum: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ControlState {
    pub airplane_mode: bool,
    pub wifi_enabled: bool,
    pub wifi_connected: bool,
    pub bluetooth_powered: bool,
    pub audio_muted: bool,
    pub system_volume_percent: u32,
    pub output_volume_percent: u32,
    pub output_description: String,
    pub output_is_bluetooth: bool,
    pub output_muted: bool,
    pub outputs: Vec<OutputDevice>,
    pub inputs: Vec<InputDevice>,
    pub audio_stream_count: usize,
    pub volume: f32,
    pub brightness_percent: Option<u32>,
    pub keyboard_backlight: Option<KeyboardBacklightState>,
    pub wifi_networks: Vec<WifiNetwork>,
    pub bluetooth_devices: Vec<BluetoothDevice>,
    pub ethernet_devices: Vec<EthernetDevice>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlCommand {
    SetWifiEnabled(bool),
    ConnectWifi(String),
    SetBluetoothEnabled(bool),
    SetBrightnessPercent(u32),
    SetKeyboardBacklight(u32),
}

impl ControlState {
    pub fn read() -> Self {
        let wifi_enabled = command_text("nmcli", &["radio", "wifi"])
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("enabled"));

        let wifi_connected = command_text("nmcli", &["-t", "-f", "TYPE,STATE", "device", "status"])
            .is_some_and(|s| {
                s.lines().any(|line| {
                    line.starts_with("wifi:") && line.to_ascii_lowercase().contains("connected")
                })
            });

        let bluetooth_powered = command_text("bluetoothctl", &["show"])
            .is_some_and(|s| s.lines().any(|line| line.trim() == "Powered: yes"));

        Self {
            airplane_mode: false,
            wifi_enabled,
            wifi_connected,
            bluetooth_powered,
            audio_muted: false,
            volume: 1.0,
            system_volume_percent: 100,
            output_volume_percent: 0,
            output_description: String::new(),
            output_is_bluetooth: false,
            output_muted: false,
            outputs: Vec::new(),
            inputs: Vec::new(),
            audio_stream_count: 0,
            brightness_percent: read_brightness(),
            keyboard_backlight: read_keyboard_backlight(),
            wifi_networks: Vec::new(),
            bluetooth_devices: Vec::new(),
            ethernet_devices: Vec::new(),
        }
    }

    pub fn refresh(&mut self) -> bool {
        let mut next = Self::read();
        next.wifi_networks = self.wifi_networks.clone();
        next.bluetooth_devices = self.bluetooth_devices.clone();
        next.ethernet_devices = self.ethernet_devices.clone();
        next.audio_muted = self.audio_muted;
        next.volume = self.volume;
        next.system_volume_percent = self.system_volume_percent;
        next.output_volume_percent = self.output_volume_percent;
        next.output_description = self.output_description.clone();
        next.output_is_bluetooth = self.output_is_bluetooth;
        next.output_muted = self.output_muted;
        next.outputs = self.outputs.clone();
        next.inputs = self.inputs.clone();
        next.audio_stream_count = self.audio_stream_count;

        let changed = *self != next;
        *self = next;
        changed
    }

    pub fn refresh_connectivity(&mut self) -> bool {
        let networks = if self.wifi_enabled {
            read_wifi_networks()
        } else {
            Vec::new()
        };
        let devices = read_bluetooth_devices();

        let changed = self.wifi_networks != networks || self.bluetooth_devices != devices;

        self.wifi_networks = networks;
        self.bluetooth_devices = devices;
        changed
    }

    pub fn perform(&mut self, command: ControlCommand) -> Result<(), String> {
        let result = match &command {
            ControlCommand::SetWifiEnabled(enabled) => {
                let target = if *enabled { "on" } else { "off" };
                run_command("nmcli", &["radio", "wifi", target])
            }
            ControlCommand::ConnectWifi(ssid) => connect_saved_wifi_profile(ssid),
            ControlCommand::SetBluetoothEnabled(enabled) => {
                let target = if *enabled { "on" } else { "off" };
                run_command("bluetoothctl", &["power", target])
            }
            ControlCommand::SetBrightnessPercent(percent) => {
                set_brightness_percent((*percent).min(100))
            }
            ControlCommand::SetKeyboardBacklight(level) => {
                let device = self
                    .keyboard_backlight
                    .as_ref()
                    .map(|item| item.device.clone());
                set_keyboard_backlight_level(device.as_deref(), *level)
            }
        };

        result?;
        self.apply_command_state(command);
        Ok(())
    }

    fn apply_command_state(&mut self, command: ControlCommand) {
        match command {
            ControlCommand::SetWifiEnabled(enabled) => self.wifi_enabled = enabled,
            ControlCommand::ConnectWifi(_) => {}
            ControlCommand::SetBluetoothEnabled(enabled) => self.bluetooth_powered = enabled,
            ControlCommand::SetBrightnessPercent(percent) => {
                self.brightness_percent = Some(percent.min(100));
            }
            ControlCommand::SetKeyboardBacklight(level) => {
                if let Some(backlight) = self.keyboard_backlight.as_mut() {
                    backlight.current = level.min(backlight.maximum);
                }
            }
        }
    }
}

fn connect_saved_wifi_profile(ssid: &str) -> Result<(), String> {
    let profiles = command_text(
        "nmcli",
        &[
            "--terse",
            "--escape",
            "yes",
            "--fields",
            "UUID,TYPE",
            "connection",
            "show",
        ],
    )
    .ok_or_else(|| "Unable to list saved NetworkManager profiles".to_owned())?;

    for line in profiles.lines() {
        let fields = split_nmcli_fields(line);
        if fields.len() < 2 || fields[1].trim() != "802-11-wireless" {
            continue;
        }

        let uuid = fields[0].trim();
        if uuid.is_empty() {
            continue;
        }

        let saved_ssid = command_text(
            "nmcli",
            &[
                "-g",
                "802-11-wireless.ssid",
                "connection",
                "show",
                "uuid",
                uuid,
            ],
        );

        if saved_ssid.as_deref().map(str::trim) == Some(ssid) {
            return run_command("nmcli", &["connection", "up", "uuid", uuid]);
        }
    }

    Err("No saved Wi-Fi profile exists for this network".to_owned())
}

fn split_nmcli_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut escaped = false;

    for character in line.chars() {
        if escaped {
            current.push(character);
            escaped = false;
        } else {
            match character {
                '\\' => escaped = true,
                ':' => {
                    fields.push(std::mem::take(&mut current));
                }
                other => current.push(other),
            }
        }
    }

    if escaped {
        current.push('\\');
    }

    fields.push(current);
    fields
}

fn read_wifi_networks() -> Vec<WifiNetwork> {
    let Some(output) = command_text(
        "nmcli",
        &[
            "--terse",
            "--escape",
            "yes",
            "--fields",
            "IN-USE,SSID,SIGNAL,SECURITY",
            "device",
            "wifi",
            "list",
        ],
    ) else {
        return Vec::new();
    };

    let mut networks: Vec<WifiNetwork> = Vec::new();

    for line in output.lines() {
        let fields = split_nmcli_fields(line);
        if fields.len() < 4 {
            continue;
        }

        let connected = fields[0].trim() == "*";
        let ssid = fields[1].trim().to_owned();
        if ssid.is_empty() {
            continue;
        }

        let signal = fields[2].trim().parse::<u8>().unwrap_or(0).min(100);
        let security = if fields[3].trim().is_empty() {
            "Open".to_owned()
        } else {
            fields[3].trim().to_owned()
        };

        if let Some(existing) = networks.iter_mut().find(|item| item.ssid == ssid) {
            existing.connected |= connected;
            if signal > existing.signal {
                existing.signal = signal;
                existing.security = security;
            }
        } else {
            networks.push(WifiNetwork {
                ssid,
                signal,
                security,
                connected,
            });
        }
    }

    networks.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.signal.cmp(&a.signal))
            .then_with(|| a.ssid.to_lowercase().cmp(&b.ssid.to_lowercase()))
    });

    networks
}

fn read_bluetooth_devices() -> Vec<BluetoothDevice> {
    let Some(output) = command_text("bluetoothctl", &["devices"]) else {
        return Vec::new();
    };

    let mut devices = Vec::new();

    for line in output.lines() {
        let Some(rest) = line.trim().strip_prefix("Device ") else {
            continue;
        };

        let Some((address, name)) = rest.split_once(' ') else {
            continue;
        };

        if address.len() != 17 || name.trim().is_empty() {
            continue;
        }

        devices.push(BluetoothDevice {
            address: address.to_owned(),
            name: name.trim().to_owned(),
        });
    }

    devices.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    devices.dedup_by(|a, b| a.address == b.address);
    devices
}

fn command_text(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn run_command(program: &str, args: &[&str]) -> Result<(), String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("{program}: {error}"))?;

    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{program} exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn set_brightness_percent(percent: u32) -> Result<(), String> {
    const BACKLIGHT: &str = "/sys/class/backlight/intel_backlight/brightness";
    const MAX_BACKLIGHT: &str = "/sys/class/backlight/intel_backlight/max_brightness";

    let maximum = std::fs::read_to_string(MAX_BACKLIGHT)
        .map_err(|error| format!("cannot read maximum brightness: {error}"))?
        .trim()
        .parse::<u64>()
        .map_err(|error| format!("invalid maximum brightness: {error}"))?;

    if maximum == 0 {
        return Err("backlight reports a zero maximum".to_owned());
    }

    let percent = percent.min(100) as u64;
    let value = (maximum.saturating_mul(percent) + 50) / 100;

    let mut child = Command::new("pkexec")
        .arg("/usr/bin/tee")
        .arg(BACKLIGHT)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot start brightness authorization: {error}"))?;

    let write_result = child
        .stdin
        .take()
        .ok_or_else(|| "brightness process has no input pipe".to_owned())?
        .write_all(format!("{value}\n").as_bytes());

    if let Err(error) = write_result {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("cannot send brightness value: {error}"));
    }

    let output = child
        .wait_with_output()
        .map_err(|error| format!("brightness authorization failed: {error}"))?;

    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "pkexec brightness write exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn keyboard_backlight_device() -> Option<(String, PathBuf, u32, u32)> {
    let entries = std::fs::read_dir("/sys/class/leds").ok()?;

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let normalized = name.to_ascii_lowercase();

        if !normalized.contains("kbd_backlight")
            && !normalized.contains("keyboard_backlight")
            && !normalized.contains("keyboard-backlight")
        {
            continue;
        }

        let directory = entry.path();
        let brightness_path = directory.join("brightness");
        let maximum_path = directory.join("max_brightness");

        let Ok(current_text) = std::fs::read_to_string(&brightness_path) else {
            continue;
        };
        let Ok(maximum_text) = std::fs::read_to_string(&maximum_path) else {
            continue;
        };
        let Ok(current) = current_text.trim().parse::<u32>() else {
            continue;
        };
        let Ok(maximum) = maximum_text.trim().parse::<u32>() else {
            continue;
        };

        if maximum > 0 && current <= maximum {
            return Some((name, brightness_path, current, maximum));
        }
    }

    None
}

fn read_keyboard_backlight() -> Option<KeyboardBacklightState> {
    let (device, _path, current, maximum) = keyboard_backlight_device()?;
    Some(KeyboardBacklightState {
        device,
        current,
        maximum,
    })
}

fn set_keyboard_backlight_level(expected_device: Option<&str>, level: u32) -> Result<(), String> {
    let (device, path, _current, maximum) = keyboard_backlight_device()
        .ok_or_else(|| "no supported keyboard backlight was detected".to_owned())?;

    if expected_device != Some(device.as_str()) {
        return Err("keyboard backlight device changed; refresh controls and try again".to_owned());
    }

    let value = level.min(maximum);
    let mut child = Command::new("pkexec")
        .arg("/usr/bin/tee")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot start keyboard backlight authorization: {error}"))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "keyboard backlight process has no input pipe".to_owned())?;

    if let Err(error) = stdin.write_all(format!("{value}\n").as_bytes()) {
        drop(stdin);
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("cannot send keyboard backlight value: {error}"));
    }
    drop(stdin);

    let output = child
        .wait_with_output()
        .map_err(|error| format!("keyboard backlight authorization failed: {error}"))?;

    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "pkexec keyboard backlight write exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn read_brightness() -> Option<u32> {
    let current = std::fs::read_to_string("/sys/class/backlight/intel_backlight/brightness")
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;

    let maximum = std::fs::read_to_string("/sys/class/backlight/intel_backlight/max_brightness")
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;

    if maximum == 0 {
        return None;
    }

    Some((current.saturating_mul(100) / maximum).min(100) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successful_wifi_update_changes_only_wifi_enabled() {
        let mut state = ControlState {
            wifi_connected: true,
            bluetooth_powered: true,
            ..ControlState::default()
        };

        state.apply_command_state(ControlCommand::SetWifiEnabled(false));

        assert!(!state.wifi_enabled);
        assert!(state.wifi_connected);
        assert!(state.bluetooth_powered);
    }

    #[test]
    fn successful_bluetooth_update_preserves_other_state() {
        let mut state = ControlState {
            wifi_enabled: true,
            wifi_connected: true,
            ..ControlState::default()
        };

        state.apply_command_state(ControlCommand::SetBluetoothEnabled(true));

        assert!(state.bluetooth_powered);
        assert!(state.wifi_enabled);
        assert!(state.wifi_connected);
    }

    #[test]
    fn brightness_update_is_clamped_and_preserves_other_state() {
        let mut state = ControlState {
            wifi_enabled: true,
            brightness_percent: Some(40),
            ..ControlState::default()
        };

        state.apply_command_state(ControlCommand::SetBrightnessPercent(150));

        assert_eq!(state.brightness_percent, Some(100));
        assert!(state.wifi_enabled);
    }

    #[test]
    fn keyboard_backlight_update_is_clamped_to_device_maximum() {
        let mut state = ControlState {
            keyboard_backlight: Some(KeyboardBacklightState {
                device: "dell::kbd_backlight".to_owned(),
                current: 1,
                maximum: 2,
            }),
            wifi_enabled: true,
            ..ControlState::default()
        };

        state.apply_command_state(ControlCommand::SetKeyboardBacklight(5));

        let backlight = state.keyboard_backlight.unwrap();
        assert_eq!(backlight.current, 2);
        assert_eq!(backlight.maximum, 2);
        assert!(state.wifi_enabled);
    }
}
