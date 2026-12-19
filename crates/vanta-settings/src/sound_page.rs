use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, ComboBoxText, Grid, Label, Orientation, ProgressBar, Scale, ToggleButton,
};
use std::{
    cell::Cell,
    cell::RefCell,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    rc::Rc,
    sync::mpsc,
    thread,
    time::Duration,
};
use vanta_controls::{
    audio::AudioSnapshot,
    protocol::{ControlRequest, SpeakerTestChannel, PROTOCOL_VERSION},
};

#[derive(Debug)]
enum ClientEvent {
    Connected,
    Disconnected,
    Snapshot(AudioSnapshot),
    MicrophoneLevel(u16),
    OperationError(String),
    MeterStopped,
}

#[derive(Debug)]
pub enum SoundPageCommand {
    SetVisible(bool),
    Request(ControlRequest),
}

fn socket_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("vanta-controls.sock"))
}

fn send_request(stream: &mut UnixStream, id: u64, request: ControlRequest) -> std::io::Result<()> {
    let value = serde_json::json!({
        "protocol_version": PROTOCOL_VERSION,
        "request_id": id,
        "client_id": "vanta-settings-gtk",
        "request": request
    });
    serde_json::to_writer(&mut *stream, &value)?;
    stream.write_all(b"\n")?;
    stream.flush()
}

fn parse_server_message(line: &str) -> Option<ClientEvent> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    match value.get("type")?.as_str()? {
        "state_changed" => {
            let snapshot =
                serde_json::from_value(value.get("snapshot")?.get("audio")?.clone()).ok()?;
            Some(ClientEvent::Snapshot(snapshot))
        }
        "microphone_level" => {
            let peak = value.get("peak_milli")?.as_u64()?;
            Some(ClientEvent::MicrophoneLevel(peak.min(1000) as u16))
        }
        "response" => {
            let response = value.get("envelope")?.get("response")?;

            match response.get("type")?.as_str()? {
                "state" => {
                    let snapshot =
                        serde_json::from_value(response.get("snapshot")?.get("audio")?.clone())
                            .ok()?;
                    Some(ClientEvent::Snapshot(snapshot))
                }
                "error" => Some(ClientEvent::OperationError(
                    response.get("message")?.as_str()?.to_owned(),
                )),
                _ => None,
            }
        }
        _ => None,
    }
}

