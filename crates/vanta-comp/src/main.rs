#![allow(irrefutable_let_patterns)]

mod handlers;

mod backend;
mod grabs;
mod input;
mod ipc;
mod layout;
mod layout_engine;
mod motion;
mod motion_render;
mod native;
mod scene;
mod state;
mod winit;

use calloop::{
    signals::{Signal, Signals},
    EventLoop,
};
use smithay::reexports::wayland_server::Display;
pub use state::Vanta;
use std::os::unix::process::CommandExt;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use vanta_app_platform::{instance::InstanceManager, ApplicationCatalog};

/// Block shutdown signals before creating any worker threads or child processes.
/// Newly created threads inherit this mask.
fn block_shutdown_signals() -> std::io::Result<()> {
    unsafe {
        let mut signals: libc::sigset_t = std::mem::zeroed();

        if libc::sigemptyset(&mut signals) == -1 {
            return Err(std::io::Error::last_os_error());
        }
        if libc::sigaddset(&mut signals, libc::SIGINT) == -1 {
            return Err(std::io::Error::last_os_error());
        }
        if libc::sigaddset(&mut signals, libc::SIGTERM) == -1 {
            return Err(std::io::Error::last_os_error());
        }

        let result = libc::pthread_sigmask(libc::SIG_BLOCK, &signals, std::ptr::null_mut());

        if result != 0 {
            return Err(std::io::Error::from_raw_os_error(result));
        }
    }

    Ok(())
}

