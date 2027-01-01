use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, sync::mpsc::TryRecvError};

use serde::{Deserialize, Serialize};

use crate::speaker_test::SpeakerTestController;

use vanta_system::{
    network::{NetworkDeviceState, NetworkDeviceType, NetworkEvent},
    SystemBus,
};

use vanta_controls::{
    audio::AudioController,
    audio::AudioSnapshot,
    audio_capture::MicrophoneCapture,
    controls::{ControlCommand, ControlState},
    protocol::{ControlErrorCode, ControlRequest, ControlResponse, ControlSnapshot},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AirplaneRestoreSnapshot {
    wifi_enabled: bool,
    wwan_enabled: bool,
    bluetooth_adapters: Vec<(String, bool)>,
}

pub struct ControlBackend {
    state: ControlState,
    airplane_restore: Option<AirplaneRestoreSnapshot>,
    audio: AudioController,
    audio_snapshot: AudioSnapshot,
    microphone_capture: Option<MicrophoneCapture>,
    microphone_source: Option<String>,
    speaker_test: Option<SpeakerTestController>,
    system_bus: Option<SystemBus>,
    network_events: Option<vanta_system::monitor::MonitorReceiver<NetworkEvent>>,
}

impl ControlBackend {
    pub fn new() -> Self {
        let audio = AudioController::new();
        let audio_snapshot = AudioSnapshot {
            master_percent: audio.master_percent(),
            output: None,
            outputs: Vec::new(),
            inputs: Vec::new(),
            active_streams: audio.stream_count(),
        };

        let system_bus = SystemBus::connect().ok();
        let network_events = system_bus
            .as_ref()
            .and_then(|bus| bus.subscribe_network_events().ok());

        let airplane_restore = match load_airplane_restore() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                eprintln!("controls: cannot load Airplane Mode recovery state: {error}");
                None
            }
        };
        let mut state = ControlState::read();
        state.airplane_mode = airplane_restore.is_some();

        let mut backend = Self {
            state,
            airplane_restore,
            audio,
            audio_snapshot,
            microphone_capture: None,
            microphone_source: None,
            speaker_test: None,
            system_bus,
            network_events,
        };

        if let Err(error) = backend.refresh_audio_state() {
            eprintln!("controls: initial audio refresh failed: {error}");
        }

        backend
    }

    pub fn refresh_network_events(&mut self) -> Option<ControlSnapshot> {
        let mut ethernet_changed = false;
        let mut disconnected = false;

        if let Some(receiver) = &self.network_events {
            loop {
                match receiver.try_recv() {
                    Ok(event) => match event {
                        NetworkEvent::ManagerStateChanged { .. }
                        | NetworkEvent::DeviceAdded { .. }
                        | NetworkEvent::DeviceRemoved { .. }
                        | NetworkEvent::DeviceStateChanged { .. }
                        | NetworkEvent::EthernetCarrierChanged { .. } => {
                            ethernet_changed = true;
                        }
                        NetworkEvent::MonitorError { message } => {
                            eprintln!("controls: network monitor: {message}");
                        }
                        _ => {}
                    },
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }

        if disconnected {
            self.network_events = None;
        }

        if !ethernet_changed {
            return None;
        }

        let previous = self.current_snapshot();
        self.refresh_ethernet_state();
        let current = self.current_snapshot();

        (current != previous).then_some(current)
    }

    pub fn refresh(&mut self) -> Result<Option<ControlSnapshot>, String> {
        let previous = self.current_snapshot();

        self.state.refresh();
        self.state.airplane_mode = self.airplane_restore.is_some();
        self.refresh_ethernet_state();
        let audio_result = self.refresh_audio_state();
        let current = self.current_snapshot();

        if current != previous {
            if let Err(error) = audio_result {
                eprintln!("controls: audio refresh failed after state change: {error}");
            }
            return Ok(Some(current));
        }

        audio_result.map(|()| None)
    }

    fn refresh_ethernet_state(&mut self) {
        if let Some(bus) = &self.system_bus {
            match bus.network_snapshot() {
                Ok(snapshot) => {
                    self.state.ethernet_devices = snapshot
                        .devices
                        .into_iter()
                        .filter(|device| device.device_type == NetworkDeviceType::Ethernet)
                        .map(|device| vanta_controls::controls::EthernetDevice {
                            interface: device.interface,
                            carrier_connected: device.link_connected.unwrap_or(false),
                            activated: device.state == NetworkDeviceState::Activated,
                        })
                        .collect();
                }
                Err(error) => eprintln!("controls: Ethernet refresh failed: {error}"),
            }
        }
    }

    fn current_snapshot(&self) -> ControlSnapshot {
        ControlSnapshot::from_state(&self.state, self.audio_snapshot.clone())
    }

    pub fn dispatch(&mut self, request: ControlRequest) -> ControlResponse {
        match request {
            ControlRequest::Hello => ControlResponse::HelloAccepted,

            ControlRequest::GetState => self.state_response(),

            ControlRequest::Subscribe { .. } | ControlRequest::Unsubscribe => {
                ControlResponse::CommandAccepted
            }

            ControlRequest::RefreshConnectivity => {
                self.state.refresh_connectivity();
                self.refresh_ethernet_state();
                self.state_response()
            }

            ControlRequest::SetWifiEnabled { enabled } => {
                self.perform_control(ControlCommand::SetWifiEnabled(enabled))
            }

            ControlRequest::ConnectWifi { ssid } => {
                self.perform_control(ControlCommand::ConnectWifi(ssid))
            }

            ControlRequest::SetBluetoothEnabled { enabled } => {
                self.perform_control(ControlCommand::SetBluetoothEnabled(enabled))
            }

            ControlRequest::SetAirplaneMode { enabled } => self.set_airplane_mode(enabled),

            ControlRequest::SetBrightnessPercent { percent } => {
                self.perform_control(ControlCommand::SetBrightnessPercent(percent))
            }

            ControlRequest::SetKeyboardBacklight { level } => {
                let Some(backlight) = self.state.keyboard_backlight.as_ref() else {
                    return Self::operation_error("No keyboard backlight device is available");
                };

                if level > backlight.maximum {
                    return Self::operation_error(&format!(
                        "Keyboard backlight level must be between 0 and {}",
                        backlight.maximum
                    ));
                }

                self.perform_control(ControlCommand::SetKeyboardBacklight(level))
            }

            ControlRequest::SetMasterVolumePercent { percent } => {
                let result = self.audio.set_master_percent(percent);
                self.finish_audio_mutation(result)
            }

            ControlRequest::SetOutputVolumePercent { percent } => {
                let result = self.audio.set_output_percent(percent);
                self.finish_audio_mutation(result)
            }

            ControlRequest::SetSinkVolumePercent { sink_name, percent } => {
                let result = self.audio.set_sink_percent(&sink_name, percent);
                self.finish_audio_mutation(result)
            }

            ControlRequest::SetOutputMuted { muted } => {
                let result = self.audio.set_output_muted(muted);
                self.finish_audio_mutation(result)
            }

            ControlRequest::SetSourceVolumePercent {
                source_name,
                percent,
            } => {
                let result = self.audio.set_source_percent(&source_name, percent);
                self.finish_audio_mutation(result)
            }

            ControlRequest::SetSourceMuted { source_name, muted } => {
                let result = self.audio.set_source_muted(&source_name, muted);
                self.finish_audio_mutation(result)
            }

            ControlRequest::StartMicrophoneMeter { source_name } => {
                self.start_microphone_meter(source_name)
            }

            ControlRequest::StopMicrophoneMeter => {
                self.stop_microphone_meter();
                ControlResponse::CommandAccepted
            }

            ControlRequest::StartSpeakerRecording { source_name } => {
                self.with_speaker_test(|test| test.start_recording(&source_name))
            }

            ControlRequest::StopSpeakerRecording => {
                self.with_speaker_test(SpeakerTestController::stop_recording)
            }

            ControlRequest::StartSpeakerPlayback { sink_name, channel } => {
                self.with_speaker_test(|test| test.start_playback(&sink_name, channel))
            }

            ControlRequest::StopSpeakerPlayback => self.with_speaker_test(|test| {
                test.stop_playback();
                Ok(())
            }),

            ControlRequest::SetSpeakerPlaybackRoute { sink_name, channel } => {
                self.with_speaker_test(|test| test.set_playback_route(&sink_name, channel))
            }
        }
    }

    fn start_microphone_meter(&mut self, source_name: Option<String>) -> ControlResponse {
        if self.microphone_capture.is_some()
            && self.microphone_source.as_deref() == source_name.as_deref()
        {
            return ControlResponse::CommandAccepted;
        }

        self.stop_microphone_meter();
        match MicrophoneCapture::start(source_name.as_deref()) {
            Ok(capture) => {
                self.microphone_capture = Some(capture);
                self.microphone_source = source_name;
                ControlResponse::CommandAccepted
            }
            Err(error) => {
                Self::operation_error(&format!("Could not start microphone meter: {error}"))
            }
        }
    }

    pub fn stop_microphone_meter(&mut self) {
        if let Some(mut capture) = self.microphone_capture.take() {
            capture.stop();
        }
        self.microphone_source = None;
    }

    fn with_speaker_test(
        &mut self,
        operation: impl FnOnce(&mut SpeakerTestController) -> Result<(), String>,
    ) -> ControlResponse {
        if self.speaker_test.is_none() {
            match SpeakerTestController::new() {
                Ok(controller) => self.speaker_test = Some(controller),
                Err(error) => return Self::operation_error(&error),
            }
        }

        let result = operation(self.speaker_test.as_mut().expect("controller initialized"));
        match result {
            Ok(()) => ControlResponse::CommandAccepted,
            Err(error) => Self::operation_error(&error),
        }
    }

    pub fn stop_speaker_test(&mut self) {
        if let Some(mut test) = self.speaker_test.take() {
            test.stop_all();
        }
    }

    pub fn refresh_speaker_test(&mut self) {
        if let Some(test) = self.speaker_test.as_mut() {
            test.refresh();
        }
    }

    pub fn microphone_peak_milli(&self) -> Option<u16> {
        self.microphone_capture
            .as_ref()
            .map(|capture| (capture.peak().clamp(0.0, 1.0) * 1000.0).round() as u16)
    }

    fn set_airplane_mode(&mut self, enabled: bool) -> ControlResponse {
        if enabled {
            if self.airplane_restore.is_some() {
                self.state.airplane_mode = true;
                return self.state_response();
            }

            let Some(bus) = self.system_bus.as_ref() else {
                return Self::operation_error(
                    "System bus is unavailable; Airplane Mode cannot control radios",
                );
            };

            let network = match bus.network_snapshot() {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    return Self::operation_error(&format!(
                        "Could not read radio state before enabling Airplane Mode: {error}"
                    ));
                }
            };

            let bluetooth = match bus.bluetooth_snapshot() {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    return Self::operation_error(&format!(
                        "Could not inspect Bluetooth adapters before enabling Airplane Mode: {error}"
                    ));
                }
            };

            let restore = AirplaneRestoreSnapshot {
                wifi_enabled: network.wifi_enabled,
                wwan_enabled: network.wwan_enabled,
                bluetooth_adapters: bluetooth
                    .adapters
                    .into_iter()
                    .map(|adapter| (adapter.object_path, adapter.powered))
                    .collect(),
            };

            if let Err(error) = save_airplane_restore(&restore) {
                return Self::operation_error(&format!(
                    "Could not persist radio recovery state; no radios were changed: {error}"
                ));
            }

            self.airplane_restore = Some(restore.clone());

            let mut failures = Vec::new();

            if restore.wifi_enabled {
                if let Err(error) = bus.set_wifi_enabled(false) {
                    failures.push(format!("Wi-Fi: {error}"));
                }
            }

            if failures.is_empty() && restore.wwan_enabled {
                if let Err(error) = bus.set_wwan_enabled(false) {
                    failures.push(format!("mobile broadband: {error}"));
                }
            }

            if failures.is_empty() {
                for (path, powered) in &restore.bluetooth_adapters {
                    if *powered {
                        if let Err(error) = bus.set_bluetooth_adapter_power(path, false) {
                            failures.push(format!("Bluetooth adapter {path}: {error}"));
                            break;
                        }
                    }
                }
            }

            if !failures.is_empty() {
                let rollback = restore_airplane_radios(bus, &restore);
                if rollback.is_empty() {
                    self.airplane_restore = None;
                    if let Err(error) = remove_airplane_restore() {
                        eprintln!(
                            "controls: could not remove recovered Airplane Mode state: {error}"
                        );
                    }
                    self.state.airplane_mode = false;
                    return Self::operation_error(&format!(
                        "Airplane Mode activation failed and radio states were restored: {}",
                        failures.join("; ")
                    ));
                }

                self.state.airplane_mode = true;
                return Self::operation_error(&format!(
                    "Airplane Mode activation failed: {}. Recovery is still pending: {}",
                    failures.join("; "),
                    rollback.join("; ")
                ));
            }

            self.state.airplane_mode = true;
            self.state.refresh_connectivity();
            return self.state_response();
        }

        let Some(restore) = self.airplane_restore.clone() else {
            self.state.airplane_mode = false;
            return self.state_response();
        };

        let Some(bus) = self.system_bus.as_ref() else {
            return Self::operation_error(
                "System bus is unavailable; saved radio states have been retained for recovery",
            );
        };

        let failures = restore_airplane_radios(bus, &restore);
        if !failures.is_empty() {
            self.state.airplane_mode = true;
            return Self::operation_error(&format!(
                "Could not restore all radio states; Airplane Mode recovery remains pending: {}",
                failures.join("; ")
            ));
        }

        if let Err(error) = remove_airplane_restore() {
            self.state.airplane_mode = true;
            return Self::operation_error(&format!(
                "Radios were restored, but the recovery file could not be removed: {error}"
            ));
        }

        self.airplane_restore = None;
        self.state.airplane_mode = false;
        self.state.refresh_connectivity();
        self.state_response()
    }

    fn perform_control(&mut self, command: ControlCommand) -> ControlResponse {
        let refresh_connectivity = matches!(&command, ControlCommand::ConnectWifi(_));

        match self.state.perform(command) {
            Err(error) => Self::operation_error(&error),
            Ok(()) => {
                if refresh_connectivity {
                    self.state.refresh_connectivity();
                }
                self.state_response()
            }
        }
    }

    fn finish_audio_mutation(&mut self, result: Result<(), String>) -> ControlResponse {
        let refresh_result = self.refresh_audio_state();

        match audio_mutation_status(&result, &refresh_result) {
            Err(error) => Self::operation_error(&error),
            Ok(true) => self.state_response(),
            Ok(false) => {
                if let Err(error) = refresh_result {
                    eprintln!("controls: post-mutation audio refresh failed: {error}");
                }
                ControlResponse::CommandAccepted
            }
        }
    }

    fn refresh_audio_state(&mut self) -> Result<(), String> {
        let mut errors = Vec::new();

        if let Err(error) = self.audio.refresh_streams() {
            errors.push(format!("stream refresh: {error}"));
        }

        match self.audio.read_outputs() {
            Ok(outputs) => {
                let default_name = self.audio.default_sink_name().ok();
                self.audio_snapshot.output = outputs
                    .iter()
                    .find(|sink| Some(sink.name.as_str()) == default_name.as_deref())
                    .cloned();
                self.audio_snapshot.outputs = outputs;
            }
            Err(error) => errors.push(format!("output refresh: {error}")),
        }

        match self.audio.read_inputs() {
            Ok(inputs) => self.audio_snapshot.inputs = inputs,
            Err(error) => errors.push(format!("input refresh: {error}")),
        }

        self.audio_snapshot.master_percent = self.audio.master_percent();
        self.audio_snapshot.active_streams = self.audio.stream_count();

        self.state.system_volume_percent = self.audio_snapshot.master_percent;
        self.state.volume = self.audio_snapshot.master_percent as f32 / 100.0;
        self.state.audio_stream_count = self.audio_snapshot.active_streams;

        if let Some(output) = &self.audio_snapshot.output {
            self.state.output_volume_percent = output.volume_percent;
            self.state.output_description = output.description.clone();
            self.state.output_is_bluetooth = output.is_bluetooth;
            self.state.output_muted = output.muted;
            self.state.audio_muted = output.muted;
        } else {
            self.state.output_volume_percent = 0;
            self.state.output_description.clear();
            self.state.output_is_bluetooth = false;
            self.state.output_muted = false;
            self.state.audio_muted = false;
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    fn state_response(&self) -> ControlResponse {
        ControlResponse::State {
            snapshot: self.current_snapshot(),
        }
    }

    fn operation_error(message: &str) -> ControlResponse {
        ControlResponse::Error {
            code: ControlErrorCode::OperationFailed,
            message: message.to_owned(),
        }
    }
}

fn airplane_restore_path() -> Result<PathBuf, String> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .ok_or_else(|| "neither XDG_STATE_HOME nor HOME is set".to_owned())?;

    Ok(base.join("vanta/airplane-mode.json"))
}

