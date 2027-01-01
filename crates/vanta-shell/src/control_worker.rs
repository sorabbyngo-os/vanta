use std::{
    sync::{mpsc, Arc, Mutex},
    thread::{self, JoinHandle},
};

use smithay_client_toolkit::reexports::calloop::channel;

use crate::render::quick_settings::{ControlAction, ControlState};
use vanta_controls::protocol::{ControlRequest, ControlSnapshot};
use vanta_controls_client::{ClientEvent, ControlsClient};

pub enum ControlEvent {
    State(ControlState),
}

pub struct ControlWorker {
    client: Option<ControlsClient>,
    latest_state: Arc<Mutex<ControlState>>,
    event_bridge: Option<JoinHandle<()>>,
}

impl ControlWorker {
    pub fn new(event_sender: channel::Sender<ControlEvent>) -> std::io::Result<Self> {
        let (client_sender, client_receiver) = mpsc::channel();

        let client =
            ControlsClient::new(format!("vanta-shell-{}", std::process::id()), client_sender)?;

        let latest_state = Arc::new(Mutex::new(ControlState::default()));
        let bridge_state = Arc::clone(&latest_state);

        let event_bridge = thread::Builder::new()
            .name("vanta-shell-controls-events".into())
            .spawn(move || {
                while let Ok(event) = client_receiver.recv() {
                    match event {
                        ClientEvent::Snapshot(snapshot) => {
                            let state = state_from_snapshot(snapshot);

                            if let Ok(mut latest) = bridge_state.lock() {
                                *latest = state.clone();
                            }

                            if event_sender.send(ControlEvent::State(state)).is_err() {
                                break;
                            }
                        }
                        ClientEvent::Error(message) => {
                            eprintln!("vanta-shell: {message}");
                        }
                    }
                }
            })?;

        Ok(Self {
            client: Some(client),
            latest_state,
            event_bridge: Some(event_bridge),
        })
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        self.client
            .as_ref()
            .ok_or_else(|| "Controls client is unavailable".to_owned())?
            .set_visible(visible)
    }

    pub fn refresh_connectivity(&self) -> Result<(), String> {
        self.client
            .as_ref()
            .ok_or_else(|| "Controls client is unavailable".to_owned())?
            .refresh_connectivity()
    }

    pub fn perform(&self, action: ControlAction) -> Result<(), String> {
        let request = match action {
            ControlAction::ConnectWifi(ssid) => Some(ControlRequest::ConnectWifi { ssid }),
            ControlAction::ToggleWifi => {
                let state = self
                    .latest_state
                    .lock()
                    .map_err(|_| "Controls state lock is poisoned".to_owned())?;
                Some(ControlRequest::SetWifiEnabled {
                    enabled: !state.wifi_enabled,
                })
            }
            ControlAction::ToggleBluetooth => {
                let state = self
                    .latest_state
                    .lock()
                    .map_err(|_| "Controls state lock is poisoned".to_owned())?;
                Some(ControlRequest::SetBluetoothEnabled {
                    enabled: !state.bluetooth_powered,
                })
            }
            ControlAction::ToggleAirplaneMode => {
                let state = self
                    .latest_state
                    .lock()
                    .map_err(|_| "Controls state lock is poisoned".to_owned())?;
                Some(ControlRequest::SetAirplaneMode {
                    enabled: !state.airplane_mode,
                })
            }
            ControlAction::ToggleMute => {
                let state = self
                    .latest_state
                    .lock()
                    .map_err(|_| "Controls state lock is poisoned".to_owned())?;
                Some(ControlRequest::SetOutputMuted {
                    muted: !state.output_muted,
                })
            }
            ControlAction::SetVolumePercent(percent)
            | ControlAction::SetSystemVolumePercent(percent) => {
                Some(ControlRequest::SetMasterVolumePercent {
                    percent: percent.min(100),
                })
            }
            ControlAction::SetOutputVolumePercent(percent) => {
                Some(ControlRequest::SetOutputVolumePercent {
                    percent: percent.min(150),
                })
            }
            ControlAction::SetSinkVolumePercent { sink_name, percent } => {
                Some(ControlRequest::SetSinkVolumePercent {
                    sink_name,
                    percent: percent.min(150),
                })
            }
            ControlAction::SetSourceVolumePercent {
                source_name,
                percent,
            } => Some(ControlRequest::SetSourceVolumePercent {
                source_name,
                percent: percent.min(150),
            }),
            ControlAction::SetSourceMuted { source_name, muted } => {
                Some(ControlRequest::SetSourceMuted { source_name, muted })
            }
            ControlAction::SetBrightnessPercent(percent) => {
                Some(ControlRequest::SetBrightnessPercent {
                    percent: percent.min(100),
                })
            }
            ControlAction::SetKeyboardBacklight(level) => {
                Some(ControlRequest::SetKeyboardBacklight { level })
            }
            _ => None,
        };

        if let Some(request) = request {
            self.client
                .as_ref()
                .ok_or_else(|| "Controls client is unavailable".to_owned())?
                .request(request)?;
        }

        Ok(())
    }
}

fn state_from_snapshot(snapshot: ControlSnapshot) -> ControlState {
    let outputs = snapshot.audio.outputs;
    let inputs = snapshot.audio.inputs;
    let output = snapshot.audio.output;

    let (output_volume_percent, output_description, output_is_bluetooth, output_muted) =
        match output {
            Some(output) => (
                output.volume_percent,
                output.description,
                output.is_bluetooth,
                output.muted,
            ),
            None => (0, String::new(), false, false),
        };

    ControlState {
        airplane_mode: snapshot.controls.airplane_mode,
        wifi_enabled: snapshot.controls.wifi_enabled,
        wifi_connected: snapshot.controls.wifi_connected,
        bluetooth_powered: snapshot.controls.bluetooth_powered,
        audio_muted: output_muted,
        system_volume_percent: snapshot.audio.master_percent,
        output_volume_percent,
        output_description,
        output_is_bluetooth,
        output_muted,
        outputs,
        inputs,
        audio_stream_count: snapshot.audio.active_streams,
        volume: snapshot.audio.master_percent as f32 / 100.0,
        brightness_percent: snapshot.controls.brightness_percent,
        keyboard_backlight: snapshot.controls.keyboard_backlight,
        wifi_networks: snapshot.controls.wifi_networks,
        bluetooth_devices: snapshot.controls.bluetooth_devices,
        ethernet_devices: snapshot.controls.ethernet_devices,
    }
}

impl Drop for ControlWorker {
    fn drop(&mut self) {
        // Stop the socket worker first. Its event channel then closes,
        // allowing the bridge thread to exit before we return.
        self.client.take();

        if let Some(bridge) = self.event_bridge.take() {
            let _ = bridge.join();
        }
    }
}
