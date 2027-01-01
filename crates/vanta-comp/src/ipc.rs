use std::{
    fs,
    io::{self, BufRead, Read, Write},
    mem::{size_of, MaybeUninit},
    os::{
        fd::AsRawFd,
        unix::fs::{FileTypeExt, PermissionsExt},
        unix::net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use smithay::reexports::calloop::{channel, channel::Event, EventLoop};
use vanta_app_platform::{
    instance::InstanceManager,
    launch::{prepare_process_launch, LaunchInput, LaunchPlan},
    ApplicationCatalog,
};
use vanta_ipc::{Action, ActionResult, Request, RequestStatus, Response, PROTOCOL_VERSION};

use crate::Vanta;

const MAX_FRAME_SIZE: usize = 8 * 1024;
const CLIENT_READ_TIMEOUT: Duration = Duration::from_secs(2);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(5);

struct IpcMessage {
    request: Request,
    reply: mpsc::SyncSender<Response>,
    peer_credentials: Option<(i32, u32)>,
}

enum IpcEvent {
    Request(IpcMessage),
    LaunchCompleted {
        reply: mpsc::SyncSender<Response>,
        response: Response,
    },
    NightLightCompleted {
        reply: mpsc::SyncSender<Response>,
        response: Response,
    },
}

struct NightLightJob {
    request: Request,
    reply: mpsc::SyncSender<Response>,
}

enum NightLightCommand {
    Execute(NightLightJob),
    Shutdown,
}

struct NightLightWorker {
    sender: mpsc::Sender<NightLightCommand>,
    worker: Option<JoinHandle<()>>,
}

impl NightLightWorker {
    fn start(completion_sender: channel::Sender<IpcEvent>) -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel::<NightLightCommand>();

        let worker = thread::Builder::new()
            .name("vanta-gnome-night-light".to_owned())
            .spawn(move || {
                while let Ok(command) = receiver.recv() {
                    let job = match command {
                        NightLightCommand::Execute(job) => job,
                        NightLightCommand::Shutdown => break,
                    };

                    let request_id = job.request.request_id;
                    let action_name = match &job.request.action {
                        Action::GetNightLightState => "GetNightLightState",
                        Action::SetNightLight { .. } => "SetNightLight",
                        Action::GetLocationState => "GetLocationState",
                        Action::SetLocation { .. } => "SetLocation",
                        _ => "Unknown",
                    };

                    eprintln!(
                        "vanta-comp: GNOME Night Light worker received request={} action={}",
                        request_id, action_name
                    );

                    let response = execute_gnome_settings(job.request);

                    match &response.result {
                        Some(ActionResult::NightLight {
                            supported,
                            enabled,
                            temperature_kelvin,
                        }) => eprintln!(
                            "vanta-comp: GNOME Night Light completed request={} supported={} enabled={} temperature={}K",
                            request_id, supported, enabled, temperature_kelvin
                        ),
                        Some(ActionResult::Location { supported, enabled }) => eprintln!(
                            "vanta-comp: GNOME Location completed request={} supported={} enabled={}",
                            request_id, supported, enabled
                        ),
                        Some(ActionResult::Err { message }) => eprintln!(
                            "vanta-comp: GNOME settings failed request={}: {}",
                            request_id, message
                        ),
                        other => eprintln!(
                            "vanta-comp: GNOME Night Light unexpected response request={}: {:?}",
                            request_id, other
                        ),
                    }

                    if completion_sender
                        .send(IpcEvent::NightLightCompleted {
                            reply: job.reply,
                            response,
                        })
                        .is_err()
                    {
                        tracing::debug!("IPC event loop closed before Night Light completion");
                    }
                }
            })?;

        Ok(Self {
            sender,
            worker: Some(worker),
        })
    }
}

impl Drop for NightLightWorker {
    fn drop(&mut self) {
        let _ = self.sender.send(NightLightCommand::Shutdown);

        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                tracing::warn!("GNOME Night Light worker panicked");
            }
        }
    }
}

fn is_gnome_session() -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let session = std::env::var("DESKTOP_SESSION").unwrap_or_default();

    desktop
        .split(':')
        .any(|entry| entry.eq_ignore_ascii_case("gnome"))
        || session.eq_ignore_ascii_case("gnome")
}