/// Give a supervised child its own process group and restore normal
/// SIGINT/SIGTERM delivery before its executable starts.
fn configure_child_command(command: &mut std::process::Command) {
    command.process_group(0);

    unsafe {
        command.pre_exec(|| {
            let mut signals: libc::sigset_t = std::mem::zeroed();

            if libc::sigemptyset(&mut signals) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::sigaddset(&mut signals, libc::SIGINT) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::sigaddset(&mut signals, libc::SIGTERM) == -1 {
                return Err(std::io::Error::last_os_error());
            }

            let result = libc::pthread_sigmask(libc::SIG_UNBLOCK, &signals, std::ptr::null_mut());

            if result != 0 {
                return Err(std::io::Error::from_raw_os_error(result));
            }

            Ok(())
        });
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    block_shutdown_signals()?;
    init_logging();

    let backend = backend::BackendKind::from_env_and_args()
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;

    let mut event_loop: EventLoop<Vanta> = EventLoop::try_new()?;

    let display: Display<Vanta> = Display::new()?;

    let instance_manager = Arc::new(InstanceManager::new()?);
    let application_catalog = Arc::new(ApplicationCatalog::discover()?);

    let startup_started = std::time::Instant::now();
    let mut state = Vanta::new(
        &mut event_loop,
        display,
        instance_manager,
        application_catalog,
    );
    // Application children must connect to this compositor, not the host desktop.
    state.instance_manager.set_child_environment(vec![(
        std::ffi::OsString::from("WAYLAND_DISPLAY"),
        state.socket_name.clone(),
    )]);

    let compositor_init_ms = startup_started.elapsed().as_secs_f64() * 1000.0;
    eprintln!("VANTA_TIMING compositor_init_ms={compositor_init_ms:.3}");
    tracing::info!(compositor_init_ms, "Vanta compositor initialized");

    let backend_started = std::time::Instant::now();

    // Start the local control socket before entering the compositor loop.
    let _ipc_server = ipc::start(
        &mut event_loop,
        Arc::clone(&state.instance_manager),
        Arc::clone(&state.application_catalog),
        Arc::clone(&state.session_lock_authorization),
    )?;

    // Initialize the selected backend. Keep the native session alive for the
    // entire compositor lifetime.
    let _native_session = match backend {
        backend::BackendKind::Winit => {
            crate::winit::init_winit(&mut event_loop, &mut state)?;
            None
        }
        backend::BackendKind::Native => {
            let session = crate::native::init_native(&mut event_loop, &mut state)?;

            Some(session)
        }
    };

    // Start session processes after the Wayland backend is ready.
    // Nested development must not compete with GNOME for the standard
    // freedesktop notification service name.
    unsafe { std::env::set_var("WAYLAND_DISPLAY", &state.socket_name) };

    let notification_bus_name = std::env::var("VANTA_NOTIFICATIONS_BUS_NAME")
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| {
            match backend {
                backend::BackendKind::Winit => "org.sorabbyngo.Vanta.Notifications",
                backend::BackendKind::Native => "org.freedesktop.Notifications",
            }
            .to_owned()
        });

    unsafe {
        std::env::set_var("VANTA_NOTIFICATIONS_BUS_NAME", &notification_bus_name);
    }

    eprintln!("vanta-comp: notification bus name: {notification_bus_name}");

    let mut children = ChildProcesses {
        controls: spawn_controls_service()?,
        notifications: Some(spawn_notifications_service()?),
        shell: None,
        location_agent: None,
        spatial: None,
    };

    children.shell = spawn_shell(Arc::clone(&state.session_lock_authorization));
    children.location_agent = spawn_location_agent(Arc::clone(&state.location_agent_authorization));
    children.spatial = spawn_spatial(&state.socket_name);

    // Install signal handling after spawning children so they retain their
    // normal signal behavior.
    let _signal_source = event_loop.handle().insert_source(
        Signals::new(&[Signal::SIGINT, Signal::SIGTERM])?,
        |event, _, state| {
            tracing::info!(signal = ?event.signal(), "Vanta shutdown signal received");
            state.loop_signal.stop();
        },
    )?;

    let backend_setup_ms = backend_started.elapsed().as_secs_f64() * 1000.0;
    tracing::info!(backend_setup_ms, "Vanta backend and shell setup completed");

    let shell_authorization = Arc::clone(&state.session_lock_authorization);
    let location_agent_authorization = Arc::clone(&state.location_agent_authorization);
    let mut shell_monitor_error_reported = false;
    let mut location_agent_monitor_error_reported = false;

    if let Err(error) = event_loop.run(Some(Duration::from_millis(250)), &mut state, |state| {
        let shell_status = children.shell.as_mut().map(|child| child.try_wait());
        let location_agent_status = children
            .location_agent
            .as_mut()
            .map(|child| child.try_wait());

        match location_agent_status {
            Some(Ok(Some(status))) => {
                children.location_agent = None;

                if let Ok(mut trusted) = location_agent_authorization.lock() {
                    *trusted = None;
                }

                eprintln!(
                    "vanta-comp: trusted vanta-location-agent exited: {status}; location authorization disabled"
                );
            }
            Some(Err(error)) => {
                if !location_agent_monitor_error_reported {
                    if let Ok(mut trusted) = location_agent_authorization.lock() {
                        *trusted = None;
                    }

                    eprintln!(
                        "vanta-comp: failed to monitor vanta-location-agent: {error}; location authorization disabled"
                    );
                    location_agent_monitor_error_reported = true;
                }
            }
            Some(Ok(None)) | None => {}
        }

        match shell_status {
            Some(Ok(Some(status))) => {
                children.shell = None;

                if let Ok(mut trusted) = shell_authorization.lock() {
                    *trusted = None;
                } else {
                    state.fail_closed_session_lock();
                    eprintln!("vanta-comp: shell authorization mutex poisoned");
                }

                if state.session_lock_controller.phase()
                    != handlers::session_lock::SessionLockPhase::Unlocked
                {
                    state.fail_closed_session_lock();
                }

                eprintln!("vanta-comp: trusted vanta-shell exited: {status}");
            }
            Some(Err(error)) => {
                if !shell_monitor_error_reported {
                    if let Ok(mut trusted) = shell_authorization.lock() {
                        *trusted = None;
                    } else {
                        state.fail_closed_session_lock();
                    }

                    state.fail_closed_session_lock();
                    eprintln!("vanta-comp: failed to monitor vanta-shell: {error}");
                    shell_monitor_error_reported = true;
                }
            }
            Some(Ok(None)) | None => {}
        }
    }) {
        eprintln!("[VANTA-EVENT-LOOP-ERROR] {error:?}");
        drop(children);
        drop(_ipc_server);
        return Err(error.into());
    }

    eprintln!("[VANTA-SHUTDOWN] event_loop.run returned normally");
    drop(children);
    drop(_ipc_server);
    eprintln!("[VANTA-SHUTDOWN] IPC server stopped");
    Ok(())
}