fn start_client(updates: mpsc::Sender<ClientEvent>) -> mpsc::Sender<SoundPageCommand> {
    let (tx, rx) = mpsc::channel::<SoundPageCommand>();

    thread::spawn(move || {
        let Some(path) = socket_path() else {
            let _ = updates.send(ClientEvent::Disconnected);
            return;
        };

        let Ok(mut writer) = UnixStream::connect(path) else {
            let _ = updates.send(ClientEvent::Disconnected);
            return;
        };

        let Ok(reader_stream) = writer.try_clone() else {
            let _ = updates.send(ClientEvent::Disconnected);
            return;
        };

        if send_request(&mut writer, 1, ControlRequest::Hello).is_err() {
            let _ = updates.send(ClientEvent::Disconnected);
            return;
        }

        let mut reader = BufReader::new(reader_stream);
        let mut line = String::new();

        match reader.read_line(&mut line) {
            Ok(count) if count > 0 => {
                if let Some(ClientEvent::OperationError(error)) = parse_server_message(&line) {
                    let _ = updates.send(ClientEvent::OperationError(error));
                    return;
                }
                let _ = updates.send(ClientEvent::Connected);
            }
            _ => {
                let _ = updates.send(ClientEvent::Disconnected);
                return;
            }
        }

        let reader_updates = updates.clone();
        thread::spawn(move || {
            let mut input = reader;
            loop {
                let mut line = String::new();
                match input.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if let Some(event) = parse_server_message(&line) {
                            let _ = reader_updates.send(event);
                        }
                    }
                }
            }
            let _ = reader_updates.send(ClientEvent::Disconnected);
        });

        let mut id = 2u64;
        let mut subscribed = false;
        let mut meter_active = false;
        let mut speaker_recording = false;
        let mut speaker_playback = false;

        while let Ok(command) = rx.recv() {
            let result = match command {
                SoundPageCommand::SetVisible(true) => {
                    if subscribed {
                        continue;
                    }
                    let result =
                        send_request(&mut writer, id, ControlRequest::Subscribe { visible: true });
                    if result.is_ok() {
                        subscribed = true;
                    }
                    result
                }
                SoundPageCommand::SetVisible(false) => {
                    if speaker_playback {
                        let result =
                            send_request(&mut writer, id, ControlRequest::StopSpeakerPlayback);
                        if result.is_err() {
                            break;
                        }
                        id = id.saturating_add(1);
                        speaker_playback = false;
                    }
                    if speaker_recording {
                        let result =
                            send_request(&mut writer, id, ControlRequest::StopSpeakerRecording);
                        if result.is_err() {
                            break;
                        }
                        id = id.saturating_add(1);
                        speaker_recording = false;
                    }
                    if meter_active {
                        let result =
                            send_request(&mut writer, id, ControlRequest::StopMicrophoneMeter);
                        if result.is_err() {
                            break;
                        }
                        id = id.saturating_add(1);
                        meter_active = false;
                        let _ = updates.send(ClientEvent::MeterStopped);
                    }

                    if subscribed {
                        let result = send_request(&mut writer, id, ControlRequest::Unsubscribe);
                        if result.is_ok() {
                            subscribed = false;
                        }
                        result
                    } else {
                        continue;
                    }
                }
                SoundPageCommand::Request(request) => {
                    let starting = matches!(&request, ControlRequest::StartMicrophoneMeter { .. });
                    let stopping = matches!(&request, ControlRequest::StopMicrophoneMeter);
                    let recording =
                        matches!(&request, ControlRequest::StartSpeakerRecording { .. });
                    let stop_recording = matches!(&request, ControlRequest::StopSpeakerRecording);
                    let playback = matches!(&request, ControlRequest::StartSpeakerPlayback { .. });
                    let stop_playback = matches!(&request, ControlRequest::StopSpeakerPlayback);

                    let result = send_request(&mut writer, id, request);
                    if result.is_ok() {
                        if starting {
                            meter_active = true;
                        } else if stopping {
                            meter_active = false;
                        }
                        if recording {
                            speaker_recording = true;
                        }
                        if stop_recording {
                            speaker_recording = false;
                        }
                        if playback {
                            speaker_playback = true;
                        }
                        if stop_playback {
                            speaker_playback = false;
                        }
                    }
                    result
                }
            };

            if let Err(error) = result {
                let _ = updates.send(ClientEvent::OperationError(error.to_string()));
                break;
            }
            id = id.saturating_add(1);
        }

        if speaker_playback {
            let _ = send_request(&mut writer, id, ControlRequest::StopSpeakerPlayback);
            id = id.saturating_add(1);
        }
        if speaker_recording {
            let _ = send_request(&mut writer, id, ControlRequest::StopSpeakerRecording);
            id = id.saturating_add(1);
        }
        if meter_active {
            let _ = send_request(&mut writer, id, ControlRequest::StopMicrophoneMeter);
            id = id.saturating_add(1);
        }
        if subscribed {
            let _ = send_request(&mut writer, id, ControlRequest::Unsubscribe);
        }
    });

    tx
}

fn sound_card(class: &str) -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, 15);
    card.set_hexpand(true);
    card.set_halign(gtk4::Align::Fill);
    card.add_css_class("sound-card");
    if !class.is_empty() {
        card.add_css_class(class);
    }
    card
}

fn sound_label(text: &str, class: &str) -> Label {
    let widget = Label::new(Some(text));
    widget.set_xalign(0.0);
    widget.set_wrap(true);
    widget.add_css_class(class);
    widget
}

