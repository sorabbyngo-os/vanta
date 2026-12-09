use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::mpsc,
    thread::{self, JoinHandle},
    time::Duration,
};

use smithay_client_toolkit::reexports::calloop::channel;

use crate::render::quick_settings::{ControlAction, ControlState};
use vanta_controls::protocol::{
    ControlRequest, ControlRequestEnvelope, ControlResponse, ControlServerMessage, ControlSnapshot,
    MAX_FRAME_SIZE, PROTOCOL_VERSION,
};

const SOCKET_NAME: &str = "vanta-controls.sock";
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const RECONNECT_INTERVAL: Duration = Duration::from_secs(1);

pub enum ControlEvent {
    State(ControlState),
}

enum WorkerCommand {
    SetVisible(bool),
    RefreshConnectivity,
    Perform(ControlAction),
    Shutdown,
}

pub struct ControlWorker {
    sender: Option<mpsc::Sender<WorkerCommand>>,
    worker: Option<JoinHandle<()>>,
}

impl ControlWorker {
    pub fn new(event_sender: channel::Sender<ControlEvent>) -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel::<WorkerCommand>();

        let worker = thread::Builder::new()
            .name("vanta-shell-controls".into())
            .spawn(move || {
                let mut state = ControlState::default();
                let mut visible = false;
                let mut request_id = 1_u64;
                let client_id = format!("vanta-shell-{}", std::process::id());

                let mut reader: Option<UnixStream> = None;
                let mut writer: Option<UnixStream> = None;
                let mut input = Vec::with_capacity(4096);
                let mut reconnect_after = std::time::Instant::now();
                let mut pending_command = None;

                loop {
                    if reader.is_none()
                        && std::time::Instant::now() >= reconnect_after
                    {
                        match connect_service(&client_id, &mut request_id, visible) {
                            Ok((next_reader, next_writer, snapshot)) => {
                                state = state_from_snapshot(snapshot);

                                reader = Some(next_reader);
                                writer = Some(next_writer);
                                input.clear();

                                if event_sender
                                    .send(ControlEvent::State(state.clone()))
                                    .is_err()
                                {
                                    break;
                                }

                                eprintln!("vanta-shell: connected to controls service");
                            }
                            Err(error) => {
                                eprintln!(
                                    "vanta-shell: controls service unavailable: {error}"
                                );
                                reconnect_after =
                                    std::time::Instant::now() + RECONNECT_INTERVAL;
                            }
                        }
                    }

                    let message = if let Some(command) = pending_command.take() {
                        Ok(command)
                    } else {
                        receiver.recv_timeout(POLL_INTERVAL)
                    };

                    match message {
                        Ok(WorkerCommand::Shutdown) => break,

                        Ok(WorkerCommand::SetVisible(next_visible)) => {
                            visible = next_visible;

                            if let Some(stream) = writer.as_mut() {
                                if let Err(error) = send_request(
                                    stream,
                                    &client_id,
                                    &mut request_id,
                                    ControlRequest::Subscribe {
                                        visible: next_visible,
                                    },
                                ) {
                                    eprintln!(
                                        "vanta-shell: controls visibility update failed: {error}"
                                    );
                                    reader = None;
                                    writer = None;
                                    input.clear();
                                    reconnect_after =
                                        std::time::Instant::now() + RECONNECT_INTERVAL;
                                }
                            }
                        }

                        Ok(WorkerCommand::RefreshConnectivity) => {
                            send_worker_request(
                                writer.as_mut(),
                                &client_id,
                                &mut request_id,
                                ControlRequest::RefreshConnectivity,
                                &mut reader,
                                &mut input,
                                &mut reconnect_after,
                            );
                        }

                        Ok(WorkerCommand::Perform(
                            action @ (
                                ControlAction::SetVolumePercent(_)
                                | ControlAction::SetSystemVolumePercent(_)
                            ),
                        )) => {
                            let mut percent = match action {
                                ControlAction::SetVolumePercent(value)
                                | ControlAction::SetSystemVolumePercent(value) => value,
                                _ => unreachable!(),
                            };

                            // Coalesce consecutive master-volume updates.
                            while let Ok(command) = receiver.try_recv() {
                                match command {
                                    WorkerCommand::Perform(
                                        ControlAction::SetVolumePercent(next)
                                        | ControlAction::SetSystemVolumePercent(next),
                                    ) => percent = next,
                                    other => {
                                        pending_command = Some(other);
                                        break;
                                    }
                                }
                            }

                            send_worker_request(
                                writer.as_mut(),
                                &client_id,
                                &mut request_id,
                                ControlRequest::SetMasterVolumePercent {
                                    percent: percent.min(100),
                                },
                                &mut reader,
                                &mut input,
                                &mut reconnect_after,
                            );
                        }

                        Ok(WorkerCommand::Perform(action)) => {
                            let request = match action {
                                ControlAction::ToggleWifi => {
                                    Some(ControlRequest::SetWifiEnabled {
                                        enabled: !state.wifi_enabled,
                                    })
                                }
                                ControlAction::ToggleBluetooth => {
                                    Some(ControlRequest::SetBluetoothEnabled {
                                        enabled: !state.bluetooth_powered,
                                    })
                                }
                                ControlAction::ToggleMute => {
                                    Some(ControlRequest::SetOutputMuted {
                                        muted: !state.output_muted,
                                    })
                                }
                                ControlAction::SetOutputVolumePercent(percent) => {
                                    Some(ControlRequest::SetOutputVolumePercent {
                                        percent: percent.min(150),
                                    })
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
                                send_worker_request(
                                    writer.as_mut(),
                                    &client_id,
                                    &mut request_id,
                                    request,
                                    &mut reader,
                                    &mut input,
                                    &mut reconnect_after,
                                );
                            }
                        }

                        Err(mpsc::RecvTimeoutError::Timeout) => {}

                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }

                    if let Some(stream) = reader.as_mut() {
                        match read_messages(stream, &mut input) {
                            Ok(messages) => {
                                for message in messages {
                                    match message {
                                        ControlServerMessage::StateChanged { snapshot } => {
                                            state = state_from_snapshot(snapshot);

                                            if event_sender
                                                .send(ControlEvent::State(state.clone()))
                                                .is_err()
                                            {
                                                return;
                                            }
                                        }
                                        ControlServerMessage::Response { envelope } => {
                                            match envelope.response {
                                                ControlResponse::State { snapshot } => {
                                                    state = state_from_snapshot(snapshot);

                                                    if event_sender
                                                        .send(ControlEvent::State(state.clone()))
                                                        .is_err()
                                                    {
                                                        return;
                                                    }
                                                }
                                                ControlResponse::Error {
                                                    code,
                                                    message,
                                                } => {
                                                    eprintln!(
                                                        "vanta-shell: controls request failed ({code:?}): {message}"
                                                    );
                                                }
                                                ControlResponse::HelloAccepted
                                                | ControlResponse::CommandAccepted => {}
                                            }
                                        }
                                    }
                                }
                            }
                            Err(error) => {
                                eprintln!(
                                    "vanta-shell: controls connection lost: {error}"
                                );
                                reader = None;
                                writer = None;
                                input.clear();
                                reconnect_after =
                                    std::time::Instant::now() + RECONNECT_INTERVAL;
                            }
                        }
                    }
                }
            })?;

        Ok(Self {
            sender: Some(sender),
            worker: Some(worker),
        })
    }