fn save_airplane_restore(snapshot: &AirplaneRestoreSnapshot) -> Result<(), String> {
    let path = airplane_restore_path()?;
    let parent = path
        .parent()
        .ok_or_else(|| "invalid Airplane Mode state path".to_owned())?;

    fs::create_dir_all(parent)
        .map_err(|error| format!("could not create state directory: {error}"))?;
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
        .map_err(|error| format!("could not secure state directory: {error}"))?;

    let temporary = parent.join(format!(".airplane-mode.{}.tmp", std::process::id()));
    let data = serde_json::to_vec(snapshot)
        .map_err(|error| format!("could not encode recovery state: {error}"))?;

    fs::write(&temporary, data)
        .map_err(|error| format!("could not write recovery state: {error}"))?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("could not secure recovery state: {error}"))?;
    fs::rename(&temporary, &path)
        .map_err(|error| format!("could not atomically save recovery state: {error}"))?;

    Ok(())
}

fn load_airplane_restore() -> Result<Option<AirplaneRestoreSnapshot>, String> {
    let path = airplane_restore_path()?;
    if !path.exists() {
        return Ok(None);
    }

    let data = fs::read(path).map_err(|error| format!("could not read recovery state: {error}"))?;
    let snapshot = serde_json::from_slice(&data)
        .map_err(|error| format!("invalid recovery state: {error}"))?;

    Ok(Some(snapshot))
}