fn execute_gnome_settings(request: Request) -> Response {
    let request_id = request.request_id;

    let result: Result<ActionResult, String> = match request.action {
        Action::GetNightLightState => {
            vanta_system::night_light::read_state().map(|(enabled, temperature_kelvin)| {
                ActionResult::NightLight {
                    supported: true,
                    enabled,
                    temperature_kelvin,
                }
            })
        }
        Action::SetNightLight {
            enabled,
            temperature_kelvin,
        } => vanta_system::night_light::set_state(enabled, temperature_kelvin).map(
            |(enabled, temperature_kelvin)| ActionResult::NightLight {
                supported: true,
                enabled,
                temperature_kelvin,
            },
        ),
        Action::GetLocationState => {
            vanta_system::location::read_state().map(|enabled| ActionResult::Location {
                supported: true,
                enabled,
            })
        }
        Action::SetLocation { enabled } => {
            vanta_system::location::set_state(enabled).map(|enabled| ActionResult::Location {
                supported: true,
                enabled,
            })
        }
        _ => {
            return error_response(
                request_id,
                RequestStatus::Rejected,
                "Unsupported request sent to the GNOME settings worker".to_owned(),
            );
        }
    };

    match result {
        Ok(result) => Response {
            protocol_version: PROTOCOL_VERSION,
            request_id,
            status: RequestStatus::Completed,
            result: Some(result),
        },
        Err(error) => error_response(request_id, RequestStatus::Failed, error),
    }
}

struct LaunchJob {
    application_id: String,
    request_id: u64,
    reply: mpsc::SyncSender<Response>,
}

enum LaunchCommand {
    Launch(LaunchJob),
    Shutdown,
}

struct LaunchWorker {
    sender: mpsc::Sender<LaunchCommand>,
    worker: Option<JoinHandle<()>>,
}

impl LaunchWorker {
    fn start(
        manager: Arc<InstanceManager>,
        catalog: Arc<ApplicationCatalog>,
        completion_sender: channel::Sender<IpcEvent>,
    ) -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel::<LaunchCommand>();

        let worker = thread::Builder::new()
            .name("vanta-launch".to_owned())
            .spawn(move || {
                while let Ok(command) = receiver.recv() {
                    let job = match command {
                        LaunchCommand::Launch(job) => job,
                        LaunchCommand::Shutdown => break,
                    };

                    let response =
                        execute_launch(job.request_id, &job.application_id, &catalog, &manager);

                    if completion_sender
                        .send(IpcEvent::LaunchCompleted {
                            reply: job.reply,
                            response,
                        })
                        .is_err()
                    {
                        tracing::debug!("IPC event loop closed before launch completion");
                    }
                }
            })?;

        Ok(Self {
            sender,
            worker: Some(worker),
        })
    }
}

impl Drop for LaunchWorker {
    fn drop(&mut self) {
        let _ = self.sender.send(LaunchCommand::Shutdown);

        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                tracing::warn!("Vanta launch worker panicked");
            }
        }
    }
}

pub struct IpcServer {
    socket_path: PathBuf,
    shutdown: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    _launch_worker: Option<LaunchWorker>,
    _night_light_worker: Option<NightLightWorker>,
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);

        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }

        if let Err(error) = fs::remove_file(&self.socket_path) {
            if error.kind() != io::ErrorKind::NotFound {
                tracing::warn!(
                    path = %self.socket_path.display(),
                    %error,
                    "Could not remove Vanta IPC socket"
                );
            }
        }
    }
}

fn bind_ipc_socket(socket_path: &Path) -> io::Result<UnixListener> {
    match fs::symlink_metadata(socket_path) {
        Ok(metadata) => {
            if !metadata.file_type().is_socket() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!(
                        "IPC path exists but is not a Unix socket: {}",
                        socket_path.display()
                    ),
                ));
            }

            match UnixStream::connect(socket_path) {
                Ok(_stream) => {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        format!(
                            "Another Vanta IPC server is active at {}",
                            socket_path.display()
                        ),
                    ));
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                    ) =>
                {
                    match fs::remove_file(socket_path) {
                        Ok(()) => {}
                        Err(remove_error) if remove_error.kind() == io::ErrorKind::NotFound => {}
                        Err(remove_error) => return Err(remove_error),
                    }
                }
                Err(error) => return Err(error),
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    UnixListener::bind(socket_path)
}

