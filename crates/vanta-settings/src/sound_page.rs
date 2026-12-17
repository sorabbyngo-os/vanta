use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Label, Orientation, Scale};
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

fn socket_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("vanta-controls.sock"))
}
fn send_request(stream: &mut UnixStream, id: u64, request: ControlRequest) -> std::io::Result<()> {
    let value = serde_json::json!({"protocol_version": PROTOCOL_VERSION, "request_id": id, "client_id": "vanta-settings-gtk", "request": request});
    serde_json::to_writer(&mut *stream, &value)?;
    stream.write_all(b"\n")?;
    stream.flush()
}
fn read_snapshot(line: &str) -> Option<AudioSnapshot> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let s = if let Some(s) = v.get("StateChanged") {
        s.get("snapshot")?
    } else {
        v.get("Response")?
            .get("envelope")?
            .get("response")?
            .get("State")?
            .get("snapshot")?
    };
    serde_json::from_value(s.get("audio")?.clone()).ok()
}
fn start_client(updates: mpsc::Sender<AudioSnapshot>) -> mpsc::Sender<ControlRequest> {
    let (tx, rx) = mpsc::channel::<ControlRequest>();
    thread::spawn(move || {
        let Some(path) = socket_path() else { return };
        let Ok(mut writer) = UnixStream::connect(path) else {
            return;
        };
        let Ok(reader_stream) = writer.try_clone() else {
            return;
        };
        if send_request(&mut writer, 1, ControlRequest::Hello).is_err() {
            return;
        }
        let mut reader = BufReader::new(reader_stream);
        let mut line = String::new();
        if reader
            .read_line(&mut line)
            .ok()
            .filter(|n| *n > 0)
            .is_none()
        {
            return;
        }
        line.clear();
        if send_request(&mut writer, 2, ControlRequest::Subscribe { visible: true }).is_err() {
            return;
        }
        if reader
            .read_line(&mut line)
            .ok()
            .filter(|n| *n > 0)
            .is_none()
        {
            return;
        }
        if let Some(s) = read_snapshot(&line) {
            let _ = updates.send(s);
        }
        let read_stream = match reader.into_inner().try_clone() {
            Ok(s) => s,
            Err(_) => return,
        };
        thread::spawn(move || {
            let mut input = BufReader::new(read_stream);
            loop {
                let mut line = String::new();
                match input.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if let Some(s) = read_snapshot(&line) {
                            let _ = updates.send(s);
                        }
                    }
                }
            }
        });
        let mut id = 3u64;
        while let Ok(request) = rx.recv() {
            if send_request(&mut writer, id, request).is_err() {
                break;
            }
            id = id.saturating_add(1);
        }
    });
    tx
}
pub fn make_sound_page() -> GtkBox {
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
    let inputs = Label::new(Some("Inputs: waiting for audio service"));
    inputs.set_xalign(0.0);
    inputs.set_wrap(true);
    page.append(&inputs);
    let (updates_tx, updates_rx) = mpsc::channel::<AudioSnapshot>();
    let commands = start_client(updates_tx);
    let applying = Rc::new(Cell::new(false));
    let guard = applying.clone();
    volume.connect_value_changed(move |scale| {
        if !guard.get() {
            let percent = scale.value().round().clamp(0.0, 150.0) as u32;
            let _ = commands.send(ControlRequest::SetMasterVolumePercent { percent });
        }
    });
    let v = volume.clone();
    let st = status.clone();
    let out = output.clone();
    let ins = inputs.clone();
    gtk4::glib::timeout_add_local(Duration::from_millis(150), move || {
        while let Ok(s) = updates_rx.try_recv() {
            applying.set(true);
            v.set_value(s.master_percent as f64);
            applying.set(false);
            st.set_text("Connected to Vanta Controls");
            if let Some(d) = s.output {
                out.set_text(&format!(
                    "Output: {} · {}% · {}",
                    d.description,
                    d.volume_percent,
                    if d.muted { "muted" } else { "unmuted" }
                ));
            } else {
                out.set_text("Output: no default output device");
            }
            let names = s
                .inputs
                .iter()
                .map(|d| {
                    format!(
                        "{} ({}%{})",
                        d.description,
                        d.volume_percent,
                        if d.muted { ", muted" } else { "" }
                    )
                })
                .collect::<Vec<_>>();
            ins.set_text(&format!(
                "Inputs: {}",
                if names.is_empty() {
                    "no input devices".to_string()
                } else {
                    names.join(", ")
                }
            ));
        }
        gtk4::glib::ControlFlow::Continue
    });
    page
}