fn remove_airplane_restore() -> Result<(), String> {
    let path = airplane_restore_path()?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("could not remove recovery state: {error}")),
    }
}

fn restore_airplane_radios(bus: &SystemBus, snapshot: &AirplaneRestoreSnapshot) -> Vec<String> {
    let mut failures = Vec::new();

    if let Err(error) = bus.set_wifi_enabled(snapshot.wifi_enabled) {
        failures.push(format!("Wi-Fi: {error}"));
    }

    if let Err(error) = bus.set_wwan_enabled(snapshot.wwan_enabled) {
        failures.push(format!("mobile broadband: {error}"));
    }

    for (path, powered) in &snapshot.bluetooth_adapters {
        if let Err(error) = bus.set_bluetooth_adapter_power(path, *powered) {
            failures.push(format!("Bluetooth adapter {path}: {error}"));
        }
    }

    failures
}

fn audio_mutation_status(
    mutation_result: &Result<(), String>,
    refresh_result: &Result<(), String>,
) -> Result<bool, String> {
    match mutation_result {
        Err(error) => Err(error.clone()),
        Ok(()) => Ok(refresh_result.is_ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_audio_mutation_remains_an_error() {
        let result = Err("mutation failed".to_owned());
        let refresh = Ok(());

        assert_eq!(
            audio_mutation_status(&result, &refresh),
            Err("mutation failed".to_owned())
        );
    }

    #[test]
    fn successful_audio_mutation_with_successful_refresh_returns_state_status() {
        let result = Ok(());
        let refresh = Ok(());

        assert_eq!(audio_mutation_status(&result, &refresh), Ok(true));
    }

    #[test]
    fn successful_audio_mutation_with_failed_refresh_is_acknowledged() {
        let result = Ok(());
        let refresh = Err("audio read failed".to_owned());

        assert_eq!(audio_mutation_status(&result, &refresh), Ok(false));
    }

    #[test]
    fn backend_accepts_hello() {
        let mut backend = ControlBackend::new();
        assert_eq!(
            backend.dispatch(ControlRequest::Hello),
            ControlResponse::HelloAccepted
        );
    }

    #[test]
    fn backend_rejects_unavailable_keyboard_backlight() {
        let mut backend = ControlBackend::new();
        backend.state.keyboard_backlight = None;

        let response = backend.dispatch(ControlRequest::SetKeyboardBacklight { level: 1 });

        assert!(matches!(
            response,
            ControlResponse::Error {
                code: ControlErrorCode::OperationFailed,
                ..
            }
        ));
    }
}
