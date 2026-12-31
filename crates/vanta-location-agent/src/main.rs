use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use vanta_ipc::{Action, ActionResult, Request, RequestStatus, Response, PROTOCOL_VERSION};
use vanta_permissions::PermissionStore;
use zbus::{fdo::DBusProxy, interface, message::Header, Connection};

const AGENT_ID: &str = "org.vanta.LocationAgent";
const AGENT_PATH: &str = "/org/freedesktop/GeoClue2/Agent";
const GEOCLUE_NAME: &str = "org.freedesktop.GeoClue2";
const MANAGER_PATH: &str = "/org/freedesktop/GeoClue2/Manager";
const GEOCLUE_UID: u32 = 976;
const GEOCLUE_EXECUTABLE: &str = "/usr/libexec/geoclue";

const MAX_FRAME_SIZE: usize = 8 * 1024;
static NEXT_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

fn resolve_application(
    pid: u32,
    uid: u32,
    start_time_ticks: u64,
) -> Result<String, Box<dyn std::error::Error>> {
    let request_id = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
    if request_id == 0 || request_id == u64::MAX {
        return Err("location-agent IPC request ID exhausted".into());
    }

    let request = Request {
        protocol_version: PROTOCOL_VERSION,
        request_id,
        client_id: "vanta-location-agent".to_owned(),
        action: Action::ResolveApplicationForProcess {
            pid,
            uid,
            start_time_ticks,
        },
    };
    request.validate().map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("invalid IPC request: {error:?}"),
        )
    })?;

    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    let socket_path = std::path::PathBuf::from(runtime_dir).join("vanta-ipc.sock");

    let mut stream = UnixStream::connect(socket_path)?;
    stream.set_read_timeout(Some(Duration::from_secs(6)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;

    let payload = serde_json::to_vec(&request)?;
    if payload.len() >= MAX_FRAME_SIZE {
        return Err("location-agent IPC request exceeds frame limit".into());
    }

    stream.write_all(&payload)?;
    stream.write_all(b"\n")?;

    let mut response_bytes = Vec::new();
    let mut byte = [0_u8; 1];

    loop {
        if response_bytes.len() >= MAX_FRAME_SIZE {
            return Err("location-agent IPC response exceeds frame limit".into());
        }

        stream.read_exact(&mut byte)?;
        if byte[0] == b'\n' {
            break;
        }
        response_bytes.push(byte[0]);
    }

    let response: Response = serde_json::from_slice(&response_bytes)?;
    response.validate().map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("invalid IPC response: {error:?}"),
        )
    })?;

    if response.request_id != request_id {
        return Err("location-agent IPC response ID mismatch".into());
    }

    match (response.status, response.result) {
        (RequestStatus::Completed, Some(ActionResult::ResolvedApplication { application_id })) => {
            Ok(application_id)
        }
        _ => Err("compositor rejected application process resolution".into()),
    }
}

struct LocationAgent {
    connection: Connection,
    permissions: PermissionStore,
}

fn verify_application_process(
    pid: u32,
    uid: u32,
    expected_start_time: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    if pid == 0 || expected_start_time == 0 {
        return Err("invalid application process identity".into());
    }

    let process_dir = format!("/proc/{pid}");
    let stat = std::fs::read_to_string(format!("{process_dir}/stat"))?;
    let close_paren = stat.rfind(')').ok_or("invalid process stat")?;
    let start_time = stat[close_paren + 1..]
        .split_whitespace()
        .nth(19)
        .ok_or("process start time is missing")?
        .parse::<u64>()?;

    let status = std::fs::read_to_string(format!("{process_dir}/status"))?;
    let effective_uid = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .and_then(|line| line.split_whitespace().nth(1))
        .ok_or("process effective UID is missing")?
        .parse::<u32>()?;

    if start_time != expected_start_time || effective_uid != uid {
        return Err("application process identity mismatch".into());
    }

    Ok(())
}

