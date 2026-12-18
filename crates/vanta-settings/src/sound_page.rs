use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, Label, Orientation, ProgressBar, Scale,
};
use std::{
    cell::Cell,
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
    protocol::{ControlRequest, PROTOCOL_VERSION},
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

fn send_request(
    stream: &mut UnixStream,
    id: u64,
    request: ControlRequest,
) -> std::io::Result<()> {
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
            let snapshot = serde_json::from_value(
                value.get("snapshot")?.get("audio")?.clone()
            ).ok()?;
            Some(ClientEvent::Snapshot(snapshot))
        }
        "microphone_level" => {
            let peak = value.get("peak_milli")?.as_u64()?;
            Some(ClientEvent::MicrophoneLevel(peak.min(1000) as u16))
        }
        "response" => {
            let response = value
                .get("envelope")?
                .get("response")?;

            match response.get("type")?.as_str()? {
                "state" => {
                    let snapshot = serde_json::from_value(
                        response.get("snapshot")?.get("audio")?.clone()
                    ).ok()?;
                    Some(ClientEvent::Snapshot(snapshot))
                }
                "error" => Some(ClientEvent::OperationError(
                    response.get("message")?.as_str()?.to_owned()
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
                if let Some(ClientEvent::OperationError(error)) =
                    parse_server_message(&line)
                {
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

        while let Ok(command) = rx.recv() {
            let result = match command {
                SoundPageCommand::SetVisible(true) => {
                    if subscribed {
                        continue;
                    }
                    let result = send_request(
                        &mut writer,
                        id,
                        ControlRequest::Subscribe { visible: true },
                    );
                    if result.is_ok() {
                        subscribed = true;
                    }
                    result
                }
                SoundPageCommand::SetVisible(false) => {
                    if meter_active {
                        let result = send_request(
                            &mut writer,
                            id,
                            ControlRequest::StopMicrophoneMeter,
                        );
                        if result.is_err() {
                            break;
                        }
                        id = id.saturating_add(1);
                        meter_active = false;
                        let _ = updates.send(ClientEvent::MeterStopped);
                    }

                    if subscribed {
                        let result = send_request(
                            &mut writer,
                            id,
                            ControlRequest::Unsubscribe,
                        );
                        if result.is_ok() {
                            subscribed = false;
                        }
                        result
                    } else {
                        continue;
                    }
                }
                SoundPageCommand::Request(request) => {
                    let starting = matches!(
                        &request,
                        ControlRequest::StartMicrophoneMeter { .. }
                    );
                    let stopping = matches!(
                        &request,
                        ControlRequest::StopMicrophoneMeter
                    );

                    let result = send_request(&mut writer, id, request);
                    if result.is_ok() {
                        if starting {
                            meter_active = true;
                        } else if stopping {
                            meter_active = false;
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

        if meter_active {
            let _ = send_request(
                &mut writer,
                id,
                ControlRequest::StopMicrophoneMeter,
            );
            id = id.saturating_add(1);
        }
        if subscribed {
            let _ = send_request(&mut writer, id, ControlRequest::Unsubscribe);
        }
    });

    tx
}

pub fn make_sound_page() -> (GtkBox, mpsc::Sender<SoundPageCommand>) {
    let page = GtkBox::new(Orientation::Vertical, 18);
    page.set_margin_top(24);
    page.set_margin_bottom(24);
    page.set_margin_start(24);
    page.set_margin_end(24);

    let heading = Label::new(Some("Sound"));
    heading.add_css_class("title-1");
    heading.set_xalign(0.0);
    page.append(&heading);

    let status = Label::new(Some("Connecting to Vanta Controls…"));
    status.set_xalign(0.0);
    page.append(&status);

    let title = Label::new(Some("Master output volume"));
    title.set_xalign(0.0);
    page.append(&title);

    let volume = Scale::with_range(Orientation::Horizontal, 0.0, 150.0, 1.0);
    volume.set_hexpand(true);
    volume.set_draw_value(true);
    page.append(&volume);

    let output = Label::new(Some("Output: waiting for audio service"));
    output.set_xalign(0.0);
    output.set_wrap(true);
    page.append(&output);

    let inputs_title = Label::new(Some("Input devices"));
    inputs_title.add_css_class("heading");
    inputs_title.set_xalign(0.0);
    page.append(&inputs_title);

    let inputs = Label::new(Some("Waiting for available microphones…"));
    inputs.set_xalign(0.0);
    inputs.set_wrap(true);
    page.append(&inputs);

    let meter_title = Label::new(Some("Microphone input level"));
    meter_title.add_css_class("heading");
    meter_title.set_xalign(0.0);
    page.append(&meter_title);

    let meter = ProgressBar::new();
    meter.set_show_text(true);
    meter.set_text(Some("Meter stopped"));
    meter.set_fraction(0.0);
    page.append(&meter);

    let meter_status = Label::new(Some(
        "Microphone capture is off. Start the meter when ready.",
    ));
    meter_status.set_xalign(0.0);
    meter_status.set_wrap(true);
    page.append(&meter_status);

    let start_button = Button::with_label("Start microphone meter");
    let stop_button = Button::with_label("Stop microphone meter");
    stop_button.set_sensitive(false);
    page.append(&start_button);
    page.append(&stop_button);

    let (updates_tx, updates_rx) = mpsc::channel::<ClientEvent>();
    let commands = start_client(updates_tx);
    let applying = Rc::new(Cell::new(false));

    let volume_commands = commands.clone();
    let guard = applying.clone();
    volume.connect_value_changed(move |scale| {
        if !guard.get() {
            let percent = scale.value().round().clamp(0.0, 150.0) as u32;
            let _ = volume_commands.send(SoundPageCommand::Request(
                ControlRequest::SetMasterVolumePercent { percent },
            ));
        }
    });

    let start_commands = commands.clone();
    let start_status = meter_status.clone();
    let start_meter = meter.clone();
    let start_stop_button = stop_button.clone();
    let start_button_state = start_button.clone();

    start_button.connect_clicked(move |_| {
        let result = start_commands.send(SoundPageCommand::Request(
            ControlRequest::StartMicrophoneMeter { source_name: None },
        ));

        if result.is_ok() {
            start_status.set_text("Starting microphone meter on the system default input…");
            start_meter.set_text(Some("Waiting for samples"));
            start_button_state.set_sensitive(false);
            start_stop_button.set_sensitive(true);
        }
    });

    let stop_commands = commands.clone();
    let stop_status = meter_status.clone();
    let stop_meter = meter.clone();
    let stop_start_button = start_button.clone();
    let stop_button_state = stop_button.clone();

    stop_button.connect_clicked(move |_| {
        let _ = stop_commands.send(SoundPageCommand::Request(
            ControlRequest::StopMicrophoneMeter,
        ));
        stop_status.set_text("Stopping microphone meter…");
        stop_meter.set_fraction(0.0);
        stop_meter.set_text(Some("Stopping"));
        stop_start_button.set_sensitive(true);
        stop_button_state.set_sensitive(false);
    });

    let v = volume.clone();
    let st = status.clone();
    let out = output.clone();
    let ins = inputs.clone();
    let level = meter.clone();
    let level_status = meter_status.clone();
    let start = start_button.clone();
    let stop = stop_button.clone();

    gtk4::glib::timeout_add_local(Duration::from_millis(40), move || {
        while let Ok(event) = updates_rx.try_recv() {
            match event {
                ClientEvent::Connected => {
                    st.set_text("Connected to Vanta Controls");
                    start.set_sensitive(true);
                }
                ClientEvent::Disconnected => {
                    st.set_text("Disconnected from Vanta Controls");
                    level_status.set_text("Microphone metering is unavailable.");
                    start.set_sensitive(false);
                    stop.set_sensitive(false);
                    level.set_fraction(0.0);
                    level.set_text(Some("Disconnected"));
                }
                ClientEvent::Snapshot(snapshot) => {
                    applying.set(true);
                    v.set_value(snapshot.master_percent as f64);
                    applying.set(false);

                    if let Some(device) = snapshot.output {
                        out.set_text(&format!(
                            "Output: {} · {}% · {}",
                            device.description,
                            device.volume_percent,
                            if device.muted { "muted" } else { "unmuted" }
                        ));
                    } else {
                        out.set_text("Output: no default output device");
                    }

                    let names = snapshot.inputs.iter().map(|device| {
                        format!(
                            "{} · {}%{}",
                            device.description,
                            device.volume_percent,
                            if device.muted { " · muted" } else { "" }
                        )
                    }).collect::<Vec<_>>();

                    ins.set_text(&if names.is_empty() {
                        "No microphone/input devices available".to_owned()
                    } else {
                        names.join("\n")
                    });
                }
                ClientEvent::MicrophoneLevel(peak) => {
                    let fraction = peak as f64 / 1000.0;
                    level.set_fraction(fraction);
                    level.set_text(Some(&format!("{}%", peak / 10)));

                    if peak >= 980 {
                        level_status.set_text("Input level is clipping. Reduce microphone gain.");
                    } else {
                        level_status.set_text(&format!(
                            "Microphone meter active · peak {}%",
                            peak / 10
                        ));
                    }
                }
                ClientEvent::OperationError(error) => {
                    level_status.set_text(&format!("Microphone meter error: {error}"));
                    start.set_sensitive(true);
                    stop.set_sensitive(false);
                    level.set_fraction(0.0);
                    level.set_text(Some("Meter unavailable"));
                }
                ClientEvent::MeterStopped => {
                    level_status.set_text("Microphone meter stopped.");
                    level.set_fraction(0.0);
                    level.set_text(Some("Meter stopped"));
                    start.set_sensitive(true);
                    stop.set_sensitive(false);
                }
            }
        }

        gtk4::glib::ControlFlow::Continue
    });

    (page, commands)
}
