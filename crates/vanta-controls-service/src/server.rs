use std::{
    collections::VecDeque,
    fs,
    io::{self, Read, Write},
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

#[cfg(test)]
use std::io::BufRead;

use vanta_controls::protocol::{
    ControlErrorCode, ControlRequest, ControlRequestEnvelope, ControlResponse,
    ControlResponseEnvelope, ControlServerMessage, ControlSnapshot, MAX_FRAME_SIZE,
    PROTOCOL_VERSION,
};

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_shutdown_signal(_: libc::c_int) {
    SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
}

fn install_shutdown_handlers() -> io::Result<()> {
    SHUTDOWN_REQUESTED.store(false, Ordering::SeqCst);

    for signal in [libc::SIGINT, libc::SIGTERM] {
        let previous = unsafe {
            libc::signal(
                signal,
                handle_shutdown_signal as *const () as libc::sighandler_t,
            )
        };

        if previous == libc::SIG_ERR {
            return Err(io::Error::last_os_error());
        }
    }

    Ok(())
}

#[cfg(test)]
pub fn read_request<R: BufRead>(reader: &mut R) -> io::Result<Option<ControlRequestEnvelope>> {
    let mut frame = Vec::with_capacity(1024);

    loop {
        let available = reader.fill_buf()?;

        if available.is_empty() {
            if frame.is_empty() {
                return Ok(None);
            }

            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unterminated controls frame",
            ));
        }

        let newline = available.iter().position(|byte| *byte == b'\n');
        let count = newline.map_or(available.len(), |position| position + 1);

        if frame.len() + count > MAX_FRAME_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "oversized controls frame",
            ));
        }

        frame.extend_from_slice(&available[..count]);
        reader.consume(count);

        if newline.is_some() {
            break;
        }
    }

    frame.pop();
    if frame.last() == Some(&b'\r') {
        frame.pop();
    }

    serde_json::from_slice(&frame).map(Some).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid controls request JSON: {error}"),
        )
    })
}

#[cfg(test)]
pub fn write_message<W: Write>(writer: &mut W, message: &ControlServerMessage) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, message).map_err(io::Error::other)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

pub fn response_message(request_id: u64, response: ControlResponse) -> ControlServerMessage {
    ControlServerMessage::Response {
        envelope: ControlResponseEnvelope {
            protocol_version: PROTOCOL_VERSION,
            request_id,
            response,
        },
    }
}

#[derive(Debug, Default)]
pub struct ClientHandshake {
    client_id: Option<String>,
}

impl ClientHandshake {
    pub fn accept(
        &mut self,
        envelope: &ControlRequestEnvelope,
    ) -> Result<(), (ControlErrorCode, String)> {
        if envelope.protocol_version != PROTOCOL_VERSION {
            return Err((
                ControlErrorCode::UnsupportedVersion,
                format!(
                    "unsupported protocol version {}; server supports {}",
                    envelope.protocol_version, PROTOCOL_VERSION
                ),
            ));
        }

        envelope
            .validate()
            .map_err(|message| (ControlErrorCode::InvalidRequest, message))?;

        match self.client_id.as_deref() {
            None => {
                if !matches!(envelope.request, ControlRequest::Hello) {
                    return Err((
                        ControlErrorCode::Unauthorized,
                        "Hello must be the first request".to_owned(),
                    ));
                }

                self.client_id = Some(envelope.client_id.clone());
                Ok(())
            }
            Some(client_id) => {
                if envelope.client_id != client_id {
                    return Err((
                        ControlErrorCode::Unauthorized,
                        "client identity cannot change during a connection".to_owned(),
                    ));
                }

                if matches!(envelope.request, ControlRequest::Hello) {
                    return Err((
                        ControlErrorCode::InvalidRequest,
                        "Hello has already been completed".to_owned(),
                    ));
                }

                Ok(())
            }
        }
    }

    #[cfg(test)]
    pub fn is_authenticated(&self) -> bool {
        self.client_id.is_some()
    }
}

const SOCKET_NAME: &str = "vanta-controls.sock";