async fn authenticate_geoclue_caller(
    connection: &Connection,
    header: &Header<'_>,
) -> Result<u32, Box<dyn std::error::Error>> {
    let sender = header.sender().ok_or("D-Bus method has no sender")?;

    let sender_name = zbus::names::BusName::try_from(sender.as_str())?;
    let dbus = DBusProxy::new(connection).await?;

    let owner = dbus
        .get_name_owner(zbus::names::BusName::try_from(GEOCLUE_NAME)?)
        .await?;

    if owner.as_str() != sender.as_str() {
        return Err("method sender does not own the GeoClue service name".into());
    }

    let pid = dbus
        .get_connection_unix_process_id(sender_name.clone())
        .await?;
    let uid = dbus.get_connection_unix_user(sender_name).await?;

    if uid != GEOCLUE_UID {
        return Err("GeoClue caller UID mismatch".into());
    }

    let executable = std::fs::canonicalize(format!("/proc/{pid}/exe"))?;
    let expected = std::fs::canonicalize(GEOCLUE_EXECUTABLE)?;

    if executable != expected {
        return Err("GeoClue caller executable mismatch".into());
    }

    Ok(pid)
}

#[interface(name = "org.freedesktop.GeoClue2.Agent")]
impl LocationAgent {
    async fn authorize_app(
        &self,
        _desktop_id: &str,
        _req_accuracy_level: u32,
        #[zbus(header)] _header: Header<'_>,
    ) -> (bool, u32) {
        if let Err(error) = authenticate_geoclue_caller(&self.connection, &_header).await {
            eprintln!("vanta-location-agent: rejected legacy authorization caller: {error}");
        }

        (false, 0)
    }

    async fn authorize_app_with_process_identity(
        &self,
        desktop_id: &str,
        req_accuracy_level: u32,
        pid: u32,
        uid: u32,
        start_time_ticks: u64,
        #[zbus(header)] header: Header<'_>,
    ) -> (bool, u32) {
        let caller_pid = match authenticate_geoclue_caller(&self.connection, &header).await {
            Ok(pid) => pid,
            Err(error) => {
                eprintln!("vanta-location-agent: rejected GeoClue caller: {error}");
                return (false, 0);
            }
        };

        if let Err(error) = verify_application_process(pid, uid, start_time_ticks) {
            eprintln!(
                "vanta-location-agent: rejected application process from GeoClue PID {caller_pid}: {error}"
            );
            return (false, 0);
        }

        let application_id = match resolve_application(pid, uid, start_time_ticks) {
            Ok(application_id) => application_id,
            Err(error) => {
                eprintln!("vanta-location-agent: compositor process resolution failed: {error}");
                return (false, 0);
            }
        };

        if application_id != desktop_id {
            eprintln!(
                "vanta-location-agent: desktop ID mismatch (GeoClue: {desktop_id}, compositor: {application_id})"
            );
            return (false, 0);
        }

        match self
            .permissions
            .authorize(&application_id, req_accuracy_level)
        {
            Ok(Some(level)) => (true, level.as_raw()),
            Ok(None) => (false, 0),
            Err(error) => {
                eprintln!(
                    "vanta-location-agent: permission lookup failed for {application_id}: {error}"
                );
                (false, 0)
            }
        }
    }

    #[zbus(property)]
    fn max_accuracy_level(&self) -> u32 {
        5
    }
}

fn wait_for_compositor_authorization() -> std::io::Result<()> {
    use std::io::Read;

    let mut authorization = [0_u8; 1];
    std::io::stdin().read_exact(&mut authorization)?;

    if authorization[0] != 1 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "compositor did not authorize location-agent startup",
        ));
    }

    Ok(())
}

async fn run_agent() -> Result<(), Box<dyn std::error::Error>> {
    let permissions = PermissionStore::open_default()?;
    let connection = Connection::system().await?;

    connection
        .object_server()
        .at(
            AGENT_PATH,
            LocationAgent {
                connection: connection.clone(),
                permissions,
            },
        )
        .await?;

    let dbus = DBusProxy::new(&connection).await?;
    let geoclue_name = zbus::names::BusName::try_from(GEOCLUE_NAME)?;
    let geoclue_owner = dbus.get_name_owner(geoclue_name).await?;

    let manager: zbus::Proxy<'_> = zbus::Proxy::new(
        &connection,
        GEOCLUE_NAME,
        MANAGER_PATH,
        "org.freedesktop.GeoClue2.Manager",
    )
    .await?;

    manager.call_method("AddAgent", &(AGENT_ID,)).await?;

    eprintln!("vanta-location-agent: registered with GeoClue (owner {geoclue_owner})");

    std::future::pending::<()>().await;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    wait_for_compositor_authorization()?;
    zbus::block_on(run_agent())
}
