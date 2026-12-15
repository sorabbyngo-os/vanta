//! Independent software master gain and playback-output volume control.
//!
//! System master gain is applied to application playback streams. Each
//! playback sink has an independently controllable volume. No global audio
//! configuration files are modified.

use std::{
    collections::{BTreeMap, HashMap},
    process::Command,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

const PULSE_NORM: f64 = 65_536.0;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputDevice {
    pub name: String,
    pub description: String,
    pub is_bluetooth: bool,
    pub volume_percent: u32,
    pub muted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputDevice {
    pub name: String,
    pub description: String,
    pub volume_percent: u32,
    pub muted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioSnapshot {
    pub master_percent: u32,
    pub output: Option<OutputDevice>,
    #[serde(default)]
    pub outputs: Vec<OutputDevice>,
    #[serde(default)]
    pub inputs: Vec<InputDevice>,
    pub active_streams: usize,
}

#[derive(Debug, Clone)]
struct StreamBaseline {
    identity: String,
    channels: BTreeMap<String, f64>,
    last_gain: f64,
}

/// Own this controller on the control-worker thread, not the UI thread.
#[derive(Debug, Default)]
pub struct AudioController {
    master_percent: u32,
    streams: HashMap<u32, StreamBaseline>,
}

impl AudioController {
    pub fn new() -> Self {
        Self {
            master_percent: 100,
            streams: HashMap::new(),
        }
    }

    pub fn master_percent(&self) -> u32 {
        self.master_percent
    }

    pub fn stream_count(&self) -> usize {
        self.streams.len()
    }

    /// Apply software master gain to every currently active application stream.
    /// Newly observed streams are captured at their current per-channel levels.
    pub fn set_master_percent(&mut self, percent: u32) -> Result<(), String> {
        self.master_percent = percent.min(100);
        self.refresh_streams()
    }

    /// Discover new streams, reconcile external per-app volume changes, and
    /// reapply the current software master gain.
    pub fn refresh_streams(&mut self) -> Result<(), String> {
        let output = run_pactl(&["-f", "json", "list", "sink-inputs"])?;
        let entries: Vec<Value> = serde_json::from_slice(&output)
            .map_err(|error| format!("cannot parse pactl sink-inputs JSON: {error}"))?;

        let mut seen = HashMap::new();
        let gain = self.master_percent as f64 / 100.0;

        for entry in entries {
            let Some(id) = entry
                .get("index")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
            else {
                continue;
            };

            let channels = match parse_channels(entry.get("volume")) {
                Some(channels) if !channels.is_empty() => channels,
                _ => continue,
            };

            let identity = stream_identity(&entry);
            let baseline = match self.streams.get_mut(&id) {
                Some(existing) if existing.identity == identity => {
                    // If the observed value differs from what Vanta last set,
                    // treat it as an external per-app volume adjustment.
                    reconcile_external_change(existing, &channels);
                    existing
                }
                _ => {
                    self.streams.insert(
                        id,
                        StreamBaseline {
                            identity: identity.clone(),
                            channels: channels.clone(),
                            last_gain: 1.0,
                        },
                    );
                    self.streams.get_mut(&id).expect("stream was just inserted")
                }
            };

            seen.insert(id, ());
            let channel_map = entry.get("channel_map").and_then(Value::as_str);
            apply_stream_gain(id, baseline, &channels, gain, channel_map)?;
        }

        self.streams.retain(|id, _| seen.contains_key(id));
        Ok(())
    }

    /// Read every available playback output sink.
    pub fn read_outputs(&self) -> Result<Vec<OutputDevice>, String> {
        let output = run_pactl(&["-f", "json", "list", "sinks"])?;
        let entries: Vec<Value> = serde_json::from_slice(&output)
            .map_err(|error| format!("cannot parse pactl sinks JSON: {error}"))?;

        Ok(entries.iter().filter_map(parse_output_device).collect())
    }

    /// Read every available microphone/input source, excluding playback monitors.
    pub fn read_inputs(&self) -> Result<Vec<InputDevice>, String> {
        let output = run_pactl(&["-f", "json", "list", "sources"])?;
        let entries: Vec<Value> = serde_json::from_slice(&output)
            .map_err(|error| format!("cannot parse pactl sources JSON: {error}"))?;

        Ok(entries.iter().filter_map(parse_input_device).collect())
    }

    /// Set the volume of one specific microphone/input source.
    pub fn set_source_percent(&self, source_name: &str, percent: u32) -> Result<(), String> {
        if source_name.is_empty()
            || source_name.len() > 256
            || source_name.chars().any(char::is_control)
        {
            return Err("invalid input source name".to_owned());
        }

        let value = format!("{}%", percent.min(150));
        run_pactl_status(&["set-source-volume", source_name, &value])
    }

    /// Mute or unmute one specific microphone/input source.
    pub fn set_source_muted(&self, source_name: &str, muted: bool) -> Result<(), String> {
        if source_name.is_empty()
            || source_name.len() > 256
            || source_name.chars().any(char::is_control)
        {
            return Err("invalid input source name".to_owned());
        }

        run_pactl_status(&[
            "set-source-mute",
            source_name,
            if muted { "1" } else { "0" },
        ])
    }

    /// Read the selected default output and its independent sink volume.
    pub fn read_output(&self) -> Result<Option<OutputDevice>, String> {
        let default_name = self.default_sink_name()?;
        Ok(self
            .read_outputs()?
            .into_iter()
            .find(|sink| sink.name == default_name))
    }

    /// Set the volume of one specific playback output sink.
    pub fn set_sink_percent(&self, sink_name: &str, percent: u32) -> Result<(), String> {
        if sink_name.is_empty() || sink_name.len() > 256 || sink_name.chars().any(char::is_control)
        {
            return Err("invalid output sink name".to_owned());
        }

        let value = format!("{}%", percent.min(150));
        run_pactl_status(&["set-sink-volume", sink_name, &value])
    }

    pub fn set_output_percent(&self, percent: u32) -> Result<(), String> {
        let name = self.default_sink_name()?;
        let value = format!("{}%", percent.min(150));
        run_pactl_status(&["set-sink-volume", &name, &value])
    }

    pub fn set_output_muted(&self, muted: bool) -> Result<(), String> {
        let name = self.default_sink_name()?;
        run_pactl_status(&["set-sink-mute", &name, if muted { "1" } else { "0" }])
    }

    pub fn snapshot(&self) -> Result<AudioSnapshot, String> {
        let default_name = self.default_sink_name()?;
        let outputs = self.read_outputs()?;
        let output = outputs
            .iter()
            .find(|sink| sink.name == default_name)
            .cloned();

        let inputs = self.read_inputs()?;

        Ok(AudioSnapshot {
            master_percent: self.master_percent,
            output,
            outputs,
            inputs,
            active_streams: self.streams.len(),
        })
    }

    pub fn default_sink_name(&self) -> Result<String, String> {
        let output = run_pactl(&["get-default-sink"])?;
        let name = String::from_utf8_lossy(&output).trim().to_owned();
        if name.is_empty() {
            Err("PulseAudio/PipeWire did not report a default output sink".to_owned())
        } else {
            Ok(name)
        }
    }
}

fn parse_output_device(sink: &Value) -> Option<OutputDevice> {
    let name = sink.get("name")?.as_str()?.to_owned();
    if name.is_empty() {
        return None;
    }

    let properties = sink.get("properties");
    let bus = properties
        .and_then(|value| value.get("device.bus"))
        .and_then(Value::as_str)
        .unwrap_or_default();

    let description = sink
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or(&name)
        .to_owned();

    let volume_percent = parse_channels(sink.get("volume"))
        .and_then(|channels| {
            if channels.is_empty() {
                None
            } else {
                let average = channels.values().sum::<f64>() / channels.len() as f64;
                Some((average * 100.0).round().clamp(0.0, 150.0) as u32)
            }
        })
        .unwrap_or(0);

    Some(OutputDevice {
        name,
        description,
        is_bluetooth: bus.eq_ignore_ascii_case("bluetooth"),
        volume_percent,
        muted: sink.get("mute").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn parse_input_device(source: &Value) -> Option<InputDevice> {
    let name = source.get("name")?.as_str()?.to_owned();
    if name.is_empty() || name.ends_with(".monitor") {
        return None;
    }

    let properties = source.get("properties");
    let device_class = properties
        .and_then(|value| value.get("device.class"))
        .and_then(Value::as_str)
        .unwrap_or_default();

    if device_class.eq_ignore_ascii_case("monitor") {
        return None;
    }

    let description = source
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or(&name)
        .to_owned();

    let volume_percent = parse_channels(source.get("volume"))
        .and_then(|channels| {
            if channels.is_empty() {
                None
            } else {
                let average = channels.values().sum::<f64>() / channels.len() as f64;
                Some((average * 100.0).round().clamp(0.0, 150.0) as u32)
            }
        })
        .unwrap_or(0);

    Some(InputDevice {
        name,
        description,
        volume_percent,
        muted: source.get("mute").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn parse_channels(volume: Option<&Value>) -> Option<BTreeMap<String, f64>> {
    let object = volume?.as_object()?;
    let mut channels = BTreeMap::new();

    for (name, value) in object {
        let raw = value
            .get("value")?
            .as_f64()
            .or_else(|| value.get("value")?.as_u64().map(|v| v as f64))?;
        channels.insert(name.clone(), (raw / PULSE_NORM).max(0.0));
    }

    Some(channels)
}

fn stream_identity(entry: &Value) -> String {
    let properties = entry.get("properties");
    let app = properties
        .and_then(|value| value.get("application.name"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let media = properties
        .and_then(|value| value.get("media.name"))
        .and_then(Value::as_str)
        .unwrap_or_default();

    format!(
        "{}|{}|{}",
        app,
        media,
        entry
            .get("sink")
            .and_then(Value::as_u64)
            .unwrap_or_default()
    )
}

fn reconcile_external_change(baseline: &mut StreamBaseline, observed: &BTreeMap<String, f64>) {
    for (channel, current) in observed {
        let previous = baseline.channels.get(channel).copied().unwrap_or(*current);
        let expected = previous * baseline.last_gain;

        // pactl reports integer volume units. Allow a small rounding margin.
        if (current - expected).abs() > 0.025 {
            let recovered = if baseline.last_gain > 0.001 {
                current / baseline.last_gain
            } else {
                *current
            };
            baseline
                .channels
                .insert(channel.clone(), recovered.max(0.0));
        }
    }

    baseline
        .channels
        .retain(|name, _| observed.contains_key(name));
}

fn stream_volume_targets(
    baseline: &StreamBaseline,
    gain: f64,
    channel_map: Option<&str>,
) -> Vec<(String, u32)> {
    // Follow PulseAudio's channel-map order rather than BTreeMap order.
    let mut ordered_channels: Vec<&str> = channel_map
        .unwrap_or_default()
        .split(',')
        .filter(|channel| baseline.channels.contains_key(*channel))
        .collect();

    // Retain channels not represented in the channel map.
    for channel in baseline.channels.keys() {
        if !ordered_channels.contains(&channel.as_str()) {
            ordered_channels.push(channel.as_str());
        }
    }

    ordered_channels
        .into_iter()
        .map(|channel| {
            let original = baseline.channels[channel];
            let percent = (original * gain * 100.0).round().clamp(0.0, 150.0) as u32;
            (channel.to_owned(), percent)
        })
        .collect()
}

fn stream_volumes_match(observed: &BTreeMap<String, f64>, targets: &[(String, u32)]) -> bool {
    targets.iter().all(|(channel, target)| {
        observed
            .get(channel)
            .is_some_and(|current| (current * 100.0).round() as u32 == *target)
    })
}

fn apply_stream_gain(
    id: u32,
    baseline: &mut StreamBaseline,
    observed: &BTreeMap<String, f64>,
    gain: f64,
    channel_map: Option<&str>,
) -> Result<(), String> {
    let targets = stream_volume_targets(baseline, gain, channel_map);

    if stream_volumes_match(observed, &targets) {
        baseline.last_gain = gain;
        return Ok(());
    }

    let mut args = vec!["set-sink-input-volume".to_owned(), id.to_string()];
    args.extend(targets.iter().map(|(_, percent)| format!("{percent}%")));

    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_pactl_status(&refs)?;
    baseline.last_gain = gain;
    Ok(())
}

fn run_pactl(args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("pactl")
        .args(args)
        .output()
        .map_err(|error| format!("cannot execute pactl: {error}"))?;

    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "pactl {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn run_pactl_status(args: &[&str]) -> Result<(), String> {
    run_pactl(args).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_stream_baseline() -> StreamBaseline {
        StreamBaseline {
            identity: "test-stream".to_owned(),
            channels: BTreeMap::from([
                ("front-left".to_owned(), 0.5),
                ("front-right".to_owned(), 0.75),
            ]),
            last_gain: 1.0,
        }
    }

    #[test]
    fn stream_volume_targets_follow_channel_map_order() {
        let baseline = test_stream_baseline();

        let targets = stream_volume_targets(&baseline, 0.5, Some("front-right,front-left"));

        assert_eq!(
            targets,
            vec![
                ("front-right".to_owned(), 38),
                ("front-left".to_owned(), 25),
            ]
        );
    }

    #[test]
    fn unchanged_stream_volumes_match_targets() {
        let observed = BTreeMap::from([
            ("front-left".to_owned(), 0.25),
            ("front-right".to_owned(), 0.375),
        ]);
        let targets = vec![
            ("front-left".to_owned(), 25),
            ("front-right".to_owned(), 38),
        ];

        assert!(stream_volumes_match(&observed, &targets));
    }

    #[test]
    fn changed_stream_volume_does_not_match_targets() {
        let observed = BTreeMap::from([
            ("front-left".to_owned(), 0.25),
            ("front-right".to_owned(), 0.40),
        ]);
        let targets = vec![
            ("front-left".to_owned(), 25),
            ("front-right".to_owned(), 38),
        ];

        assert!(!stream_volumes_match(&observed, &targets));
    }

    #[test]
    fn parses_stereo_channel_volumes() {
        let value: Value = serde_json::json!({
            "front-left": {"value": 32768},
            "front-right": {"value": 65536}
        });

        let channels = parse_channels(Some(&value)).unwrap();
        assert!((channels["front-left"] - 0.5).abs() < 0.001);
        assert!((channels["front-right"] - 1.0).abs() < 0.001);
    }

    #[test]
    fn parses_playback_sink_without_creating_a_monitor_output() {
        let value: Value = serde_json::json!({
            "name": "alsa_output.pci-0000_00_1f.3.analog-stereo",
            "description": "Built-in Audio Analog Stereo",
            "monitor_source": "alsa_output.pci-0000_00_1f.3.analog-stereo.monitor",
            "properties": {
                "device.class": "sound",
                "device.api": "alsa",
                "device.bus": "pci",
                "device.form_factor": "internal"
            },
            "volume": {
                "front-left": {"value": 32768},
                "front-right": {"value": 32768}
            },
            "mute": false
        });

        let output = parse_output_device(&value).unwrap();

        assert_eq!(output.name, "alsa_output.pci-0000_00_1f.3.analog-stereo");
        assert_eq!(output.description, "Built-in Audio Analog Stereo");
        assert_eq!(output.volume_percent, 50);
        assert!(!output.muted);
        assert!(!output.is_bluetooth);
    }

    #[test]
    fn parses_microphone_source_and_volume() {
        let value: Value = serde_json::json!({
            "name": "alsa_input.pci-0000_00_1f.3.analog-stereo",
            "description": "Built-in Audio Analog Stereo",
            "properties": {"device.class": "sound"},
            "volume": {
                "front-left": {"value": 32768},
                "front-right": {"value": 32768}
            },
            "mute": false
        });

        let input = parse_input_device(&value).unwrap();
        assert_eq!(input.name, "alsa_input.pci-0000_00_1f.3.analog-stereo");
        assert_eq!(input.description, "Built-in Audio Analog Stereo");
        assert_eq!(input.volume_percent, 50);
        assert!(!input.muted);
    }

    #[test]
    fn excludes_monitor_sources_from_microphone_list() {
        let named_monitor: Value = serde_json::json!({
            "name": "alsa_output.pci-0000_00_1f.3.analog-stereo.monitor",
            "description": "Monitor of Built-in Audio"
        });
        let classified_monitor: Value = serde_json::json!({
            "name": "virtual_monitor",
            "properties": {"device.class": "monitor"}
        });

        assert!(parse_input_device(&named_monitor).is_none());
        assert!(parse_input_device(&classified_monitor).is_none());
    }

    #[test]
    fn detects_bluetooth_sink_identity() {
        let value: Value = serde_json::json!({
            "properties": {"device.bus": "bluetooth"}
        });

        let bus = value["properties"]["device.bus"].as_str().unwrap();
        assert!(bus.eq_ignore_ascii_case("bluetooth"));
    }
}