const MAX_CLIENTS: usize = 16;
const MAX_OUTBOUND_BYTES: usize = 256 * 1024;
const MAX_OUTBOUND_MESSAGES: usize = 32;

struct OutboundMessage {
    bytes: Vec<u8>,
    state_change: bool,
    microphone_level: bool,
}

struct ClientConnection {
    stream: UnixStream,
    input: Vec<u8>,
    output: VecDeque<OutboundMessage>,
    output_offset: usize,
    pending_bytes: usize,
    handshake: ClientHandshake,
    subscribed: bool,
    visible: bool,
    microphone_meter_active: bool,
    speaker_test_active: bool,
    close_after_flush: bool,
}

impl ClientConnection {
    fn new(stream: UnixStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;

        Ok(Self {
            stream,
            input: Vec::with_capacity(1024),
            output: VecDeque::new(),
            output_offset: 0,
            pending_bytes: 0,
            handshake: ClientHandshake::default(),
            subscribed: false,
            visible: false,
            microphone_meter_active: false,
            speaker_test_active: false,
            close_after_flush: false,
        })
    }

    fn read_requests(&mut self) -> io::Result<Vec<ControlRequestEnvelope>> {
        let mut requests = Vec::new();
        let mut buffer = [0u8; 4096];

        loop {
            match self.stream.read(&mut buffer) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "controls client disconnected",
                    ));
                }
                Ok(count) => {
                    self.input.extend_from_slice(&buffer[..count]);

                    loop {
                        let Some(newline) = self.input.iter().position(|byte| *byte == b'\n')
                        else {
                            if self.input.len() >= MAX_FRAME_SIZE {
                                return Err(io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    "controls frame exceeds maximum size",
                                ));
                            }
                            break;
                        };

                        let frame_len = newline + 1;
                        if frame_len > MAX_FRAME_SIZE {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "controls frame exceeds maximum size",
                            ));
                        }

                        let mut frame: Vec<u8> = self.input.drain(..frame_len).collect();
                        frame.pop();
                        if frame.last() == Some(&b'\r') {
                            frame.pop();
                        }

                        let request = serde_json::from_slice(&frame).map_err(|error| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                format!("invalid controls request JSON: {error}"),
                            )
                        })?;
                        requests.push(request);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }

        Ok(requests)
    }

    fn queue_message(
        &mut self,
        message: &ControlServerMessage,
        state_change: bool,
    ) -> io::Result<()> {
        self.queue_message_inner(message, state_change, false)
    }

    fn queue_microphone_level(&mut self, message: &ControlServerMessage) -> io::Result<()> {
        self.queue_message_inner(message, false, true)
    }

    fn queue_message_inner(
        &mut self,
        message: &ControlServerMessage,
        state_change: bool,
        microphone_level: bool,
    ) -> io::Result<()> {
        let mut bytes = serde_json::to_vec(message).map_err(io::Error::other)?;
        bytes.push(b'\n');

        if state_change || microphone_level {
            let replace_index = self.output.iter().enumerate().find_map(|(index, item)| {
                let message_has_started = index == 0 && self.output_offset > 0;
                let same_kind =
                    item.state_change == state_change && item.microphone_level == microphone_level;
                (same_kind && !message_has_started).then_some(index)
            });

            if let Some(index) = replace_index {
                let existing = &mut self.output[index];
                let next_size = self.pending_bytes - existing.bytes.len() + bytes.len();

                if next_size > MAX_OUTBOUND_BYTES {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "controls client output queue is full",
                    ));
                }

                self.pending_bytes = next_size;
                existing.bytes = bytes;
                return Ok(());
            }
        }

        if self.output.len() >= MAX_OUTBOUND_MESSAGES
            || self.pending_bytes + bytes.len() > MAX_OUTBOUND_BYTES
        {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "controls client output queue is full",
            ));
        }

        self.pending_bytes += bytes.len();
        self.output.push_back(OutboundMessage {
            bytes,
            state_change,
            microphone_level,
        });
        Ok(())
    }

    fn flush_output(&mut self) -> io::Result<()> {
        while let Some(message) = self.output.front() {
            let remaining = &message.bytes[self.output_offset..];

            match self.stream.write(remaining) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "controls client socket closed during write",
                    ));
                }
                Ok(count) => {
                    self.output_offset += count;
                    self.pending_bytes -= count;

                    if self.output_offset == message.bytes.len() {
                        self.output.pop_front();
                        self.output_offset = 0;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }

        Ok(())
    }
}