    fn send(&self, command: WorkerCommand) -> Result<(), String> {
        self.sender
            .as_ref()
            .ok_or_else(|| "Controls worker is unavailable".to_owned())?
            .send(command)
            .map_err(|_| "Controls worker has stopped".to_owned())
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        self.send(WorkerCommand::SetVisible(visible))
    }

    pub fn refresh_connectivity(&self) -> Result<(), String> {
        self.send(WorkerCommand::RefreshConnectivity)
    }

    pub fn perform(&self, action: ControlAction) -> Result<(), String> {
        self.send(WorkerCommand::Perform(action))
    }
}

fn socket_path() -> io::Result<PathBuf> {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "XDG_RUNTIME_DIR is not set"))?;

    Ok(PathBuf::from(runtime_dir).join(SOCKET_NAME))
}

fn next_request_id(request_id: &mut u64) -> u64 {
    let current = *request_id;
    *request_id = request_id.wrapping_add(1).max(1);
    current
}

fn write_request(
    stream: &mut UnixStream,
    client_id: &str,
    request_id: u64,
    request: ControlRequest,
) -> io::Result<()> {
    let envelope = ControlRequestEnvelope {
        protocol_version: PROTOCOL_VERSION,
        request_id,
        client_id: client_id.to_owned(),
        request,
    };

    serde_json::to_writer(&mut *stream, &envelope).map_err(io::Error::other)?;
    stream.write_all(b"\n")?;
    stream.flush()
}

fn read_handshake_response(stream: &mut UnixStream) -> io::Result<ControlServerMessage> {
    let mut frame = Vec::with_capacity(1024);
    let mut byte = [0_u8; 1];

    loop {
        match stream.read(&mut byte) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "controls service closed during handshake",
                ));
            }
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) => {
                frame.push(byte[0]);

                if frame.len() > MAX_FRAME_SIZE {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "oversized controls response",
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }

    serde_json::from_slice(&frame).map_err(io::Error::other)
}

