//! Reusable asynchronous client for the Vanta controls service.

use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use vanta_controls::protocol::{
    ControlRequest, ControlRequestEnvelope, ControlResponse, ControlServerMessage, ControlSnapshot,
    MAX_FRAME_SIZE, PROTOCOL_VERSION,
};

const SOCKET_NAME: &str = "vanta-controls.sock";
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const RECONNECT_INTERVAL: Duration = Duration::from_secs(1);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

/// Events emitted by the background controls-service worker.
#[derive(Debug, Clone)]
pub enum ClientEvent {
    Snapshot(ControlSnapshot),
    Error(String),
}

enum WorkerCommand {
    SetVisible(bool),
    Request(ControlRequest),
    Shutdown,
}

/// Background client for the Vanta controls service.
///
/// Socket operations and reconnection happen on a dedicated thread.
/// The frontend receives snapshots through the supplied channel.
pub struct ControlsClient {
    sender: Option<Sender<WorkerCommand>>,
    worker: Option<JoinHandle<()>>,
}

impl ControlsClient {
    /// Starts the client worker and begins connecting to the service.
    pub fn new(
        client_id: impl Into<String>,
        event_sender: Sender<ClientEvent>,
    ) -> io::Result<Self> {
        let client_id = client_id.into();
        validate_client_id(&client_id)?;

        let (sender, receiver) = mpsc::channel();

        let worker = thread::Builder::new()
            .name("vanta-controls-client".into())
            .spawn(move || {
                run_worker(client_id, receiver, event_sender);
            })?;

        Ok(Self {
            sender: Some(sender),
            worker: Some(worker),
        })
    }

    /// Changes the service subscription visibility.
    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        self.send(WorkerCommand::SetVisible(visible))
    }

    /// Queues a protocol request for the background worker.
    pub fn request(&self, request: ControlRequest) -> Result<(), String> {
        self.send(WorkerCommand::Request(request))
    }

    /// Requests refreshed connectivity information.
    pub fn refresh_connectivity(&self) -> Result<(), String> {
        self.request(ControlRequest::RefreshConnectivity)
    }

    fn send(&self, command: WorkerCommand) -> Result<(), String> {
        self.sender
            .as_ref()
            .ok_or_else(|| "Controls client is unavailable".to_owned())?
            .send(command)
            .map_err(|_| "Controls client has stopped".to_owned())
    }
}

impl Drop for ControlsClient {
    fn drop(&mut self) {
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(WorkerCommand::Shutdown);
        }

        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn validate_client_id(client_id: &str) -> io::Result<()> {
    let valid = !client_id.is_empty()
        && client_id.len() <= vanta_controls::protocol::MAX_CLIENT_ID_LEN
        && client_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));

    if valid {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "client_id must contain 1 to 64 ASCII letters, digits, '.', '_' or '-'",
        ))
    }
}