struct SocketPathGuard(PathBuf);

impl Drop for SocketPathGuard {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.0) {
            if error.kind() != io::ErrorKind::NotFound {
                eprintln!("controls: failed to remove socket: {error}");
            }
        }
    }
}

fn bind_controls_socket() -> io::Result<(UnixListener, SocketPathGuard)> {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "XDG_RUNTIME_DIR is not set"))?;

    let socket_path = PathBuf::from(runtime_dir).join(SOCKET_NAME);

    match fs::symlink_metadata(&socket_path) {
        Ok(metadata) => {
            if !metadata.file_type().is_socket() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "controls socket path exists and is not a Unix socket",
                ));
            }

            match std::os::unix::net::UnixStream::connect(&socket_path) {
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        "another controls service is already listening",
                    ));
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                    ) =>
                {
                    fs::remove_file(&socket_path)?;
                }
                Err(error) => return Err(error),
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    let listener = UnixListener::bind(&socket_path)?;

    if let Err(error) = fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600)) {
        let _ = fs::remove_file(&socket_path);
        return Err(error);
    }

    if let Err(error) = listener.set_nonblocking(true) {
        let _ = fs::remove_file(&socket_path);
        return Err(error);
    }

    Ok((listener, SocketPathGuard(socket_path)))
}

fn process_request(
    backend: &mut crate::service::ControlBackend,
    client: &mut ClientConnection,
    envelope: ControlRequestEnvelope,
    microphone_meter_in_use: bool,
    speaker_test_in_use: bool,
) -> io::Result<Option<ControlSnapshot>> {
    let request_id = envelope.request_id;
    let request = envelope.request.clone();

    if let Err((code, message)) = client.handshake.accept(&envelope) {
        let response = ControlResponse::Error { code, message };
        client.queue_message(&response_message(request_id, response), false)?;
        client.close_after_flush = true;
        return Ok(None);
    }

    match request {
        ControlRequest::Hello => {
            client.queue_message(
                &response_message(request_id, ControlResponse::HelloAccepted),
                false,
            )?;
            Ok(None)
        }
        ControlRequest::Subscribe { visible } => {
            client.subscribed = true;
            client.visible = visible;
            if !visible && client.microphone_meter_active {
                backend.stop_microphone_meter();
                client.microphone_meter_active = false;
            }
            if !visible && client.speaker_test_active {
                backend.stop_speaker_test();
                client.speaker_test_active = false;
            }

            let response = backend.dispatch(ControlRequest::GetState);
            client.queue_message(&response_message(request_id, response), false)?;
            Ok(None)
        }
        ControlRequest::Unsubscribe => {
            client.subscribed = false;
            client.visible = false;
            if client.microphone_meter_active {
                backend.stop_microphone_meter();
                client.microphone_meter_active = false;
            }
            if client.speaker_test_active {
                backend.stop_speaker_test();
                client.speaker_test_active = false;
            }
            client.queue_message(
                &response_message(request_id, ControlResponse::CommandAccepted),
                false,
            )?;
            Ok(None)
        }
        ControlRequest::StartMicrophoneMeter { source_name } => {
            let response = if !client.subscribed || !client.visible {
                ControlResponse::Error {
                    code: ControlErrorCode::OperationFailed,
                    message: "The Sound page must be visible to start microphone metering"
                        .to_owned(),
                }
            } else if microphone_meter_in_use && !client.microphone_meter_active {
                ControlResponse::Error {
                    code: ControlErrorCode::OperationFailed,
                    message: "The microphone meter is already in use by another client".to_owned(),
                }
            } else {
                backend.dispatch(ControlRequest::StartMicrophoneMeter { source_name })
            };

            if matches!(response, ControlResponse::CommandAccepted) {
                client.microphone_meter_active = true;
            }
            client.queue_message(&response_message(request_id, response), false)?;
            Ok(None)
        }
        ControlRequest::StopMicrophoneMeter => {
            if client.microphone_meter_active {
                backend.stop_microphone_meter();
                client.microphone_meter_active = false;
            }
            client.queue_message(
                &response_message(request_id, ControlResponse::CommandAccepted),
                false,
            )?;
            Ok(None)
        }
        request @ (ControlRequest::StartSpeakerRecording { .. }
        | ControlRequest::StartSpeakerPlayback { .. }
        | ControlRequest::SetSpeakerPlaybackRoute { .. }) => {
            let response = if !client.subscribed || !client.visible {
                ControlResponse::Error {
                    code: ControlErrorCode::OperationFailed,
                    message: "The Sound page must be visible to run a speaker test".to_owned(),
                }
            } else if speaker_test_in_use && !client.speaker_test_active {
                ControlResponse::Error {
                    code: ControlErrorCode::OperationFailed,
                    message: "The speaker test is already in use by another client".to_owned(),
                }
            } else {
                backend.dispatch(request)
            };

            if matches!(response, ControlResponse::CommandAccepted) {
                client.speaker_test_active = true;
            }
            client.queue_message(&response_message(request_id, response), false)?;
            Ok(None)
        }
        ControlRequest::StopSpeakerRecording | ControlRequest::StopSpeakerPlayback => {
            let response = if client.speaker_test_active {
                backend.dispatch(request)
            } else {
                ControlResponse::Error {
                    code: ControlErrorCode::OperationFailed,
                    message: "This client does not own the speaker test".to_owned(),
                }
            };
            client.queue_message(&response_message(request_id, response), false)?;
            Ok(None)
        }
        other => {
            let should_broadcast = !matches!(other, ControlRequest::GetState);
            let response = backend.dispatch(other);
            let snapshot = match &response {
                ControlResponse::State { snapshot } => Some(snapshot.clone()),
                _ => None,
            };

            client.queue_message(&response_message(request_id, response), false)?;

            if should_broadcast {
                Ok(snapshot)
            } else {
                Ok(None)
            }
        }
    }
}