fn init_logging() {
    if let Ok(env_filter) = tracing_subscriber::EnvFilter::try_from_default_env() {
        tracing_subscriber::fmt().with_env_filter(env_filter).init();
    } else {
        tracing_subscriber::fmt().init();
    }
}

struct ChildProcesses {
    controls: Option<std::process::Child>,
    notifications: Option<std::process::Child>,
    shell: Option<std::process::Child>,
    location_agent: Option<std::process::Child>,
    spatial: Option<std::process::Child>,
}

impl Drop for ChildProcesses {
    fn drop(&mut self) {
        stop_child(&mut self.shell, "vanta-shell");
        stop_child(&mut self.location_agent, "vanta-location-agent");
        stop_child(&mut self.spatial, "Vanta Spatial");
        stop_child(&mut self.notifications, "vanta-notifications");
        stop_child(&mut self.controls, "vanta-controls-service");
    }
}

fn stop_child(child: &mut Option<std::process::Child>, name: &str) {
    let Some(mut child) = child.take() else {
        return;
    };

    let process_group = child.id() as libc::pid_t;

    // Signal the complete child process group, not only its leader.
    let result = unsafe { libc::kill(-process_group, libc::SIGTERM) };

    if result != 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            eprintln!("vanta-comp: failed to send SIGTERM to {name}: {error}");
        }
    }

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut leader_reaped = false;

    loop {
        if !leader_reaped {
            match child.try_wait() {
                Ok(Some(status)) => {
                    eprintln!("vanta-comp: {name} leader stopped ({status})");
                    leader_reaped = true;
                }
                Ok(None) => {}
                Err(error) => {
                    eprintln!("vanta-comp: failed waiting for {name}: {error}");
                    break;
                }
            }
        }

        // The leader may exit before its descendants. Wait for the group too.
        let group_exists = unsafe {
            if libc::kill(-process_group, 0) == 0 {
                true
            } else {
                std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
            }
        };

        if leader_reaped && !group_exists {
            return;
        }

        if std::time::Instant::now() >= deadline {
            eprintln!("vanta-comp: {name} process group did not stop within 2s; forcing exit");
            break;
        }

        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    unsafe {
        if libc::kill(-process_group, libc::SIGKILL) != 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                eprintln!("vanta-comp: failed to force-stop {name} process group: {error}");
            }
        }
    }

    if !leader_reaped {
        if let Err(error) = child.wait() {
            eprintln!("vanta-comp: failed to reap {name}: {error}");
        }
    }
}

fn spawn_controls_service() -> std::io::Result<Option<std::process::Child>> {
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        let socket_path = std::path::PathBuf::from(runtime_dir).join("vanta-controls.sock");

        match std::os::unix::net::UnixStream::connect(&socket_path) {
            Ok(stream) => {
                drop(stream);
                eprintln!(
                    "vanta-comp: reusing existing controls service at {}",
                    socket_path.display()
                );
                return Ok(None);
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                ) => {}
            Err(error) => return Err(error),
        }
    }

    let service_path = std::env::current_exe()?
        .parent()
        .map(|dir| dir.join("vanta-controls-service"))
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "cannot determine controls service executable path",
            )
        })?;

    if !service_path.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!(
                "controls service executable not found at {}; build with cargo build -p vanta-controls-service",
                service_path.display()
            ),
        ));
    }

    let mut command = std::process::Command::new(&service_path);
    configure_child_command(&mut command);
    let child = command.spawn()?;
    eprintln!(
        "vanta-comp: started vanta-controls-service (pid {})",
        child.id()
    );
    Ok(Some(child))
}

