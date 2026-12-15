//! Account and graphical-session monitoring through systemd-logind.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::Duration;

use zbus::{Connection, OwnedObjectPath, Proxy};

const BUS: &str = "org.freedesktop.login1";
const ROOT: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const USER: &str = "org.freedesktop.login1.User";

#[derive(Debug, Clone)]
pub struct LogindMonitorConfig {
    pub compositor_pid: u32,
    pub expected_uid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogindSession {
    pub id: String,
    pub uid: u32,
    pub session_type: String,
    pub class: String,
    pub active: bool,
    pub state: String,
    pub can_idle: bool,
    pub idle_hint: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogindSnapshot {
    pub compositor_session: LogindSession,
    pub account_idle_hint: bool,
    pub account_state: String,
    pub sessions: Vec<LogindSession>,
    pub preparing_for_sleep: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogindEvent {
    Snapshot(LogindSnapshot),
    Degraded { reason: String },
    Restored(LogindSnapshot),
}

pub struct LogindIdlePublisher {
    config: LogindMonitorConfig,
}

/// Event receiver whose drop signals the background monitor to stop.
pub struct LogindEventReceiver {
    receiver: std::sync::mpsc::Receiver<LogindEvent>,
    shutdown: Arc<AtomicBool>,
}

impl LogindEventReceiver {
    pub fn recv(&self) -> Result<LogindEvent, std::sync::mpsc::RecvError> {
        self.receiver.recv()
    }

    pub fn try_recv(&self) -> Result<LogindEvent, std::sync::mpsc::TryRecvError> {
        self.receiver.try_recv()
    }

    pub fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> Result<LogindEvent, std::sync::mpsc::RecvTimeoutError> {
        self.receiver.recv_timeout(timeout)
    }
}

impl Drop for LogindEventReceiver {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
    }
}

impl LogindIdlePublisher {
    pub fn new(config: LogindMonitorConfig) -> Self {
        Self { config }
    }

    /// Publish only when explicitly called by the activity owner.
    pub fn publish_idle_hint(&self, idle: bool) -> Result<(), String> {
        zbus::block_on(async {
            let connection = Connection::system()
                .await
                .map_err(|error| format!("Logind publisher D-Bus connection: {error}"))?;
            let path = resolve_compositor_session(&connection, &self.config).await?;
            let proxy = Proxy::new(&connection, BUS, path.as_str(), SESSION)
                .await
                .map_err(|error| format!("Logind session proxy: {error}"))?;
            proxy
                .call::<_, _, ()>("SetIdleHint", &(idle,))
                .await
                .map_err(|error| format!("Logind SetIdleHint: {error}"))
        })
    }
}

/// Start a monitor with its own system-bus connection and reconnect loop.
pub fn spawn_logind_monitor(config: LogindMonitorConfig) -> Result<LogindEventReceiver, String> {
    if config.compositor_pid == 0 {
        return Err("Compositor PID must be nonzero".into());
    }

    let (sender, receiver) = std::sync::mpsc::channel();
    let shutdown = Arc::new(AtomicBool::new(false));
    let thread_shutdown = Arc::clone(&shutdown);

    thread::Builder::new()
        .name("vanta-logind-monitor".into())
        .spawn(move || {
            let mut retry_delay = Duration::from_secs(1);
            let mut recovering = false;

            while !thread_shutdown.load(Ordering::Acquire) {
                let result = zbus::block_on(async {
                    let connection = Connection::system()
                        .await
                        .map_err(|error| format!("Logind D-Bus connection: {error}"))?;
                    run_monitor(&connection, &config, &sender, recovering, &thread_shutdown).await
                });

                if thread_shutdown.load(Ordering::Acquire) {
                    break;
                }

                let reason = match result {
                    Ok(()) => "Logind monitor stopped unexpectedly".to_owned(),
                    Err(error) => format!("Logind monitor disconnected: {error}"),
                };
                if sender.send(LogindEvent::Degraded { reason }).is_err() {
                    break;
                }

                recovering = true;
                let wait_started = std::time::Instant::now();
                while wait_started.elapsed() < retry_delay
                    && !thread_shutdown.load(Ordering::Acquire)
                {
                    thread::sleep(Duration::from_millis(100));
                }
                retry_delay = (retry_delay * 2).min(Duration::from_secs(30));
            }
        })
        .map_err(|error| format!("Could not start logind monitor thread: {error}"))?;

    Ok(LogindEventReceiver { receiver, shutdown })
}

async fn run_monitor(
    connection: &Connection,
    config: &LogindMonitorConfig,
    output: &std::sync::mpsc::Sender<LogindEvent>,
    recovering: bool,
    shutdown: &AtomicBool,
) -> Result<(), String> {
    let mut previous: Option<LogindSnapshot> = None;
    loop {
        if shutdown.load(Ordering::Acquire) {
            return Ok(());
        }

        let snapshot = read_snapshot(connection, config).await?;
        // Emit every successful poll as a heartbeat so consumers can track
        // the last trustworthy observation even when state is unchanged.
        let event = if previous.is_none() && recovering {
            LogindEvent::Restored(snapshot.clone())
        } else {
            LogindEvent::Snapshot(snapshot.clone())
        };
        output
            .send(event)
            .map_err(|_| "Logind monitor receiver was dropped".to_owned())?;
        previous = Some(snapshot);
        futures_timer::Delay::new(Duration::from_secs(1)).await;
        if shutdown.load(Ordering::Acquire) {
            return Ok(());
        }
    }
}

async fn read_snapshot(
    connection: &Connection,
    config: &LogindMonitorConfig,
) -> Result<LogindSnapshot, String> {
    let compositor_path = resolve_compositor_session(connection, config).await?;
    let compositor_session = read_session(connection, &compositor_path).await?;

    let session_proxy = Proxy::new(connection, BUS, compositor_path.as_str(), SESSION)
        .await
        .map_err(|error| format!("Logind compositor session proxy: {error}"))?;
    let (_uid, user_path): (u32, OwnedObjectPath) = property(&session_proxy, "User").await?;

    let user_proxy = Proxy::new(connection, BUS, user_path.as_str(), USER)
        .await
        .map_err(|error| format!("Logind user proxy: {error}"))?;
    let account_idle_hint: bool = property(&user_proxy, "IdleHint").await?;
    let account_state: String = property(&user_proxy, "State").await?;
    let session_paths: Vec<(String, OwnedObjectPath)> = property(&user_proxy, "Sessions").await?;

    let mut sessions = Vec::with_capacity(session_paths.len());
    for (_, path) in session_paths {
        sessions.push(read_session(connection, &path).await?);
    }
    sessions.sort_by(|left, right| left.id.cmp(&right.id));

    let manager = Proxy::new(connection, BUS, ROOT, MANAGER)
        .await
        .map_err(|error| format!("Logind manager proxy: {error}"))?;
    let preparing_for_sleep: bool = property(&manager, "PreparingForSleep").await?;

    Ok(LogindSnapshot {
        compositor_session,
        account_idle_hint,
        account_state,
        sessions,
        preparing_for_sleep,
    })
}

async fn resolve_compositor_session(
    connection: &Connection,
    config: &LogindMonitorConfig,
) -> Result<OwnedObjectPath, String> {
    let manager = Proxy::new(connection, BUS, ROOT, MANAGER)
        .await
        .map_err(|error| format!("Logind manager proxy: {error}"))?;
    let path: OwnedObjectPath = manager
        .call("GetSessionByPID", &(config.compositor_pid,))
        .await
        .map_err(|error| format!("Logind GetSessionByPID: {error}"))?;

    let proxy = Proxy::new(connection, BUS, path.as_str(), SESSION)
        .await
        .map_err(|error| format!("Logind session proxy: {error}"))?;
    let (uid, _user_path): (u32, OwnedObjectPath) = property(&proxy, "User").await?;
    let class: String = property(&proxy, "Class").await?;
    let session_type: String = property(&proxy, "Type").await?;
    let can_idle: bool = property(&proxy, "CanIdle").await?;

    if uid != config.expected_uid {
        return Err(format!(
            "Session UID {uid} does not match expected UID {}",
            config.expected_uid
        ));
    }
    if class != "user" {
        return Err(format!("Session class must be 'user', got '{class}'"));
    }
    if session_type != "wayland" && session_type != "x11" {
        return Err(format!(
            "Unsupported graphical session type '{session_type}'"
        ));
    }
    if !can_idle {
        return Err("Compositor session does not support idle hints".into());
    }
    Ok(path)
}

async fn read_session(
    connection: &Connection,
    path: &OwnedObjectPath,
) -> Result<LogindSession, String> {
    let proxy = Proxy::new(connection, BUS, path.as_str(), SESSION)
        .await
        .map_err(|error| format!("Logind session proxy {}: {error}", path.as_str()))?;
    let (uid, _user_path): (u32, OwnedObjectPath) = property(&proxy, "User").await?;

    Ok(LogindSession {
        id: property(&proxy, "Id").await?,
        uid,
        session_type: property(&proxy, "Type").await?,
        class: property(&proxy, "Class").await?,
        active: property(&proxy, "Active").await?,
        state: property(&proxy, "State").await?,
        can_idle: property(&proxy, "CanIdle").await?,
        idle_hint: property(&proxy, "IdleHint").await?,
    })
}

async fn property<T>(proxy: &Proxy<'_>, name: &str) -> Result<T, String>
where
    T: serde::de::DeserializeOwned + zbus::zvariant::Type,
{
    proxy
        .get_property(name)
        .await
        .map_err(|error| format!("Logind property {name}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_rejects_zero_compositor_pid() {
        let result = spawn_logind_monitor(LogindMonitorConfig {
            compositor_pid: 0,
            expected_uid: 1000,
        });

        assert!(matches!(
            result,
            Err(message) if message == "Compositor PID must be nonzero"
        ));
    }
}