fn run_worker(
    client_id: String,
    receiver: Receiver<WorkerCommand>,
    event_sender: Sender<ClientEvent>,
) {
    let mut visible = false;
    let mut request_id = 1_u64;
    let mut reader: Option<UnixStream> = None;
    let mut writer: Option<UnixStream> = None;
    let mut input = Vec::with_capacity(4096);
    let mut reconnect_after = Instant::now();
    let mut pending_command = None;

    loop {
        if reader.is_none() && Instant::now() >= reconnect_after {
            match connect_service(&client_id, &mut request_id, visible) {
                Ok((next_reader, next_writer, snapshot)) => {
                    reader = Some(next_reader);
                    writer = Some(next_writer);
                    input.clear();

                    if event_sender.send(ClientEvent::Snapshot(snapshot)).is_err() {
                        break;
                    }
                }
                Err(error) => {
                    let _ = event_sender.send(ClientEvent::Error(format!(
                        "Controls service unavailable: {error}"
                    )));
                    reconnect_after = Instant::now() + RECONNECT_INTERVAL;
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
                        let _ = event_sender.send(ClientEvent::Error(format!(
                            "Controls visibility update failed: {error}"
                        )));
                        reader = None;
                        writer = None;
                        input.clear();
                        reconnect_after = Instant::now() + RECONNECT_INTERVAL;
                    }
                }
            }

            Ok(WorkerCommand::Request(request @ ControlRequest::SetMasterVolumePercent { .. })) => {
                let mut percent = match request {
                    ControlRequest::SetMasterVolumePercent { percent } => percent,
                    _ => unreachable!(),
                };

                // Keep only the latest consecutive master-volume update.
                while let Ok(command) = receiver.try_recv() {
                    match command {
                        WorkerCommand::Request(ControlRequest::SetMasterVolumePercent {
                            percent: next,
                        }) => percent = next,
                        other => {
                            pending_command = Some(other);
                            break;
                        }
                    }
                }

                if let Some(stream) = writer.as_mut() {
                    if let Err(error) = send_request(
                        stream,
                        &client_id,
                        &mut request_id,
                        ControlRequest::SetMasterVolumePercent {
                            percent: percent.min(100),
                        },
                    ) {
                        let _ = event_sender.send(ClientEvent::Error(format!(
                            "Controls request could not be sent: {error}"
                        )));
                        reader = None;
                        writer = None;
                        input.clear();
                        reconnect_after = Instant::now() + RECONNECT_INTERVAL;
                    }
                }
            }

            Ok(WorkerCommand::Request(request)) => {
                if let Some(stream) = writer.as_mut() {
                    if let Err(error) = send_request(stream, &client_id, &mut request_id, request) {
                        let _ = event_sender.send(ClientEvent::Error(format!(
                            "Controls request could not be sent: {error}"
                        )));
                        reader = None;
                        writer = None;
                        input.clear();
                        reconnect_after = Instant::now() + RECONNECT_INTERVAL;
                    }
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
                                if event_sender.send(ClientEvent::Snapshot(snapshot)).is_err() {
                                    return;
                                }
                            }
                            // Meter samples are handled by the Sound page's dedicated client.
                            ControlServerMessage::MicrophoneLevel { .. } => {}
                            ControlServerMessage::Response { envelope } => {
                                match envelope.response {
                                    ControlResponse::State { snapshot } => {
                                        if event_sender
                                            .send(ClientEvent::Snapshot(snapshot))
                                            .is_err()
                                        {
                                            return;
                                        }
                                    }
                                    ControlResponse::Error { code, message } => {
                                        let _ = event_sender.send(ClientEvent::Error(format!(
                                            "Controls request failed ({code:?}): {message}"
                                        )));
                                    }
                                    ControlResponse::HelloAccepted
                                    | ControlResponse::CommandAccepted => {}
                                }
                            }
                        }
                    }
                }
                Err(error) => {
                    let _ = event_sender.send(ClientEvent::Error(format!(
                        "Controls connection lost: {error}"
                    )));
                    reader = None;
                    writer = None;
                    input.clear();
                    reconnect_after = Instant::now() + RECONNECT_INTERVAL;
                }
            }
        }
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

    match read_handshake_response(stream)? {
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
    let mut stream = UnixStream::connect(socket_path()?)?;

    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    stream.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;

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
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;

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
        messages.push(serde_json::from_slice(&frame[..newline]).map_err(io::Error::other)?);
    }

    if input.len() > MAX_FRAME_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized controls response frame",
        ));
    }

    Ok(messages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_client_ids() {
        assert!(validate_client_id("vanta-shell").is_ok());
        assert!(validate_client_id("control.center_1").is_ok());
    }

    #[test]
    fn rejects_invalid_client_ids() {
        assert!(validate_client_id("").is_err());
        assert!(validate_client_id("invalid client").is_err());
        assert!(validate_client_id("client/one").is_err());
        assert!(validate_client_id(&"x".repeat(65)).is_err());
    }

    #[test]
    fn connects_subscribes_sends_requests_and_receives_state_updates() {
        use std::{
            fs,
            io::{BufRead, BufReader, Write},
            os::unix::net::{UnixListener, UnixStream},
            sync::Mutex,
            time::Duration,
        };
        use vanta_controls::{
            audio::AudioSnapshot,
            protocol::{ControlRequestEnvelope, ControlResponseEnvelope, ControlStateSnapshot},
        };

        static ENV_LOCK: Mutex<()> = Mutex::new(());
        let _lock = ENV_LOCK.lock().expect("lock test environment");

        let runtime_dir =
            std::env::temp_dir().join(format!("vanta-controls-client-test-{}", std::process::id()));
        fs::create_dir(&runtime_dir).expect("create runtime directory");

        let previous_runtime_dir = std::env::var_os("XDG_RUNTIME_DIR");
        std::env::set_var("XDG_RUNTIME_DIR", &runtime_dir);

        let socket_path = runtime_dir.join(SOCKET_NAME);
        let listener = UnixListener::bind(&socket_path).expect("bind mock socket");

        let make_snapshot = |wifi_enabled| ControlSnapshot {
            controls: ControlStateSnapshot {
                wifi_enabled,
                wifi_connected: false,
                bluetooth_powered: false,
                brightness_percent: Some(65),
                keyboard_backlight: None,
                wifi_networks: Vec::new(),
                bluetooth_devices: Vec::new(),
                ethernet_devices: Vec::new(),
            },
            audio: AudioSnapshot::default(),
        };

        let initial_snapshot = make_snapshot(false);
        let updated_snapshot = make_snapshot(true);
        let server_initial = initial_snapshot.clone();
        let server_updated = updated_snapshot.clone();

        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept client");
            let read_stream = stream.try_clone().expect("clone stream");
            let mut reader = BufReader::new(read_stream);

            let read_request = |reader: &mut BufReader<UnixStream>| {
                let mut frame = String::new();
                assert_ne!(
                    reader.read_line(&mut frame).expect("read request"),
                    0,
                    "client disconnected"
                );
                serde_json::from_str::<ControlRequestEnvelope>(&frame).expect("decode request")
            };

            let write_message = |stream: &mut UnixStream, message: &ControlServerMessage| {
                serde_json::to_writer(&mut *stream, message).expect("encode response");
                stream.write_all(b"\n").expect("write newline");
                stream.flush().expect("flush response");
            };

            let response = |request_id, response| ControlServerMessage::Response {
                envelope: ControlResponseEnvelope {
                    protocol_version: PROTOCOL_VERSION,
                    request_id,
                    response,
                },
            };

            let hello = read_request(&mut reader);
            assert_eq!(hello.request, ControlRequest::Hello);
            assert_eq!(hello.client_id, "client-integration-test");
            write_message(
                &mut stream,
                &response(hello.request_id, ControlResponse::HelloAccepted),
            );

            let subscribe = read_request(&mut reader);
            assert_eq!(
                subscribe.request,
                ControlRequest::Subscribe { visible: false }
            );
            write_message(
                &mut stream,
                &response(
                    subscribe.request_id,
                    ControlResponse::State {
                        snapshot: server_initial,
                    },
                ),
            );

            let command = read_request(&mut reader);
            assert_eq!(
                command.request,
                ControlRequest::SetWifiEnabled { enabled: true }
            );
            write_message(
                &mut stream,
                &response(command.request_id, ControlResponse::CommandAccepted),
            );
            write_message(
                &mut stream,
                &ControlServerMessage::StateChanged {
                    snapshot: server_updated,
                },
            );
        });

        let (event_sender, event_receiver) = mpsc::channel();
        let client =
            ControlsClient::new("client-integration-test", event_sender).expect("start client");

        match event_receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("initial snapshot")
        {
            ClientEvent::Snapshot(snapshot) => assert_eq!(snapshot, initial_snapshot),
            ClientEvent::Error(error) => panic!("unexpected client error: {error}"),
        }

        client
            .request(ControlRequest::SetWifiEnabled { enabled: true })
            .expect("queue wifi command");

        match event_receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("updated snapshot")
        {
            ClientEvent::Snapshot(snapshot) => assert_eq!(snapshot, updated_snapshot),
            ClientEvent::Error(error) => panic!("unexpected client error: {error}"),
        }

        drop(client);
        server.join().expect("mock server completes");

        if let Some(previous) = previous_runtime_dir {
            std::env::set_var("XDG_RUNTIME_DIR", previous);
        } else {
            std::env::remove_var("XDG_RUNTIME_DIR");
        }
        fs::remove_dir_all(runtime_dir).expect("remove runtime directory");
    }

    #[test]
    fn request_ids_wrap_without_zero() {
        let mut id = u64::MAX;
        assert_eq!(next_request_id(&mut id), u64::MAX);
        assert_eq!(next_request_id(&mut id), 1);
    }
}