fn spawn_notifications_service() -> std::io::Result<std::process::Child> {
    let service_path = std::env::current_exe()?
        .parent()
        .map(|dir| dir.join("vanta-notifications"))
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "cannot determine notifications service executable path",
            )
        })?;

    if !service_path.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!(
                "notifications service executable not found at {}; build with cargo build -p vanta-notifications",
                service_path.display()
            ),
        ));
    }

    let mut command = std::process::Command::new(&service_path);
    configure_child_command(&mut command);
    let child = command.spawn()?;
    eprintln!(
        "vanta-comp: started vanta-notifications (pid {})",
        child.id()
    );
    Ok(child)
}

fn spawn_shell(authorization: Arc<Mutex<Option<(i32, u32)>>>) -> Option<std::process::Child> {
    let shell_path = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|dir| dir.join("vanta-shell")));

    let Some(shell_path) = shell_path else {
        eprintln!("vanta-comp: cannot determine the shell executable path");
        return None;
    };

    if !shell_path.is_file() {
        eprintln!(
            "vanta-comp: shell executable not found at {}; build with cargo build -p vanta-shell",
            shell_path.display()
        );
        return None;
    }

    let mut command = std::process::Command::new(&shell_path);
    configure_child_command(&mut command);
    command.stdin(std::process::Stdio::piped());

    match command.spawn() {
        Ok(mut child) => {
            let pid = child.id();
            let uid = unsafe { libc::geteuid() };
            let Ok(pid) = i32::try_from(pid) else {
                eprintln!("vanta-comp: shell PID is out of range");
                let _ = child.kill();
                let _ = child.wait();
                return None;
            };
            match authorization.lock() {
                Ok(mut trusted) => *trusted = Some((pid, uid)),
                Err(_) => {
                    eprintln!("vanta-comp: shell authorization state is poisoned");
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
            let Some(mut startup_gate) = child.stdin.take() else {
                eprintln!("vanta-comp: shell startup gate was not created");
                let _ = child.kill();
                let _ = child.wait();
                return None;
            };
            if let Err(error) = std::io::Write::write_all(&mut startup_gate, &[1]) {
                if let Ok(mut trusted) = authorization.lock() {
                    *trusted = None;
                }
                eprintln!("vanta-comp: failed to release shell startup gate: {error}");
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            drop(startup_gate);
            eprintln!("vanta-comp: started trusted vanta-shell (pid {pid})");
            Some(child)
        }
        Err(error) => {
            eprintln!("vanta-comp: failed to start vanta-shell: {error}");
            None
        }
    }
}

fn process_start_time_ticks(pid: i32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let end = stat.rfind(')')?;
    stat.get(end + 1..)?
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

fn spawn_location_agent(
    authorization: Arc<Mutex<Option<(i32, u32, u64)>>>,
) -> Option<std::process::Child> {
    let agent_path = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|dir| dir.join("vanta-location-agent")));

    let Some(agent_path) = agent_path else {
        eprintln!("vanta-comp: cannot determine location-agent executable path");
        return None;
    };

    if !agent_path.is_file() {
        eprintln!(
            "vanta-comp: location agent not found at {}; location authorization unavailable",
            agent_path.display()
        );
        return None;
    }

    let mut command = std::process::Command::new(&agent_path);
    configure_child_command(&mut command);
    command.stdin(std::process::Stdio::piped());

    match command.spawn() {
        Ok(mut child) => {
            let Ok(pid) = i32::try_from(child.id()) else {
                eprintln!("vanta-comp: location-agent PID is out of range");
                let _ = child.kill();
                let _ = child.wait();
                return None;
            };
            let uid = unsafe { libc::geteuid() };
            let Some(start_time_ticks) = process_start_time_ticks(pid) else {
                eprintln!("vanta-comp: cannot read location-agent process start time");
                let _ = child.kill();
                let _ = child.wait();
                return None;
            };

            match authorization.lock() {
                Ok(mut trusted) => *trusted = Some((pid, uid, start_time_ticks)),
                Err(_) => {
                    eprintln!("vanta-comp: location-agent authorization state is poisoned");
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }

            let Some(mut startup_gate) = child.stdin.take() else {
                eprintln!("vanta-comp: location-agent startup gate was not created");
                if let Ok(mut trusted) = authorization.lock() {
                    *trusted = None;
                }
                let _ = child.kill();
                let _ = child.wait();
                return None;
            };

            if let Err(error) = std::io::Write::write_all(&mut startup_gate, &[1]) {
                if let Ok(mut trusted) = authorization.lock() {
                    *trusted = None;
                }
                eprintln!("vanta-comp: failed to release location-agent startup gate: {error}");
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }

            drop(startup_gate);
            eprintln!("vanta-comp: started trusted vanta-location-agent (pid {pid})");
            Some(child)
        }
        Err(error) => {
            eprintln!("vanta-comp: failed to start vanta-location-agent: {error}");
            None
        }
    }
}

fn spawn_spatial(wayland_display: &std::ffi::OsStr) -> Option<std::process::Child> {
    if std::env::var("VANTA_SPATIAL").as_deref() != Ok("1") {
        return None;
    }

    let Some(project) = std::env::var_os("VANTA_SPATIAL_PROJECT") else {
        eprintln!("vanta-comp: VANTA_SPATIAL_PROJECT is required when spatial mode is enabled");
        return None;
    };

    let project_path = std::path::PathBuf::from(project);
    if !project_path.join("project.godot").is_file() {
        eprintln!(
            "vanta-comp: Godot project not found at {}",
            project_path.display()
        );
        return None;
    }

    let godot_bin =
        std::env::var_os("VANTA_GODOT_BIN").unwrap_or_else(|| std::ffi::OsString::from("godot"));

    let mut command = std::process::Command::new(&godot_bin);
    command
        .arg("--display-driver")
        .arg("wayland")
        .arg("--rendering-method")
        .arg("gl_compatibility")
        .arg("--rendering-driver")
        .arg("opengl3")
        .arg("--path")
        .arg(&project_path)
        .env("WAYLAND_DISPLAY", wayland_display)
        .env_remove("DISPLAY");

    configure_child_command(&mut command);

    match command.spawn() {
        Ok(child) => {
            eprintln!("vanta-comp: started Vanta Spatial (pid {})", child.id());
            Some(child)
        }
        Err(error) => {
            eprintln!("vanta-comp: failed to start Vanta Spatial: {error}");
            None
        }
    }
}

#[cfg(all(test, unix))]
mod shutdown_tests {
    use super::{configure_child_command, stop_child};
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};

    fn spawn_test_child(script: &str) -> Child {
        let mut command = Command::new("/bin/sh");
        command.arg("-c").arg(script);
        configure_child_command(&mut command);
        command.spawn().expect("spawn test child")
    }

    fn assert_process_group_gone(pid: u32) {
        let result = unsafe { libc::kill(-(pid as libc::pid_t), 0) };

        assert_eq!(result, -1, "process group {pid} should no longer exist");
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
    }

    #[test]
    fn shutdown_stops_child_process_group() {
        let child = spawn_test_child("exec /usr/bin/sleep 30");
        let pid = child.id();
        let mut child = Some(child);

        stop_child(&mut child, "shutdown-test");

        assert!(child.is_none());
        assert_process_group_gone(pid);
    }

    #[test]
    fn shutdown_kills_helper_that_ignores_sigterm() {
        let child =
            spawn_test_child("trap 'exit 0' TERM; (trap '' TERM; exec /usr/bin/sleep 30) & wait");
        let pid = child.id();
        let mut child = Some(child);

        stop_child(&mut child, "shutdown-helper-test");

        assert!(child.is_none());
        assert_process_group_gone(pid);
    }
}