pub fn make_sound_page() -> (GtkBox, mpsc::Sender<SoundPageCommand>) {
    let page = GtkBox::new(Orientation::Vertical, 20);
    page.set_hexpand(true);
    page.set_halign(gtk4::Align::Fill);
    page.set_margin_top(15);
    page.set_margin_bottom(25);
    page.set_margin_start(10);
    page.set_margin_end(24);
    page.add_css_class("sound-page");

    // Page heading
    let header = GtkBox::new(Orientation::Horizontal, 12);
    header.set_hexpand(true);
    header.set_valign(gtk4::Align::Center);

    let heading_group = GtkBox::new(Orientation::Vertical, 4);
    heading_group.set_hexpand(true);
    heading_group.append(&sound_label("Sound", "sound-title"));
    heading_group.append(&sound_label(
        "Your audio environment, tuned to your space.",
        "sound-subtitle",
    ));

    header.append(&heading_group);
    page.append(&header);

    // Playback output
    let output_card = sound_card("sound-output-card");
    output_card.append(&sound_label("PLAYBACK", "sound-eyebrow"));

    let output_header = GtkBox::new(Orientation::Horizontal, 14);
    output_header.set_valign(gtk4::Align::Center);

    let output_icon = sound_label("♫", "sound-device-icon");
    output_icon.set_width_request(52);
    output_icon.set_xalign(0.5);

    let output_identity = GtkBox::new(Orientation::Vertical, 4);
    output_identity.set_hexpand(true);
    output_identity.append(&sound_label("Default output", "sound-card-title"));
    let output = sound_label("Waiting for your audio device…", "sound-device-detail");
    output_identity.append(&output);
    output_header.append(&output_icon);
    output_header.append(&output_identity);
    output_card.append(&output_header);

    let volume_heading = GtkBox::new(Orientation::Horizontal, 8);
    volume_heading.set_valign(gtk4::Align::Center);
    volume_heading.append(&sound_label("System output volume", "sound-card-title"));

    let volume_value = sound_label("100%", "sound-value");
    volume_heading.append(&volume_value);
    output_card.append(&volume_heading);

    let volume = Scale::with_range(Orientation::Horizontal, 0.0, 100.0, 1.0);
    volume.set_hexpand(true);
    volume.set_draw_value(false);
    volume.set_value(100.0);
    volume.set_tooltip_text(Some("Adjust system playback volume"));
    output_card.append(&volume);

    output_card.append(&sound_label(
        "Control the overall playback level for applications and system sounds.",
        "sound-card-description",
    ));
    page.append(&output_card);

    // Speaker test: record from an input and play through a selected output.
    let speaker_card = sound_card("sound-speaker-test-card");
    speaker_card.append(&sound_label("SPEAKER TEST", "sound-eyebrow"));
    let speaker_header = GtkBox::new(Orientation::Horizontal, 14);
    speaker_header.set_valign(gtk4::Align::Center);
    let speaker_icon = sound_label("🔊", "sound-device-icon");
    speaker_icon.set_width_request(52);
    speaker_icon.set_xalign(0.5);
    let speaker_identity = GtkBox::new(Orientation::Vertical, 4);
    speaker_identity.set_hexpand(true);
    speaker_identity.append(&sound_label("Test speakers", "sound-card-title"));
    speaker_identity.append(&sound_label(
        "Record a short sample, then play it through any connected speaker.",
        "sound-card-description",
    ));
    speaker_header.append(&speaker_icon);
    speaker_header.append(&speaker_identity);
    speaker_card.append(&speaker_header);

    speaker_card.append(&sound_label("RECORD FROM", "sound-eyebrow"));
    let speaker_source = ComboBoxText::new();
    speaker_source.set_hexpand(true);
    speaker_source.set_tooltip_text(Some(
        "Choose the microphone or input used for the test recording",
    ));
    speaker_card.append(&speaker_source);

    speaker_card.append(&sound_label("SELECTED MICROPHONE GAIN", "sound-eyebrow"));
    let input_gain_value = sound_label("—", "sound-value");
    speaker_card.append(&input_gain_value);
    let input_gain = Scale::with_range(Orientation::Horizontal, 0.0, 150.0, 1.0);
    input_gain.set_hexpand(true);
    input_gain.set_draw_value(false);
    input_gain.set_sensitive(false);
    speaker_card.append(&input_gain);

    let recording_actions = GtkBox::new(Orientation::Horizontal, 8);
    let record_button = Button::with_label("Record");
    record_button.add_css_class("sound-action");
    record_button.add_css_class("sound-primary-action");
    record_button.set_sensitive(false);
    let stop_record_button = Button::with_label("Stop recording");
    stop_record_button.add_css_class("sound-action");
    stop_record_button.add_css_class("sound-secondary-action");
    stop_record_button.set_sensitive(false);
    recording_actions.append(&record_button);
    recording_actions.append(&stop_record_button);
    speaker_card.append(&recording_actions);

    let recording_indicator = ProgressBar::new();
    recording_indicator.set_show_text(false);
    recording_indicator.set_fraction(0.0);
    recording_indicator.set_size_request(-1, 8);
    recording_indicator.add_css_class("sound-recording-indicator");
    speaker_card.append(&recording_indicator);

    speaker_card.append(&sound_label("PLAY THROUGH", "sound-eyebrow"));
    let speaker_output_grid = Grid::new();
    speaker_output_grid.set_column_spacing(8);
    speaker_output_grid.set_row_spacing(8);
    speaker_output_grid.set_column_homogeneous(true);
    speaker_output_grid.set_hexpand(true);
    speaker_card.append(&speaker_output_grid);

    speaker_card.append(&sound_label("SELECTED SPEAKER VOLUME", "sound-eyebrow"));
    let output_device_value = sound_label("—", "sound-value");
    speaker_card.append(&output_device_value);
    let output_device_volume = Scale::with_range(Orientation::Horizontal, 0.0, 150.0, 1.0);
    output_device_volume.set_hexpand(true);
    output_device_volume.set_draw_value(false);
    output_device_volume.set_sensitive(false);
    speaker_card.append(&output_device_volume);

    let playback_actions = GtkBox::new(Orientation::Horizontal, 10);
    let play_button = Button::with_label("Play recording");
    play_button.add_css_class("sound-action");
    play_button.add_css_class("sound-primary-action");
    play_button.set_sensitive(false);
    let stop_play_button = Button::with_label("Stop playback");
    stop_play_button.add_css_class("sound-action");
    stop_play_button.add_css_class("sound-secondary-action");
    stop_play_button.set_sensitive(false);
    playback_actions.append(&play_button);
    playback_actions.append(&stop_play_button);
    speaker_card.append(&playback_actions);

    let channel_heading = sound_label("TEST SPEAKER", "sound-eyebrow");
    speaker_card.append(&channel_heading);

    let channel_actions = GtkBox::new(Orientation::Horizontal, 8);
    let left_channel_button = ToggleButton::with_label("◀ Left");
    let both_channel_button = ToggleButton::with_label("Both");
    let right_channel_button = ToggleButton::with_label("Right ▶");

    both_channel_button.set_group(Some(&left_channel_button));
    right_channel_button.set_group(Some(&left_channel_button));

    for button in [
        &left_channel_button,
        &both_channel_button,
        &right_channel_button,
    ] {
        button.set_hexpand(true);
        button.add_css_class("sound-action");
        button.add_css_class("sound-secondary-action");
        channel_actions.append(button);
    }

    both_channel_button.set_active(true);
    both_channel_button.remove_css_class("sound-secondary-action");
    both_channel_button.add_css_class("sound-primary-action");
    speaker_card.append(&channel_actions);

    let speaker_test_status = sound_label(
        "Choose your devices to begin a speaker test.",
        "sound-meter-caption",
    );
    speaker_card.append(&speaker_test_status);
    page.append(&speaker_card);

    // Microphone input and live level meter
    let input_card = sound_card("");
    input_card.append(&sound_label("RECORDING", "sound-eyebrow"));

    let input_header = GtkBox::new(Orientation::Horizontal, 14);
    input_header.set_valign(gtk4::Align::Center);

    let input_icon = sound_label("🎙", "sound-device-icon");
    input_icon.set_width_request(52);
    input_icon.set_xalign(0.5);

    let input_identity = GtkBox::new(Orientation::Vertical, 4);
    input_identity.set_hexpand(true);
    input_identity.append(&sound_label("Microphone input", "sound-card-title"));
    input_identity.append(&sound_label(
        "Monitor your voice input in real time.",
        "sound-card-description",
    ));
    input_header.append(&input_icon);
    input_header.append(&input_identity);
    input_card.append(&input_header);

    input_card.append(&sound_label("Available input devices", "sound-eyebrow"));
    let inputs = sound_label("Waiting for microphone devices…", "sound-device-list");
    input_card.append(&inputs);

    let meter_heading = GtkBox::new(Orientation::Horizontal, 8);
    meter_heading.append(&sound_label("LIVE INPUT LEVEL", "sound-eyebrow"));

    let meter_value = sound_label("—", "sound-value");
    meter_heading.append(&meter_value);
    input_card.append(&meter_heading);

    let meter = ProgressBar::new();
    meter.set_show_text(false);
    meter.set_fraction(0.0);
    meter.set_size_request(-1, 18);
    meter.add_css_class("sound-meter");
    input_card.append(&meter);

    let meter_status = sound_label(
        "Monitoring is off. Start the meter when you're ready.",
        "sound-meter-caption",
    );
    input_card.append(&meter_status);

    let meter_actions = GtkBox::new(Orientation::Horizontal, 10);
    let start_button = Button::with_label("Start monitoring");
    start_button.add_css_class("sound-action");
    start_button.add_css_class("sound-primary-action");
    start_button.set_sensitive(false);

    let stop_button = Button::with_label("Stop");
    stop_button.add_css_class("sound-action");
    stop_button.add_css_class("sound-secondary-action");
    stop_button.set_sensitive(false);

    meter_actions.append(&start_button);
    meter_actions.append(&stop_button);
    input_card.append(&meter_actions);

    input_card.append(&sound_label(
        "Private by design: the meter calculates signal level only. It does not save or transmit microphone audio.",
        "sound-privacy",
    ));
    page.append(&input_card);

    // Service connection and controls
    let (updates_tx, updates_rx) = mpsc::channel::<ClientEvent>();
    let commands = start_client(updates_tx);
    let selected_channel = Rc::new(Cell::new(SpeakerTestChannel::Both));
    let selected_output = Rc::new(RefCell::new(None::<String>));
    let playback_active = Rc::new(Cell::new(false));
    let recording_active = Rc::new(Cell::new(false));

    for (button, channel) in [
        (left_channel_button.clone(), SpeakerTestChannel::Left),
        (both_channel_button.clone(), SpeakerTestChannel::Both),
        (right_channel_button.clone(), SpeakerTestChannel::Right),
    ] {
        let channel_state = selected_channel.clone();
        let output_state = selected_output.clone();
        let active_state = playback_active.clone();
        let route_commands = commands.clone();
        let route_status = speaker_test_status.clone();

        let left_style = left_channel_button.clone();
        let both_style = both_channel_button.clone();
        let right_style = right_channel_button.clone();

        button.connect_toggled(move |selected| {
            if !selected.is_active() {
                return;
            }

            channel_state.set(channel);

            for (item, is_selected) in [
                (&left_style, channel == SpeakerTestChannel::Left),
                (&both_style, channel == SpeakerTestChannel::Both),
                (&right_style, channel == SpeakerTestChannel::Right),
            ] {
                item.remove_css_class("sound-primary-action");
                item.remove_css_class("sound-secondary-action");
                item.add_css_class(if is_selected {
                    "sound-primary-action"
                } else {
                    "sound-secondary-action"
                });
            }

            if active_state.get() {
                if let Some(sink_name) = output_state.borrow().clone() {
                    if route_commands
                        .send(SoundPageCommand::Request(
                            ControlRequest::SetSpeakerPlaybackRoute { sink_name, channel },
                        ))
                        .is_ok()
                    {
                        route_status.set_text(match channel {
                            SpeakerTestChannel::Left => "Testing left speaker…",
                            SpeakerTestChannel::Both => "Testing both speakers…",
                            SpeakerTestChannel::Right => "Testing right speaker…",
                        });
                    }
                }
            }
        });
    }

    let record_commands = commands.clone();
    let record_source = speaker_source.clone();
    let record_status = speaker_test_status.clone();
    let record_stop = stop_record_button.clone();
    let record_start = record_button.clone();
    let record_active = recording_active.clone();
    record_button.connect_clicked(move |_| {
        let Some(source_name) = record_source.active_id() else {
            record_status.set_text("Select an input device before recording.");
            return;
        };
        if record_commands
            .send(SoundPageCommand::Request(
                ControlRequest::StartSpeakerRecording {
                    source_name: source_name.to_string(),
                },
            ))
            .is_ok()
        {
            record_status.set_text("Recording test sample…");
            record_active.set(true);
            record_start.set_sensitive(false);
            record_stop.set_sensitive(true);
            record_start.remove_css_class("sound-primary-action");
            record_start.add_css_class("sound-secondary-action");
            record_stop.remove_css_class("sound-secondary-action");
            record_stop.add_css_class("sound-primary-action");
        }
    });

    let stop_record_commands = commands.clone();
    let stop_record_status = speaker_test_status.clone();
    let stop_record_start = record_button.clone();
    let stop_record_self = stop_record_button.clone();
    let stop_record_play = play_button.clone();
    let stop_record_active = recording_active.clone();
    stop_record_button.connect_clicked(move |_| {
        let _ = stop_record_commands.send(SoundPageCommand::Request(
            ControlRequest::StopSpeakerRecording,
        ));
        stop_record_status.set_text("Recording stopped. You can now play the sample.");
        stop_record_active.set(false);
        stop_record_start.set_sensitive(true);
        stop_record_self.set_sensitive(false);
        stop_record_play.set_sensitive(true);
        stop_record_start.remove_css_class("sound-secondary-action");
        stop_record_start.add_css_class("sound-primary-action");
        stop_record_self.remove_css_class("sound-primary-action");
        stop_record_self.add_css_class("sound-secondary-action");
    });

    let play_commands = commands.clone();
    let play_sink = selected_output.clone();
    let play_channel = selected_channel.clone();
    let play_status = speaker_test_status.clone();
    let play_stop = stop_play_button.clone();
    let play_self = play_button.clone();
    let play_active = playback_active.clone();
    play_button.connect_clicked(move |_| {
        let Some(sink_name) = play_sink.borrow().clone() else {
            play_status.set_text("Select a speaker before playback.");
            return;
        };
        if play_commands
            .send(SoundPageCommand::Request(
                ControlRequest::StartSpeakerPlayback {
                    sink_name,
                    channel: play_channel.get(),
                },
            ))
            .is_ok()
        {
            play_status.set_text("Playing test recording…");
            play_active.set(true);
            play_self.set_sensitive(false);
            play_stop.set_sensitive(true);
            play_self.remove_css_class("sound-primary-action");
            play_self.add_css_class("sound-secondary-action");
            play_stop.remove_css_class("sound-secondary-action");
            play_stop.add_css_class("sound-primary-action");
        }
    });

    let stop_play_commands = commands.clone();
    let stop_play_status = speaker_test_status.clone();
    let stop_play_start = play_button.clone();
    let stop_play_self = stop_play_button.clone();
    let stop_play_active = playback_active.clone();
    stop_play_button.connect_clicked(move |_| {
        let _ = stop_play_commands.send(SoundPageCommand::Request(
            ControlRequest::StopSpeakerPlayback,
        ));
        stop_play_status.set_text("Speaker playback stopped.");
        stop_play_active.set(false);
        stop_play_start.set_sensitive(true);
        stop_play_self.set_sensitive(false);
        stop_play_start.remove_css_class("sound-secondary-action");
        stop_play_start.add_css_class("sound-primary-action");
        stop_play_self.remove_css_class("sound-primary-action");
        stop_play_self.add_css_class("sound-secondary-action");
    });

    let applying = Rc::new(Cell::new(false));
    let output_levels = Rc::new(RefCell::new(Vec::<(String, u32)>::new()));
    let input_levels = Rc::new(RefCell::new(Vec::<(String, u32)>::new()));

    let output_gain_commands = commands.clone();
    let output_gain_selector = selected_output.clone();
    let output_gain_guard = applying.clone();
    let output_gain_display = output_device_value.clone();
    output_device_volume.connect_value_changed(move |scale| {
        let percent = scale.value().round().clamp(0.0, 150.0) as u32;
        output_gain_display.set_text(&format!("{percent}%"));
        if output_gain_guard.get() {
            return;
        }
        if let Some(sink_name) = output_gain_selector.borrow().clone() {
            let _ = output_gain_commands.send(SoundPageCommand::Request(
                ControlRequest::SetSinkVolumePercent { sink_name, percent },
            ));
        }
    });

    let input_gain_commands = commands.clone();
    let input_gain_selector = speaker_source.clone();
    let input_gain_guard = applying.clone();
    let input_gain_display = input_gain_value.clone();
    input_gain.connect_value_changed(move |scale| {
        let percent = scale.value().round().clamp(0.0, 150.0) as u32;
        input_gain_display.set_text(&format!("{percent}%"));
        if input_gain_guard.get() {
            return;
        }
        if let Some(source_name) = input_gain_selector.active_id() {
            let _ = input_gain_commands.send(SoundPageCommand::Request(
                ControlRequest::SetSourceVolumePercent {
                    source_name: source_name.to_string(),
                    percent,
                },
            ));
        }
    });

    let input_select_guard = applying.clone();
    let input_select_levels = input_levels.clone();
    let input_select_scale = input_gain.clone();
    let input_select_value = input_gain_value.clone();
    speaker_source.connect_changed(move |combo| {
        if let Some(name) = combo.active_id() {
            if let Some((_, percent)) = input_select_levels
                .borrow()
                .iter()
                .find(|(id, _)| id == name.as_str())
            {
                input_select_guard.set(true);
                input_select_scale.set_value(*percent as f64);
                input_select_value.set_text(&format!("{percent}%"));
                input_select_guard.set(false);
            }
        }
    });

    let volume_commands = commands.clone();
    let volume_guard = applying.clone();
    let volume_display = volume_value.clone();

    volume.connect_value_changed(move |scale| {
        let percent = scale.value().round().clamp(0.0, 100.0) as u32;
        volume_display.set_text(&format!("{percent}%"));

        if !volume_guard.get() {
            let _ = volume_commands.send(SoundPageCommand::Request(
                ControlRequest::SetMasterVolumePercent { percent },
            ));
        }
    });

    let start_commands = commands.clone();
    let start_status = meter_status.clone();
    let start_meter = meter.clone();
    let start_stop = stop_button.clone();
    let start_self = start_button.clone();

    start_button.connect_clicked(move |_| {
        if start_commands
            .send(SoundPageCommand::Request(
                ControlRequest::StartMicrophoneMeter { source_name: None },
            ))
            .is_ok()
        {
            start_status.set_text("Connecting to the default microphone…");
            start_meter.set_fraction(0.0);
            start_self.set_sensitive(false);
            start_stop.set_sensitive(true);
        }
    });

    let stop_commands = commands.clone();
    let stop_status = meter_status.clone();
    let stop_meter = meter.clone();
    let stop_start = start_button.clone();
    let stop_self = stop_button.clone();

    stop_button.connect_clicked(move |_| {
        let _ = stop_commands.send(SoundPageCommand::Request(
            ControlRequest::StopMicrophoneMeter,
        ));
        stop_status.set_text("Stopping microphone monitor…");
        stop_meter.set_fraction(0.0);
        stop_start.set_sensitive(true);
        stop_self.set_sensitive(false);
    });

    let volume_widget = volume.clone();
    let output_grid_widget = speaker_output_grid.clone();
    let selected_output_state = selected_output.clone();
    let route_commands = commands.clone();
    let route_status = speaker_test_status.clone();
    let route_active = playback_active.clone();
    let route_channel = selected_channel.clone();
    let input_selector = speaker_source.clone();
    let output_scale = output_device_volume.clone();
    let input_scale = input_gain.clone();
    let output_value = output_device_value.clone();
    let input_value = input_gain_value.clone();
    let output_level_cache = output_levels.clone();
    let input_level_cache = input_levels.clone();
    let output_device_scale = output_device_volume.clone();
    let input_device_scale = input_gain.clone();
    let output_label = output.clone();
    let inputs_label = inputs.clone();
    let meter_widget = meter.clone();
    let meter_readout = meter_value.clone();
    let meter_message = meter_status.clone();
    let start_control = start_button.clone();
    let stop_control = stop_button.clone();
    let record_control = record_button.clone();
    let stop_record_control = stop_record_button.clone();
    let recording_state = recording_active.clone();
    let recording_indicator_widget = recording_indicator.clone();
    let speaker_source_control = speaker_source.clone();

    gtk4::glib::timeout_add_local(Duration::from_millis(40), move || {
        if recording_state.get() {
            recording_indicator_widget.pulse();
        } else {
            recording_indicator_widget.set_fraction(0.0);
        }

        while let Ok(event) = updates_rx.try_recv() {
            match event {
                ClientEvent::Connected => {
                    start_control.set_sensitive(true);
                }
                ClientEvent::Disconnected => {
                    meter_message.set_text("The audio service connection was lost.");
                    start_control.set_sensitive(false);
                    stop_control.set_sensitive(false);
                    meter_widget.set_fraction(0.0);
                    meter_readout.set_text("—");
                    recording_state.set(false);
                    record_control.set_sensitive(false);
                    stop_record_control.set_sensitive(false);
                    record_control.remove_css_class("sound-secondary-action");
                    record_control.add_css_class("sound-primary-action");
                    stop_record_control.remove_css_class("sound-primary-action");
                    stop_record_control.add_css_class("sound-secondary-action");
                }
                ClientEvent::Snapshot(snapshot) => {
                    applying.set(true);
                    volume_widget.set_value(snapshot.master_percent as f64);
                    volume_value.set_text(&format!("{}%", snapshot.master_percent));
                    applying.set(false);

                    if let Some(device) = snapshot.output.as_ref() {
                        output_label.set_text(&format!(
                            "{} · {}% · {}",
                            device.description,
                            device.volume_percent,
                            if device.muted { "Muted" } else { "Ready" }
                        ));
                    } else {
                        output_label.set_text("No default playback device detected");
                    }

                    let selected_output_name = selected_output_state.borrow().clone();
                    let selected_input = input_selector.active_id().map(|id| id.to_string());

                    let default_output =
                        snapshot.output.as_ref().map(|device| device.name.as_str());
                    let output_choice = selected_output_name
                        .as_deref()
                        .filter(|id| snapshot.outputs.iter().any(|device| device.name == *id))
                        .or(default_output)
                        .filter(|id| snapshot.outputs.iter().any(|device| device.name == *id))
                        .or_else(|| snapshot.outputs.first().map(|device| device.name.as_str()))
                        .map(str::to_owned);

                    *output_level_cache.borrow_mut() = snapshot
                        .outputs
                        .iter()
                        .map(|device| (device.name.clone(), device.volume_percent))
                        .collect();

                    while let Some(child) = output_grid_widget.first_child() {
                        output_grid_widget.remove(&child);
                    }

                    let mut first_tile: Option<ToggleButton> = None;
                    for (index, device) in snapshot.outputs.iter().enumerate() {
                        let tile = ToggleButton::with_label(&format!("🔊  {}", device.description));
                        tile.set_hexpand(true);
                        tile.set_tooltip_text(Some(&format!(
                            "{} · {}% volume",
                            device.name, device.volume_percent
                        )));
                        tile.add_css_class("sound-output-tile");

                        if let Some(first) = first_tile.as_ref() {
                            tile.set_group(Some(first));
                        } else {
                            first_tile = Some(tile.clone());
                        }

                        let tile_name = device.name.clone();
                        let tile_selected = selected_output_state.clone();
                        let tile_commands = route_commands.clone();
                        let tile_status = route_status.clone();
                        let tile_active = route_active.clone();
                        let tile_channel = route_channel.clone();
                        tile.connect_toggled(move |button| {
                            if !button.is_active() {
                                return;
                            }
                            *tile_selected.borrow_mut() = Some(tile_name.clone());
                            if tile_active.get() {
                                let _ = tile_commands.send(SoundPageCommand::Request(
                                    ControlRequest::SetSpeakerPlaybackRoute {
                                        sink_name: tile_name.clone(),
                                        channel: tile_channel.get(),
                                    },
                                ));
                                tile_status.set_text("Switching playback to the selected speaker…");
                            }
                        });

                        output_grid_widget.attach(
                            &tile,
                            (index % 3) as i32,
                            (index / 3) as i32,
                            1,
                            1,
                        );

                        if Some(device.name.as_str()) == output_choice.as_deref() {
                            tile.set_active(true);
                        }
                    }

                    *selected_output_state.borrow_mut() = output_choice.clone();
                    output_scale.set_sensitive(output_choice.is_some());
                    if let Some(device) = snapshot
                        .outputs
                        .iter()
                        .find(|device| Some(device.name.as_str()) == output_choice.as_deref())
                    {
                        output_device_scale.set_value(device.volume_percent as f64);
                        output_value.set_text(&format!("{}%", device.volume_percent));
                    } else {
                        output_value.set_text("—");
                    }

                    let selected_input = selected_input;
                    input_selector.remove_all();
                    let input_items = snapshot
                        .inputs
                        .iter()
                        .map(|device| {
                            input_selector.append(Some(&device.name), &device.description);
                            (device.name.clone(), device.volume_percent)
                        })
                        .collect::<Vec<_>>();
                    *input_level_cache.borrow_mut() = input_items;

                    let input_choice = selected_input
                        .as_deref()
                        .filter(|id| snapshot.inputs.iter().any(|device| device.name == *id))
                        .or_else(|| snapshot.inputs.first().map(|device| device.name.as_str()));

                    if let Some(id) = input_choice {
                        input_selector.set_active_id(Some(id));
                    }
                    record_control.set_sensitive(input_choice.is_some() && !recording_state.get());
                    input_scale.set_sensitive(!snapshot.inputs.is_empty());
                    if let Some(device) = snapshot
                        .inputs
                        .iter()
                        .find(|device| Some(device.name.as_str()) == input_choice)
                    {
                        input_device_scale.set_value(device.volume_percent as f64);
                        input_value.set_text(&format!("{}%", device.volume_percent));
                    } else {
                        input_value.set_text("—");
                    }

                    let names = snapshot
                        .inputs
                        .iter()
                        .map(|device| {
                            format!(
                                "{}  ·  {}%{}",
                                device.description,
                                device.volume_percent,
                                if device.muted { "  ·  Muted" } else { "" }
                            )
                        })
                        .collect::<Vec<_>>();

                    inputs_label.set_text(&if names.is_empty() {
                        "No microphone or input devices detected.".to_owned()
                    } else {
                        names.join("\n")
                    });
                }
                ClientEvent::MicrophoneLevel(peak) => {
                    meter_widget.set_fraction(peak as f64 / 1000.0);
                    meter_readout.set_text(&format!("{}%", peak / 10));

                    if peak >= 980 {
                        meter_message
                            .set_text("Clipping detected. Consider reducing microphone gain.");
                    } else {
                        meter_message.set_text("Microphone monitor is active.");
                    }
                }
                ClientEvent::OperationError(error) => {
                    meter_message.set_text(&format!("Audio operation failed: {error}"));
                    speaker_test_status.set_text(&format!("Speaker test failed: {error}"));
                    if recording_state.replace(false) {
                        stop_record_control.set_sensitive(false);
                        record_control.set_sensitive(speaker_source_control.active_id().is_some());
                        record_control.remove_css_class("sound-secondary-action");
                        record_control.add_css_class("sound-primary-action");
                        stop_record_control.remove_css_class("sound-primary-action");
                        stop_record_control.add_css_class("sound-secondary-action");
                    }
                    start_control.set_sensitive(true);
                    stop_control.set_sensitive(false);
                    meter_widget.set_fraction(0.0);
                    meter_readout.set_text("—");
                }
                ClientEvent::MeterStopped => {
                    meter_message.set_text("Microphone monitoring stopped.");
                    meter_widget.set_fraction(0.0);
                    meter_readout.set_text("—");
                    start_control.set_sensitive(true);
                    stop_control.set_sensitive(false);
                }
            }
        }

        gtk4::glib::ControlFlow::Continue
    });

    (page, commands)
}