fn has_visible_subscriber(clients: &[ClientConnection]) -> bool {
    clients
        .iter()
        .any(|client| client.subscribed && client.visible)
}

fn broadcast_state(clients: &mut [ClientConnection], snapshot: &ControlSnapshot) {
    let message = ControlServerMessage::StateChanged {
        snapshot: snapshot.clone(),
    };

    for client in clients.iter_mut().filter(|client| client.subscribed) {
        if let Err(error) = client.queue_message(&message, true) {
            eprintln!("controls: closing slow client: {error}");
            client.close_after_flush = true;
        }
    }
}

pub fn run_server() -> io::Result<()> {
    install_shutdown_handlers()?;

    let (listener, _socket_guard) = bind_controls_socket()?;
    let mut backend = crate::service::ControlBackend::new();
    let mut clients: Vec<ClientConnection> = Vec::new();
    let mut last_refresh = Instant::now();
    let mut last_microphone_level = Instant::now();

    eprintln!("controls: listening on {}", SOCKET_NAME);

    loop {
        if SHUTDOWN_REQUESTED.load(Ordering::SeqCst) {
            eprintln!("controls: shutdown requested; closing service");
            backend.stop_microphone_meter();
            return Ok(());
        }

        loop {
            match listener.accept() {
                Ok((stream, _address)) => {
                    if clients.len() >= MAX_CLIENTS {
                        drop(stream);
                        continue;
                    }

                    match ClientConnection::new(stream) {
                        Ok(client) => clients.push(client),
                        Err(error) => eprintln!("controls: client setup failed: {error}"),
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }

        let mut disconnected = Vec::new();
        let mut broadcasts = Vec::new();

        for index in 0..clients.len() {
            let requests = match clients[index].read_requests() {
                Ok(requests) => requests,
                Err(error) => {
                    eprintln!("controls: client read failed: {error}");
                    disconnected.push(index);
                    continue;
                }
            };

            for request in requests {
                let microphone_meter_in_use =
                    clients.iter().enumerate().any(|(other_index, client)| {
                        other_index != index && client.microphone_meter_active
                    });
                let speaker_test_in_use =
                    clients.iter().enumerate().any(|(other_index, client)| {
                        other_index != index && client.speaker_test_active
                    });
                match process_request(
                    &mut backend,
                    &mut clients[index],
                    request,
                    microphone_meter_in_use,
                    speaker_test_in_use,
                ) {
                    Ok(Some(snapshot)) => broadcasts.push(snapshot),
                    Ok(None) => {}
                    Err(error) => {
                        eprintln!("controls: client request failed: {error}");
                        disconnected.push(index);
                        break;
                    }
                }

                if clients[index].close_after_flush {
                    break;
                }
            }
        }

        for snapshot in broadcasts {
            broadcast_state(&mut clients, &snapshot);
        }

        if let Some(snapshot) = backend.refresh_network_events() {
            broadcast_state(&mut clients, &snapshot);
        }

        let visible_subscriber = has_visible_subscriber(&clients);
        backend.refresh_speaker_test();

        if last_microphone_level.elapsed() >= Duration::from_millis(40) {
            if let Some(peak_milli) = backend.microphone_peak_milli() {
                let message = ControlServerMessage::MicrophoneLevel { peak_milli };
                for client in clients
                    .iter_mut()
                    .filter(|client| client.microphone_meter_active)
                {
                    if let Err(error) = client.queue_microphone_level(&message) {
                        eprintln!("controls: closing slow microphone-meter client: {error}");
                        client.close_after_flush = true;
                    }
                }
            }
            last_microphone_level = Instant::now();
        }

        if visible_subscriber && last_refresh.elapsed() >= Duration::from_millis(750) {
            match backend.refresh() {
                Ok(Some(snapshot)) => broadcast_state(&mut clients, &snapshot),
                Ok(None) => {}
                Err(error) => eprintln!("controls: periodic refresh failed: {error}"),
            }
            last_refresh = Instant::now();
        }

        for (index, client) in clients.iter_mut().enumerate() {
            if disconnected.contains(&index) {
                continue;
            }

            if let Err(error) = client.flush_output() {
                eprintln!("controls: client write failed: {error}");
                disconnected.push(index);
                continue;
            }

            if client.close_after_flush && client.output.is_empty() {
                disconnected.push(index);
            }
        }

        disconnected.sort_unstable();
        disconnected.dedup();
        let mut microphone_owner_disconnected = false;
        let mut speaker_test_owner_disconnected = false;
        for index in disconnected.into_iter().rev() {
            microphone_owner_disconnected |= clients[index].microphone_meter_active;
            speaker_test_owner_disconnected |= clients[index].speaker_test_active;
            clients.remove(index);
        }
        if microphone_owner_disconnected {
            backend.stop_microphone_meter();
        }
        if speaker_test_owner_disconnected {
            backend.stop_speaker_test();
        }

        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use vanta_controls::protocol::{ControlRequest, ControlServerMessage};

    fn valid_request() -> Vec<u8> {
        let request = ControlRequestEnvelope {
            protocol_version: PROTOCOL_VERSION,
            request_id: 7,
            client_id: "vanta-shell".to_owned(),
            request: ControlRequest::Hello,
        };
        let mut bytes = serde_json::to_vec(&request).unwrap();
        bytes.push(b'\n');
        bytes
    }

    fn envelope(request: ControlRequest) -> ControlRequestEnvelope {
        ControlRequestEnvelope {
            protocol_version: PROTOCOL_VERSION,
            request_id: 1,
            client_id: "vanta-shell".to_owned(),
            request,
        }
    }

    fn test_snapshot(brightness_percent: Option<u32>) -> ControlSnapshot {
        ControlSnapshot {
            controls: vanta_controls::protocol::ControlStateSnapshot {
                wifi_enabled: true,
                wifi_connected: true,
                bluetooth_powered: false,
                brightness_percent,
                keyboard_backlight: None,
                wifi_networks: Vec::new(),
                bluetooth_devices: Vec::new(),
                ethernet_devices: Vec::new(),
            },
            audio: vanta_controls::audio::AudioSnapshot {
                master_percent: 100,
                output: None,
                outputs: Vec::new(),
                inputs: Vec::new(),
                active_streams: 0,
            },
        }
    }

    fn state_message(brightness_percent: Option<u32>) -> ControlServerMessage {
        ControlServerMessage::StateChanged {
            snapshot: test_snapshot(brightness_percent),
        }
    }

    #[test]
    fn handshake_requires_hello_first() {
        let mut handshake = ClientHandshake::default();
        let error = handshake
            .accept(&envelope(ControlRequest::GetState))
            .unwrap_err();

        assert_eq!(
            error.0,
            vanta_controls::protocol::ControlErrorCode::Unauthorized
        );
        assert!(!handshake.is_authenticated());
    }

    #[test]
    fn handshake_accepts_hello() {
        let mut handshake = ClientHandshake::default();
        assert!(handshake.accept(&envelope(ControlRequest::Hello)).is_ok());
        assert!(handshake.is_authenticated());
    }

    #[test]
    fn handshake_rejects_second_hello() {
        let mut handshake = ClientHandshake::default();
        handshake.accept(&envelope(ControlRequest::Hello)).unwrap();

        let error = handshake
            .accept(&envelope(ControlRequest::Hello))
            .unwrap_err();
        assert_eq!(
            error.0,
            vanta_controls::protocol::ControlErrorCode::InvalidRequest
        );
    }

    #[test]
    fn handshake_locks_client_identity() {
        let mut handshake = ClientHandshake::default();
        handshake.accept(&envelope(ControlRequest::Hello)).unwrap();

        let mut changed = envelope(ControlRequest::GetState);
        changed.client_id = "another-client".to_owned();

        let error = handshake.accept(&changed).unwrap_err();
        assert_eq!(
            error.0,
            vanta_controls::protocol::ControlErrorCode::Unauthorized
        );
    }

    #[test]
    fn handshake_rejects_unsupported_version() {
        let mut handshake = ClientHandshake::default();
        let mut request = envelope(ControlRequest::Hello);
        request.protocol_version += 1;

        let error = handshake.accept(&request).unwrap_err();
        assert_eq!(
            error.0,
            vanta_controls::protocol::ControlErrorCode::UnsupportedVersion
        );
    }

    #[test]
    fn handshake_rejects_zero_request_id() {
        let mut handshake = ClientHandshake::default();
        let mut request = envelope(ControlRequest::Hello);
        request.request_id = 0;

        let error = handshake.accept(&request).unwrap_err();
        assert_eq!(
            error.0,
            vanta_controls::protocol::ControlErrorCode::InvalidRequest
        );
    }

    #[test]
    fn reads_valid_request_frame() {
        let mut reader = Cursor::new(valid_request());
        let request = read_request(&mut reader).unwrap().unwrap();
        assert_eq!(request.request_id, 7);
    }

    #[test]
    fn accepts_crlf_frame_ending() {
        let mut bytes = valid_request();
        bytes.pop();
        bytes.extend_from_slice(b"\r\n");

        let mut reader = Cursor::new(bytes);
        assert!(read_request(&mut reader).unwrap().is_some());
    }

    #[test]
    fn rejects_unterminated_frame() {
        let mut bytes = valid_request();
        bytes.pop();

        let error = read_request(&mut Cursor::new(bytes)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn rejects_oversized_frame() {
        let bytes = vec![b'x'; MAX_FRAME_SIZE + 1];
        let error = read_request(&mut Cursor::new(bytes)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn rejects_invalid_json() {
        let error = read_request(&mut Cursor::new(b"{invalid}\n".to_vec())).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn state_notifications_coalesce_when_not_started() {
        let (stream, _peer) = UnixStream::pair().unwrap();
        let mut client = ClientConnection::new(stream).unwrap();

        client
            .queue_message(&state_message(Some(20)), true)
            .unwrap();
        client
            .queue_message(&state_message(Some(80)), true)
            .unwrap();

        assert_eq!(client.output.len(), 1);
        assert_eq!(client.pending_bytes, client.output[0].bytes.len());

        let decoded: ControlServerMessage =
            serde_json::from_slice(&client.output[0].bytes[..client.output[0].bytes.len() - 1])
                .unwrap();

        assert_eq!(decoded, state_message(Some(80)));
    }

    #[test]
    fn partially_written_state_notification_is_never_replaced() {
        let (stream, _peer) = UnixStream::pair().unwrap();
        let mut client = ClientConnection::new(stream).unwrap();

        client
            .queue_message(&state_message(Some(20)), true)
            .unwrap();
        let original = client.output[0].bytes.clone();
        client.output_offset = 3;

        client
            .queue_message(&state_message(Some(80)), true)
            .unwrap();

        assert_eq!(client.output.len(), 2);
        assert_eq!(client.output[0].bytes, original);
        assert_eq!(client.output_offset, 3);
    }

    #[test]
    fn state_notification_replaces_only_unstarted_message_after_partial_write() {
        let (stream, _peer) = UnixStream::pair().unwrap();
        let mut client = ClientConnection::new(stream).unwrap();

        client
            .queue_message(&state_message(Some(10)), true)
            .unwrap();
        client.output_offset = 2;
        client
            .queue_message(&state_message(Some(20)), true)
            .unwrap();
        client
            .queue_message(&state_message(Some(90)), true)
            .unwrap();

        assert_eq!(client.output.len(), 2);

        let decoded: ControlServerMessage =
            serde_json::from_slice(&client.output[1].bytes[..client.output[1].bytes.len() - 1])
                .unwrap();

        assert_eq!(decoded, state_message(Some(90)));
    }

    #[test]
    fn outbound_queue_enforces_message_limit() {
        let (stream, _peer) = UnixStream::pair().unwrap();
        let mut client = ClientConnection::new(stream).unwrap();

        for _ in 0..MAX_OUTBOUND_MESSAGES {
            client
                .queue_message(&response_message(1, ControlResponse::HelloAccepted), false)
                .unwrap();
        }

        let error = client
            .queue_message(&response_message(2, ControlResponse::HelloAccepted), false)
            .unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::WriteZero);
        assert_eq!(client.output.len(), MAX_OUTBOUND_MESSAGES);
    }

    fn client_with_visibility(subscribed: bool, visible: bool) -> ClientConnection {
        let (stream, _peer) = UnixStream::pair().unwrap();
        let mut client = ClientConnection::new(stream).unwrap();
        client.subscribed = subscribed;
        client.visible = visible;
        client
    }

    #[test]
    fn hidden_subscriber_does_not_activate_periodic_polling() {
        let clients = vec![client_with_visibility(true, false)];
        assert!(!has_visible_subscriber(&clients));
    }

    #[test]
    fn visible_subscriber_activates_periodic_polling() {
        let clients = vec![client_with_visibility(true, true)];
        assert!(has_visible_subscriber(&clients));
    }

    #[test]
    fn hidden_client_does_not_override_another_visible_client() {
        let clients = vec![
            client_with_visibility(true, false),
            client_with_visibility(true, true),
        ];
        assert!(has_visible_subscriber(&clients));
    }

    #[test]
    fn polling_stops_when_last_visible_client_unsubscribes() {
        let mut clients = vec![
            client_with_visibility(true, false),
            client_with_visibility(true, true),
        ];

        assert!(has_visible_subscriber(&clients));

        clients[1].subscribed = false;
        clients[1].visible = false;

        assert!(!has_visible_subscriber(&clients));
    }

    #[test]
    fn response_is_newline_delimited_json() {
        let message = response_message(7, ControlResponse::HelloAccepted);
        let mut output = Vec::new();

        write_message(&mut output, &message).unwrap();

        assert_eq!(output.last(), Some(&b'\n'));
        let decoded: ControlServerMessage =
            serde_json::from_slice(&output[..output.len() - 1]).unwrap();
        assert_eq!(decoded, message);
    }
}