/// Start the local IPC service and register its request channel with Calloop.
pub fn start(
    event_loop: &mut EventLoop<Vanta>,
    instance_manager: Arc<InstanceManager>,
    application_catalog: Arc<ApplicationCatalog>,
    session_lock_authorization: Arc<std::sync::Mutex<Option<(i32, u32)>>>,
) -> io::Result<IpcServer> {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "XDG_RUNTIME_DIR is not set; cannot create the Vanta IPC socket",
            )
        })?;

    let socket_path = runtime_dir.join("vanta-ipc.sock");
    let listener = bind_ipc_socket(&socket_path)?;

    fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;

    let (sender, receiver) = channel::channel::<IpcEvent>();
    let _session_lock_authorization = session_lock_authorization;

    let launch_worker = LaunchWorker::start(instance_manager, application_catalog, sender.clone())?;
    let launch_sender = launch_worker.sender.clone();

    // GNOME Settings Daemon owns color management in GNOME sessions.
    // Never fall back to compositor DRM gamma in this session.
    let night_light_worker = if is_gnome_session() {
        Some(NightLightWorker::start(sender.clone())?)
    } else {
        None
    };
    let night_light_sender = night_light_worker
        .as_ref()
        .map(|worker| worker.sender.clone());

    event_loop
        .handle()
        .insert_source(receiver, move |event, _, state| {
            if let Event::Msg(event) = event {
                match event {
                    IpcEvent::Request(message) => {
                        if let Action::LaunchApplication { application_id } =
                            &message.request.action
                        {
                            let request_id = message.request.request_id;
                            let job = LaunchJob {
                                application_id: application_id.clone(),
                                request_id,
                                reply: message.reply.clone(),
                            };

                            if let Err(error) = launch_sender.send(LaunchCommand::Launch(job)) {
                                if let LaunchCommand::Launch(job) = error.0 {
                                    let response = error_response(
                                        job.request_id,
                                        RequestStatus::Failed,
                                        "Application launch worker is unavailable".to_owned(),
                                    );
                                    let _ = job.reply.send(response);
                                }
                            }
                        } else if matches!(
                            message.request.action,
                            Action::GetNightLightState
                                | Action::SetNightLight { .. }
                                | Action::GetLocationState
                                | Action::SetLocation { .. }
                        ) {
                            if let Some(night_light_sender) = night_light_sender.as_ref() {
                                eprintln!(
                                    "vanta-comp: routing GNOME settings request={}",
                                    message.request.request_id
                                );

                                let job = NightLightJob {
                                    request: message.request,
                                    reply: message.reply.clone(),
                                };

                                if let Err(error) =
                                    night_light_sender.send(NightLightCommand::Execute(job))
                                {
                                    if let NightLightCommand::Execute(job) = error.0 {
                                        let response = error_response(
                                            job.request.request_id,
                                            RequestStatus::Failed,
                                            "GNOME settings worker is unavailable".to_owned(),
                                        );
                                        let _ = job.reply.send(response);
                                    }
                                }
                            } else {
                                let response = state.dispatch_ipc_request(
                                    message.request,
                                    message.peer_credentials,
                                );

                                if let Some(sender) = state.native_redraw_sender.as_ref() {
                                    let _ = sender.send(());
                                }

                                let _ = message.reply.send(response);
                            }
                        } else {
                            let response = state
                                .dispatch_ipc_request(message.request, message.peer_credentials);

                            if let Some(sender) = state.native_redraw_sender.as_ref() {
                                let _ = sender.send(());
                            }

                            let _ = message.reply.send(response);
                        }
                    }

                    IpcEvent::LaunchCompleted { reply, response }
                    | IpcEvent::NightLightCompleted { reply, response } => {
                        if let Some(sender) = state.native_redraw_sender.as_ref() {
                            let _ = sender.send(());
                        }
                        let _ = reply.send(response);
                    }
                }
            }
        })
        .map_err(|error| {
            io::Error::other(format!("Could not register IPC event source: {error}"))
        })?;

    let shutdown = Arc::new(AtomicBool::new(false));
    let worker_shutdown = Arc::clone(&shutdown);

    let worker = thread::Builder::new()
        .name("vanta-ipc".to_owned())
        .spawn(move || {
            while !worker_shutdown.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => handle_client(stream, &sender),
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => {
                        tracing::error!(%error, "Vanta IPC listener failed");
                        break;
                    }
                }
            }
        })?;

    tracing::info!(path = %socket_path.display(), "Vanta IPC service started");

    Ok(IpcServer {
        socket_path,
        shutdown,
        worker: Some(worker),
        _launch_worker: Some(launch_worker),
        _night_light_worker: night_light_worker,
    })
}

fn unix_peer_credentials(stream: &UnixStream) -> Option<(i32, u32)> {
    let mut credentials = MaybeUninit::<libc::ucred>::zeroed();
    let mut length = size_of::<libc::ucred>() as libc::socklen_t;

    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            credentials.as_mut_ptr().cast(),
            &mut length,
        )
    };

    if result != 0 || length as usize != size_of::<libc::ucred>() {
        return None;
    }

    let credentials = unsafe { credentials.assume_init() };
    Some((credentials.pid, credentials.uid))
}

