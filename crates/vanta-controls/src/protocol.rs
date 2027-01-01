//! Versioned wire protocol shared by Vanta controls frontends and service.

use serde::{Deserialize, Serialize};

use crate::{
    audio::AudioSnapshot,
    controls::{
        BluetoothDevice, ControlState, EthernetDevice, KeyboardBacklightState, WifiNetwork,
    },
};

pub const PROTOCOL_VERSION: u16 = 1;
pub const MAX_FRAME_SIZE: usize = 64 * 1024;
pub const MAX_CLIENT_ID_LEN: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlStateSnapshot {
    pub airplane_mode: bool,
    pub wifi_enabled: bool,
    pub wifi_connected: bool,
    pub bluetooth_powered: bool,
    pub brightness_percent: Option<u32>,
    pub keyboard_backlight: Option<KeyboardBacklightState>,
    pub wifi_networks: Vec<WifiNetwork>,
    pub bluetooth_devices: Vec<BluetoothDevice>,
    pub ethernet_devices: Vec<EthernetDevice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlSnapshot {
    pub controls: ControlStateSnapshot,
    pub audio: AudioSnapshot,
}

impl ControlSnapshot {
    pub fn from_state(state: &ControlState, audio: AudioSnapshot) -> Self {
        Self {
            controls: ControlStateSnapshot {
                airplane_mode: state.airplane_mode,
                wifi_enabled: state.wifi_enabled,
                wifi_connected: state.wifi_connected,
                bluetooth_powered: state.bluetooth_powered,
                brightness_percent: state.brightness_percent,
                keyboard_backlight: state.keyboard_backlight.clone(),
                wifi_networks: state.wifi_networks.clone(),
                bluetooth_devices: state.bluetooth_devices.clone(),
                ethernet_devices: state.ethernet_devices.clone(),
            },
            audio,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlRequestEnvelope {
    pub protocol_version: u16,
    pub request_id: u64,
    pub client_id: String,
    pub request: ControlRequest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlRequest {
    Hello,
    GetState,
    Subscribe {
        visible: bool,
    },
    Unsubscribe,
    SetWifiEnabled {
        enabled: bool,
    },
    ConnectWifi {
        ssid: String,
    },
    SetBluetoothEnabled {
        enabled: bool,
    },
    SetAirplaneMode {
        enabled: bool,
    },
    SetMasterVolumePercent {
        percent: u32,
    },
    SetOutputVolumePercent {
        percent: u32,
    },
    SetSinkVolumePercent {
        sink_name: String,
        percent: u32,
    },
    SetOutputMuted {
        muted: bool,
    },
    SetSourceVolumePercent {
        source_name: String,
        percent: u32,
    },
    SetSourceMuted {
        source_name: String,
        muted: bool,
    },
    StartMicrophoneMeter {
        source_name: Option<String>,
    },
    StopMicrophoneMeter,
    StartSpeakerRecording {
        source_name: String,
    },
    StopSpeakerRecording,
    StartSpeakerPlayback {
        sink_name: String,
        channel: SpeakerTestChannel,
    },
    StopSpeakerPlayback,
    SetSpeakerPlaybackRoute {
        sink_name: String,
        channel: SpeakerTestChannel,
    },
    SetBrightnessPercent {
        percent: u32,
    },
    SetKeyboardBacklight {
        level: u32,
    },
    RefreshConnectivity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeakerTestChannel {
    Left,
    Right,
    Both,
}

impl ControlRequestEnvelope {
    pub fn validate(&self) -> Result<(), String> {
        if self.protocol_version != PROTOCOL_VERSION {
            return Err(format!(
                "unsupported controls protocol version {}; expected {}",
                self.protocol_version, PROTOCOL_VERSION
            ));
        }
        if self.request_id == 0 {
            return Err("request_id must be nonzero".to_owned());
        }
        if self.client_id.is_empty() || self.client_id.len() > MAX_CLIENT_ID_LEN {
            return Err(format!(
                "client_id must contain 1 to {MAX_CLIENT_ID_LEN} bytes"
            ));
        }
        if !self
            .client_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err("client_id contains unsupported characters".to_owned());
        }

        match &self.request {
            ControlRequest::ConnectWifi { ssid }
                if ssid.is_empty() || ssid.len() > 32 || ssid.chars().any(char::is_control) =>
            {
                Err("invalid Wi-Fi SSID".to_owned())
            }
            ControlRequest::SetMasterVolumePercent { percent }
            | ControlRequest::SetBrightnessPercent { percent }
                if *percent > 100 =>
            {
                Err("percentage must be between 0 and 100".to_owned())
            }
            ControlRequest::SetOutputVolumePercent { percent } if *percent > 150 => {
                Err("output volume must be between 0 and 150".to_owned())
            }
            ControlRequest::SetSinkVolumePercent { sink_name, .. }
                if sink_name.is_empty()
                    || sink_name.len() > 256
                    || sink_name.chars().any(char::is_control) =>
            {
                Err("invalid output sink name".to_owned())
            }
            ControlRequest::SetSinkVolumePercent { percent, .. } if *percent > 150 => {
                Err("output volume must be between 0 and 150".to_owned())
            }
            ControlRequest::SetSourceVolumePercent { source_name, .. }
            | ControlRequest::SetSourceMuted { source_name, .. }
                if source_name.is_empty()
                    || source_name.len() > 256
                    || source_name.chars().any(char::is_control) =>
            {
                Err("invalid input source name".to_owned())
            }
            ControlRequest::SetSourceVolumePercent { percent, .. } if *percent > 150 => {
                Err("input volume must be between 0 and 150".to_owned())
            }
            ControlRequest::StartMicrophoneMeter {
                source_name: Some(source_name),
            } if source_name.is_empty()
                || source_name.len() > 256
                || source_name.chars().any(char::is_control) =>
            {
                Err("invalid microphone source name".to_owned())
            }
            ControlRequest::StartSpeakerRecording { source_name }
                if !valid_audio_node_name(source_name) =>
            {
                Err("invalid speaker-test recording source name".to_owned())
            }
            ControlRequest::StartSpeakerPlayback { sink_name, .. }
            | ControlRequest::SetSpeakerPlaybackRoute { sink_name, .. }
                if !valid_audio_node_name(sink_name) =>
            {
                Err("invalid speaker-test output sink name".to_owned())
            }
            _ => Ok(()),
        }
    }
}

fn valid_audio_node_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 256 && !name.chars().any(char::is_control)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlResponseEnvelope {
    pub protocol_version: u16,
    pub request_id: u64,
    pub response: ControlResponse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlResponse {
    HelloAccepted,
    State {
        snapshot: ControlSnapshot,
    },
    CommandAccepted,
    Error {
        code: ControlErrorCode,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlErrorCode {
    InvalidRequest,
    UnsupportedVersion,
    Unauthorized,
    OperationFailed,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlServerMessage {
    Response { envelope: ControlResponseEnvelope },
    StateChanged { snapshot: ControlSnapshot },
    MicrophoneLevel { peak_milli: u16 },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope(request: ControlRequest) -> ControlRequestEnvelope {
        ControlRequestEnvelope {
            protocol_version: PROTOCOL_VERSION,
            request_id: 1,
            client_id: "vanta-shell".to_owned(),
            request,
        }
    }

    #[test]
    fn accepts_valid_request() {
        assert!(envelope(ControlRequest::GetState).validate().is_ok());
    }

    #[test]
    fn rejects_wrong_protocol_version() {
        let mut request = envelope(ControlRequest::GetState);
        request.protocol_version += 1;
        assert!(request.validate().unwrap_err().contains("version"));
    }

    #[test]
    fn rejects_zero_request_id() {
        let mut request = envelope(ControlRequest::GetState);
        request.request_id = 0;
        assert!(request.validate().unwrap_err().contains("request_id"));
    }

    #[test]
    fn rejects_invalid_percentages() {
        assert!(
            envelope(ControlRequest::SetMasterVolumePercent { percent: 101 })
                .validate()
                .is_err()
        );
        assert!(
            envelope(ControlRequest::SetOutputVolumePercent { percent: 151 })
                .validate()
                .is_err()
        );
        assert!(
            envelope(ControlRequest::SetBrightnessPercent { percent: 101 })
                .validate()
                .is_err()
        );
    }

    #[test]
    fn rejects_invalid_input_source_requests() {
        assert!(envelope(ControlRequest::SetSourceVolumePercent {
            source_name: "mic".to_owned(),
            percent: 151,
        })
        .validate()
        .is_err());

        assert!(envelope(ControlRequest::SetSourceVolumePercent {
            source_name: String::new(),
            percent: 50,
        })
        .validate()
        .is_err());

        assert!(envelope(ControlRequest::SetSourceMuted {
            source_name: "bad\nsource".to_owned(),
            muted: true,
        })
        .validate()
        .is_err());
    }

    #[test]
    fn validates_wifi_ssids() {
        assert!(envelope(ControlRequest::ConnectWifi {
            ssid: "Office WiFi".to_owned(),
        })
        .validate()
        .is_ok());

        for ssid in ["", "bad\nssid"] {
            assert!(envelope(ControlRequest::ConnectWifi {
                ssid: ssid.to_owned(),
            })
            .validate()
            .is_err());
        }

        assert!(envelope(ControlRequest::ConnectWifi {
            ssid: "x".repeat(33),
        })
        .validate()
        .is_err());
    }

    #[test]
    fn request_round_trips_as_json() {
        let request = envelope(ControlRequest::SetWifiEnabled { enabled: true });
        let encoded = serde_json::to_vec(&request).unwrap();
        let decoded: ControlRequestEnvelope = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded, request);
    }
}