fn send_handshake_request(
    stream: &mut UnixStream,
    client_id: &str,
    request_id: &mut u64,
    request: ControlRequest,
) -> io::Result<ControlResponse> {
    let id = next_request_id(request_id);
    write_request(stream, client_id, id, request)?;

    let message = read_handshake_response(stream)?;

    match message {
        ControlServerMessage::Response { envelope }
            if envelope.request_id == id && envelope.protocol_version == PROTOCOL_VERSION =>
        {
            Ok(envelope.response)
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected controls handshake response",
        )),
    }
}

fn connect_service(
    client_id: &str,
    request_id: &mut u64,
    visible: bool,
) -> io::Result<(UnixStream, UnixStream, ControlSnapshot)> {
    let path = socket_path()?;
    let mut stream = UnixStream::connect(path)?;

    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;

    match send_handshake_request(&mut stream, client_id, request_id, ControlRequest::Hello)? {
        ControlResponse::HelloAccepted => {}
        other => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("controls service rejected handshake: {other:?}"),
            ));
        }
    }

    let snapshot = match send_handshake_request(
        &mut stream,
        client_id,
        request_id,
        ControlRequest::Subscribe { visible },
    )? {
        ControlResponse::State { snapshot } => snapshot,
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("expected initial controls state, received: {other:?}"),
            ));
        }
    };

    stream.set_read_timeout(Some(POLL_INTERVAL))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;

    let writer = stream.try_clone()?;
    Ok((stream, writer, snapshot))
}

fn send_request(
    stream: &mut UnixStream,
    client_id: &str,
    request_id: &mut u64,
    request: ControlRequest,
) -> io::Result<()> {
    let id = next_request_id(request_id);
    write_request(stream, client_id, id, request)
}

fn send_worker_request(
    writer: Option<&mut UnixStream>,
    client_id: &str,
    request_id: &mut u64,
    request: ControlRequest,
    reader: &mut Option<UnixStream>,
    input: &mut Vec<u8>,
    reconnect_after: &mut std::time::Instant,
) {
    let Some(writer) = writer else {
        return;
    };

    if let Err(error) = send_request(writer, client_id, request_id, request) {
        eprintln!("vanta-shell: controls request could not be sent: {error}");
        *reader = None;
        input.clear();
        *reconnect_after = std::time::Instant::now() + RECONNECT_INTERVAL;
    }
}

fn read_messages(
    stream: &mut UnixStream,
    input: &mut Vec<u8>,
) -> io::Result<Vec<ControlServerMessage>> {
    let mut chunk = [0_u8; 8192];

    let count = match stream.read(&mut chunk) {
        Ok(0) => {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "controls service disconnected",
            ));
        }
        Ok(count) => count,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            return Ok(Vec::new());
        }
        Err(error) if error.kind() == io::ErrorKind::Interrupted => {
            return Ok(Vec::new());
        }
        Err(error) => return Err(error),
    };

    input.extend_from_slice(&chunk[..count]);

    if input.len() > MAX_FRAME_SIZE && !input.contains(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized controls response frame",
        ));
    }

    let mut messages = Vec::new();

    while let Some(newline) = input.iter().position(|byte| *byte == b'\n') {
        if newline > MAX_FRAME_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "oversized controls response frame",
            ));
        }

        let frame: Vec<u8> = input.drain(..=newline).collect();
        let message = serde_json::from_slice(&frame[..newline]).map_err(io::Error::other)?;

        messages.push(message);
    }

    if input.len() > MAX_FRAME_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized controls response frame",
        ));
    }

    Ok(messages)
}

fn state_from_snapshot(snapshot: ControlSnapshot) -> ControlState {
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
        wifi_enabled: snapshot.controls.wifi_enabled,
        wifi_connected: snapshot.controls.wifi_connected,
        bluetooth_powered: snapshot.controls.bluetooth_powered,
        audio_muted: output_muted,
        system_volume_percent: snapshot.audio.master_percent,
        output_volume_percent,
        output_description,
        output_is_bluetooth,
        output_muted,
        audio_stream_count: snapshot.audio.active_streams,
        volume: snapshot.audio.master_percent as f32 / 100.0,
        brightness_percent: snapshot.controls.brightness_percent,
        keyboard_backlight: snapshot.controls.keyboard_backlight,
        wifi_networks: snapshot.controls.wifi_networks,
        bluetooth_devices: snapshot.controls.bluetooth_devices,
    }
}

impl Drop for ControlWorker {
    fn drop(&mut self) {
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(WorkerCommand::Shutdown);
        }

        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