fn handle_client(stream: UnixStream, sender: &channel::Sender<IpcEvent>) {
    let peer_credentials = unix_peer_credentials(&stream);
    let _ = stream.set_read_timeout(Some(CLIENT_READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_READ_TIMEOUT));

    let mut reader = io::BufReader::new(stream);
    let mut frame = Vec::with_capacity(1024);

    let read_result = {
        let mut limited = reader.by_ref().take((MAX_FRAME_SIZE + 1) as u64);
        limited.read_until(b'\n', &mut frame)
    };

    match read_result {
        Ok(0) => return,
        Ok(size) if size <= MAX_FRAME_SIZE && frame.last() == Some(&b'\n') => {}
        Ok(_) => {
            tracing::warn!("Rejected oversized or unterminated IPC frame");
            return;
        }
        Err(error) => {
            tracing::debug!(%error, "Could not read IPC request");
            return;
        }
    }

    frame.pop();

    if frame.last() == Some(&b'\r') {
        frame.pop();
    }

    let request: Request = match serde_json::from_slice(&frame) {
        Ok(request) => request,
        Err(error) => {
            tracing::debug!(%error, "Rejected malformed IPC JSON");
            return;
        }
    };

    if let Err(error) = request.validate() {
        if request.request_id == 0 {
            tracing::warn!("Rejected IPC request with zero request ID");
            return;
        }

        let response = Response {
            protocol_version: PROTOCOL_VERSION,
            request_id: request.request_id,
            status: RequestStatus::Rejected,
            result: Some(ActionResult::Err {
                message: format!("Invalid IPC request: {error:?}"),
            }),
        };

        let _ = write_response(reader.into_inner(), response);
        return;
    }

    let (reply_tx, reply_rx) = mpsc::sync_channel(1);

    if sender
        .send(IpcEvent::Request(IpcMessage {
            request,
            reply: reply_tx,
            peer_credentials,
        }))
        .is_err()
    {
        tracing::warn!("IPC request channel is closed");
        return;
    }

    match reply_rx.recv_timeout(RESPONSE_TIMEOUT) {
        Ok(response) => {
            if let Err(error) = write_response(reader.into_inner(), response) {
                tracing::debug!(%error, "Could not write IPC response");
            }
        }
        Err(error) => {
            tracing::warn!(%error, "Timed out waiting for compositor IPC response");
        }
    }
}

fn error_response(request_id: u64, status: RequestStatus, message: String) -> Response {
    Response {
        protocol_version: PROTOCOL_VERSION,
        request_id,
        status,
        result: Some(ActionResult::Err { message }),
    }
}

fn execute_launch(
    request_id: u64,
    application_id: &str,
    catalog: &ApplicationCatalog,
    manager: &InstanceManager,
) -> Response {
    let application = match catalog.find(application_id) {
        Some(application) => application,
        None => {
            return error_response(
                request_id,
                RequestStatus::Rejected,
                format!("Application not found in catalog: {application_id}"),
            );
        }
    };

    let input = LaunchInput {
        files: Vec::new(),
        uris: Vec::new(),
    };

    let plan = match prepare_process_launch(application, &input) {
        Ok(plan) => plan,
        Err(error) => {
            return error_response(
                request_id,
                RequestStatus::Failed,
                format!("Could not prepare application launch: {error}"),
            );
        }
    };

    match &plan {
        LaunchPlan::Process { .. } => match manager.launch(application_id, plan) {
            Ok(_) => Response {
                protocol_version: PROTOCOL_VERSION,
                request_id,
                status: RequestStatus::Completed,
                result: Some(ActionResult::Ok),
            },
            Err(error) => error_response(
                request_id,
                RequestStatus::Failed,
                format!("Application process launch failed: {error}"),
            ),
        },

        LaunchPlan::DbusActivate { .. } | LaunchPlan::DbusOpen { .. } => error_response(
            request_id,
            RequestStatus::Rejected,
            "D-Bus activation is not yet handled by the compositor launch worker".to_owned(),
        ),

        LaunchPlan::Terminal { .. } => error_response(
            request_id,
            RequestStatus::Rejected,
            "Terminal applications must be launched through Vanta Terminal".to_owned(),
        ),
    }
}

fn write_response(mut stream: UnixStream, response: Response) -> io::Result<()> {
    response
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("{error:?}")))?;

    let encoded = serde_json::to_vec(&response)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

    if encoded.len() + 1 > MAX_FRAME_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "IPC response exceeds the maximum frame size",
        ));
    }

    stream.write_all(&encoded)?;
    stream.write_all(b"\n")?;
    stream.flush()
}
