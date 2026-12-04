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

use smithay::reexports::{calloop::EventLoop, wayland_server::Display};
pub use state::Vanta;
use std::sync::Arc;
use vanta_app_platform::{instance::InstanceManager, ApplicationCatalog};

fn main() -> Result<(), Box<dyn std::error::Error>> {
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

            // Connect the shell to Vanta's Wayland socket in native mode too.
            // Start it once; it can receive output configuration after hotplug.
            unsafe { std::env::set_var("WAYLAND_DISPLAY", &state.socket_name) };
            spawn_shell();
            spawn_spatial(&state.socket_name);

            Some(session)
        }
    };

    // Winit is a nested development backend. Native mode will launch the shell
    // only after its DRM output has been initialized.
    if matches!(backend, backend::BackendKind::Winit) {
        unsafe { std::env::set_var("WAYLAND_DISPLAY", &state.socket_name) };
        spawn_shell();
        spawn_spatial(&state.socket_name);
    }

    let backend_setup_ms = backend_started.elapsed().as_secs_f64() * 1000.0;
    tracing::info!(backend_setup_ms, "Vanta backend and shell setup completed");

    if let Err(error) = event_loop.run(None, &mut state, move |_| {
        // Vanta is running
    }) {
        eprintln!("[VANTA-EVENT-LOOP-ERROR] {error:?}");
        return Err(error.into());
    }

    eprintln!("[VANTA-SHUTDOWN] event_loop.run returned normally");
    Ok(())
}

fn init_logging() {
    if let Ok(env_filter) = tracing_subscriber::EnvFilter::try_from_default_env() {
        tracing_subscriber::fmt().with_env_filter(env_filter).init();
    } else {
        tracing_subscriber::fmt().init();
    }
}

fn spawn_shell() {
    let shell_path = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|dir| dir.join("vanta-shell")));

    let Some(shell_path) = shell_path else {
        eprintln!("vanta-comp: cannot determine the shell executable path");
        return;
    };

    if !shell_path.is_file() {
        eprintln!(
            "vanta-comp: shell executable not found at {}; build with cargo build -p vanta-shell",
            shell_path.display()
        );
        return;
    }

    match std::process::Command::new(&shell_path).spawn() {
        Ok(child) => {
            eprintln!("vanta-comp: started vanta-shell (pid {})", child.id());
        }
        Err(error) => {
            eprintln!("vanta-comp: failed to start vanta-shell: {error}");
        }
    }
}

fn spawn_spatial(wayland_display: &std::ffi::OsStr) {
    if std::env::var("VANTA_SPATIAL").as_deref() != Ok("1") {
        return;
    }

    let Some(project) = std::env::var_os("VANTA_SPATIAL_PROJECT") else {
        eprintln!("vanta-comp: VANTA_SPATIAL_PROJECT is required when spatial mode is enabled");
        return;
    };

    let project_path = std::path::PathBuf::from(project);
    if !project_path.join("project.godot").is_file() {
        eprintln!(
            "vanta-comp: Godot project not found at {}",
            project_path.display()
        );
        return;
    }

    let godot_bin =
        std::env::var_os("VANTA_GODOT_BIN").unwrap_or_else(|| std::ffi::OsString::from("godot"));

    match std::process::Command::new(&godot_bin)
        .arg("--display-driver")
        .arg("wayland")
        .arg("--rendering-method")
        .arg("gl_compatibility")
        .arg("--rendering-driver")
        .arg("opengl3")
        .arg("--path")
        .arg(&project_path)
        .env("WAYLAND_DISPLAY", wayland_display)
        .env_remove("DISPLAY")
        .spawn()
    {
        Ok(child) => {
            eprintln!("vanta-comp: started Vanta Spatial (pid {})", child.id());
        }
        Err(error) => {
            eprintln!("vanta-comp: failed to start Vanta Spatial: {error}");
        }
    }
}
