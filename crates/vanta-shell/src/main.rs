//! Vanta shell — top panel and bottom dock via wlr-layer-shell.

mod alarm_preferences;
mod alarm_ringer;
mod alarm_worker;
mod animation;
mod application_worker;
mod control_worker;
mod dock_preferences;
mod ipc;
mod notification_audio;
mod notification_preferences;
mod notification_worker;
mod power_worker;
mod render;
mod storage_worker;
mod weather_preferences;
mod weather_worker;
mod widgets;
mod world_clock_preferences;
mod world_clock_search_worker;
mod world_clock_worker;

mod battery_warnings;

use std::{
    collections::HashMap,
    io::Write,
    num::NonZeroU32,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use smithay_client_toolkit::reexports::{
    calloop::{EventLoop, channel},
    calloop_wayland_source::WaylandSource,
};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::KeyboardHandler,
        pointer::{BTN_LEFT, PointerEvent, PointerEventKind, PointerHandler},
    },
    session_lock::{
        SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface,
        SessionLockSurfaceConfigure,
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use vanta_apps::Application;
use vanta_ipc::{
    Action, ActionResult, ApplicationInstanceInfo, ApplicationInstanceState, MinimizedWindowInfo,
    OverviewWindowInfo,
};
use wayland_client::{
    Connection, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
};

const BAR_H: u32 = render::theme::PANEL_HEIGHT;
const DOCK_SURFACE_HEIGHT: u32 = render::theme::DOCK_HEIGHT + 16;
const INITIAL_WIDTH: u32 = 1280;
const QUICK_SETTINGS_WIDTH: u32 = 376;
const QUICK_SETTINGS_HEIGHT: u32 = 640;

fn main() {
    let stdin = std::io::stdin();
    let mut startup_gate = stdin.lock();
    let mut release = [0_u8; 1];
    std::io::Read::read_exact(&mut startup_gate, &mut release)
        .expect("compositor startup gate was not released");
    assert_eq!(release, [1], "invalid compositor startup gate");
    drop(startup_gate);

    let conn = Connection::connect_to_env().expect("WAYLAND_DISPLAY is not set");
    let (globals, event_queue) = registry_queue_init(&conn).unwrap();
    let qh = event_queue.handle();

    let mut event_loop: EventLoop<VantaShell> =
        EventLoop::try_new().expect("Failed to initialize the shell event loop");

    WaylandSource::new(conn.clone(), event_queue)
        .insert(event_loop.handle())
        .expect("Failed to register the Wayland event source");

    let (ipc_sender, ipc_receiver) = channel::channel();

    event_loop
        .handle()
        .insert_source(ipc_receiver, |event, _, shell| match event {
            channel::Event::Msg(event) => shell.handle_ipc_event(event),
            channel::Event::Closed => {
                eprintln!("vanta-shell: IPC response channel closed");
            }
        })
        .expect("Failed to register the IPC response channel");

    let (control_sender, control_receiver) = channel::channel();
    let (notification_sender, notification_receiver) = channel::channel();
    let (world_clock_sender, world_clock_receiver) = channel::channel();
    let world_clock_preferences = world_clock_preferences::WorldClockPreferences::load();
    let alarm_preferences = alarm_preferences::AlarmPreferences::load();
    let (alarm_sender, alarm_receiver) = channel::channel();
    let (alarm_update_sender, alarm_update_receiver) = std::sync::mpsc::channel();
    let (world_clock_update_sender, world_clock_update_receiver) = std::sync::mpsc::channel();
    let (world_clock_search_sender, world_clock_search_receiver) = channel::channel();
    let (world_clock_search_request_sender, world_clock_search_request_receiver) =
        std::sync::mpsc::channel();
    let weather_preferences = weather_preferences::WeatherPreferences::load();
    let (weather_sender, weather_receiver) = channel::channel();
    let (weather_command_sender, weather_command_receiver) = std::sync::mpsc::channel();

    let (storage_sender, storage_receiver) = channel::channel();
    let (power_sender, power_receiver) = channel::channel();
    let (application_sender, application_receiver) = channel::channel();
    let (icon_sender, icon_receiver) = channel::channel();

    event_loop
        .handle()
        .insert_source(control_receiver, |event, _, shell| match event {
            channel::Event::Msg(event) => shell.handle_control_event(event),
            channel::Event::Closed => {
                eprintln!("vanta-shell: Controls worker channel closed");
            }
        })
        .expect("Failed to register the Controls worker channel");

    event_loop
        .handle()
        .insert_source(notification_receiver, |event, _, shell| match event {
            channel::Event::Msg(event) => shell.handle_notification_event(event),
            channel::Event::Closed => {
                eprintln!("vanta-shell: Notifications worker channel closed");
            }
        })
        .expect("Failed to register the Notifications worker channel");

    event_loop
        .handle()
        .insert_source(
            world_clock_receiver,
            |event: channel::Event<Vec<render::calendar::WorldClockEntry>>, _, shell| match event {
                channel::Event::Msg(clocks) => {
                    eprintln!("VANTA_WORLD_CLOCK: received {} city clocks", clocks.len());
                    shell.world_clocks = clocks;
                    if shell.calendar_visible
                        && shell.calendar_tab == render::calendar::CalendarTab::WorldClock
                    {
                        shell.request_calendar_redraw();
                    }
                }
                channel::Event::Closed => {
                    eprintln!("vanta-shell: World Clock worker channel closed");
                }
            },
        )
        .expect("Failed to register the World Clock worker channel");
    event_loop
        .handle()
        .insert_source(
            alarm_receiver,
            |event: channel::Event<alarm_worker::AlarmWorkerEvent>, _, shell| match event {
                channel::Event::Msg(alarm_worker::AlarmWorkerEvent::Updated(alarms)) => {
                    shell.alarm_preferences.alarms = alarms;
                    if let Err(error) = shell.alarm_preferences.save() {
                        eprintln!("vanta-shell: failed to save alarm state: {error}");
                    }
                    shell.request_calendar_redraw();
                }
                channel::Event::Msg(alarm_worker::AlarmWorkerEvent::Fired(alarm)) => {
                    shell.publish_alarm_notification(&alarm);
                }
                channel::Event::Closed => {
                    eprintln!("vanta-shell: Alarm worker channel closed");
                }
            },
        )
        .expect("Failed to register the Alarm worker channel");

    event_loop
        .handle()
        .insert_source(
            world_clock_search_receiver,
            |event: channel::Event<world_clock_search_worker::WorldClockSearchEvent>, _, shell| {
                if let channel::Event::Msg(event) = event {
                    eprintln!(
                        "VANTA_WORLD_CLOCK_SEARCH: event query={:?} results={} error={:?}",
                        event.query,
                        event.results.len(),
                        event.error
                    );
                    if !shell.world_clock_picker_open
                        || event.query != shell.world_clock_picker_query
                    {
                        return;
                    }

                    shell.world_clock_search_results = event.results;
                    shell.world_clock_search_status = event.error.unwrap_or_else(|| {
                        if shell.world_clock_search_results.is_empty()
                            && !shell.world_clock_picker_query.trim().is_empty()
                        {
                            "No matching cities found.".to_owned()
                        } else {
                            String::new()
                        }
                    });

                    shell.world_clock_picker_selected = 0;
                    shell.request_calendar_redraw();
                }
            },
        )
        .expect("Failed to register the World Clock search channel");

    event_loop
        .handle()
        .insert_source(
            weather_receiver,
            |event: channel::Event<weather_worker::WeatherWorkerEvent>, _, shell| match event {
                channel::Event::Msg(weather_worker::WeatherWorkerEvent::Snapshot(snapshot)) => {
                    shell.weather_snapshot = Some(snapshot);
                    shell.weather_scroll_offset = 0.0;
                    shell.weather_status.clear();
                    shell.request_calendar_redraw();
                }
                channel::Event::Msg(weather_worker::WeatherWorkerEvent::Search(event)) => {
                    if event.query != shell.weather_search_query {
                        return;
                    }
                    shell.weather_search_results = event.results;
                    shell.weather_search_status = event.error.unwrap_or_else(|| {
                        if shell.weather_search_results.is_empty()
                            && !shell.weather_search_query.trim().is_empty()
                        {
                            "No matching locations found.".to_owned()
                        } else {
                            String::new()
                        }
                    });
                    shell.weather_search_selected = 0;
                    shell.request_calendar_redraw();
                }
                channel::Event::Msg(weather_worker::WeatherWorkerEvent::Status(status)) => {
                    shell.weather_status = status;
                    shell.request_calendar_redraw();
                }
                channel::Event::Closed => {
                    eprintln!("vanta-shell: Weather worker channel closed");
                }
            },
        )
        .expect("Failed to register the Weather worker channel");

    event_loop
        .handle()
        .insert_source(storage_receiver, |event, _, shell| match event {
            channel::Event::Msg(event) => shell.handle_storage_event(event),
            channel::Event::Closed => {
                eprintln!("vanta-shell: Storage worker channel closed");
            }
        })
        .expect("Failed to register the Storage worker channel");

    event_loop
        .handle()
        .insert_source(power_receiver, |event, _, shell| match event {
            channel::Event::Msg(event) => shell.handle_power_event(event),
            channel::Event::Closed => {
                eprintln!("vanta-shell: Power worker channel closed");
            }
        })
        .expect("Failed to register the Power worker channel");

    event_loop
        .handle()
        .insert_source(icon_receiver, |event, _, shell| match event {
            channel::Event::Msg(_) => {
                shell.request_application_grid_redraw();
                shell.request_dock_redraw();
            }
            channel::Event::Closed => {
                eprintln!("vanta-shell: Icon worker channel closed");
            }
        })
        .expect("Failed to register the Icon worker channel");

    event_loop
        .handle()
        .insert_source(application_receiver, |event, _, shell| match event {
            channel::Event::Msg(event) => shell.handle_application_event(event),
            channel::Event::Closed => {
                eprintln!("vanta-shell: Application worker channel closed");
            }
        })
        .expect("Failed to register the Application worker channel");

    let ipc_client = ipc::IpcClient::new(ipc_sender).expect("Failed to start the IPC worker");
    let control_worker = control_worker::ControlWorker::new(control_sender)
        .expect("Failed to start the Controls worker");
    let notification_worker = notification_worker::NotificationWorker::new(notification_sender)
        .expect("Failed to start the Notifications worker");
    let storage_worker = storage_worker::StorageWorker::new(storage_sender)
        .expect("Failed to start the Storage worker");
    let power_worker =
        power_worker::PowerWorker::new(power_sender).expect("Failed to start the Power worker");
    let world_clock_worker = world_clock_worker::WorldClockWorker::new(
        world_clock_sender,
        world_clock_preferences.cities.clone(),
        world_clock_update_receiver,
    )
    .expect("Failed to start the World Clock worker");
    let world_clock_search_worker = world_clock_search_worker::WorldClockSearchWorker::new(
        world_clock_search_sender,
        world_clock_search_request_receiver,
    )
    .expect("Failed to start the World Clock search worker");
    let weather_worker = weather_worker::WeatherWorker::new(
        weather_sender,
        weather_preferences.clone(),
        weather_command_receiver,
    )
    .expect("Failed to start the Weather worker");
    let alarm_worker = alarm_worker::AlarmWorker::new(
        alarm_sender,
        alarm_preferences.alarms.clone(),
        alarm_update_receiver,
    )
    .expect("Failed to start the Alarm worker");
    let application_worker = application_worker::ApplicationWorker::new(application_sender)
        .expect("Failed to start the Application worker");

    render::icon_cache::initialize(icon_sender).expect("Failed to initialize the icon loader");
    let font_renderer = render::font::FontRenderer::load().expect("Failed to load Vanta's UI font");
    let theme_path = std::env::var_os("VANTA_THEME_FILE")
        .map(PathBuf::from)
        .or_else(|| {
            let base = std::env::var_os("XDG_CONFIG_HOME")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config"))
                })?;
            let path = base.join("vanta").join("theme.json");
            path.is_file().then_some(path)
        })
        .unwrap_or_else(|| PathBuf::from("ui/theme.json"));
    let initial_theme_contents = std::fs::read_to_string(&theme_path).ok();
    let theme = initial_theme_contents
        .as_deref()
        .and_then(|contents| render::theme::Theme::from_json(contents).ok())
        .unwrap_or_default();

    let compositor = CompositorState::bind(&globals, &qh).expect("wl_compositor");
    let layer_shell = LayerShell::bind(&globals, &qh).expect("zwlr_layer_shell_v1");
    let shm = Shm::bind(&globals, &qh).expect("wl_shm");
    let session_lock_state = SessionLockState::new(&globals, &qh);

    // Top panel: reserves its height from the workspace.
    let panel_surface = compositor.create_surface(&qh);
    let panel_layer =
        layer_shell.create_layer_surface(&qh, panel_surface, Layer::Top, Some("vanta-panel"), None);
    panel_layer.set_anchor(Anchor::TOP | Anchor::LEFT | Anchor::RIGHT);
    panel_layer.set_exclusive_zone(BAR_H as i32);
    panel_layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    panel_layer.set_size(0, BAR_H);
    panel_layer.commit();

    // Dock: overlays normal windows without reserving workspace space.
    let dock_surface = compositor.create_surface(&qh);
    let dock_layer =
        layer_shell.create_layer_surface(&qh, dock_surface, Layer::Top, Some("vanta-dock"), None);
    dock_layer.set_anchor(Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
    dock_layer.set_exclusive_zone(0);
    dock_layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    dock_layer.set_size(0, DOCK_SURFACE_HEIGHT);
    dock_layer.commit();

    // Notification banners overlay normal windows without reserving space.
    let notification_surface = compositor.create_surface(&qh);
    let notification_layer = layer_shell.create_layer_surface(
        &qh,
        notification_surface,
        Layer::Overlay,
        Some("vanta-notifications"),
        None,
    );
    notification_layer.set_anchor(Anchor::TOP | Anchor::RIGHT);
    notification_layer.set_margin(64, 18, 0, 0);
    notification_layer.set_exclusive_zone(-1);
    notification_layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    notification_layer.set_size(380, 104);
    notification_layer.commit();

    let panel_pool = SlotPool::new(INITIAL_WIDTH as usize * BAR_H as usize * 4, &shm).unwrap();
    let dock_pool = SlotPool::new(
        INITIAL_WIDTH as usize * DOCK_SURFACE_HEIGHT as usize * 4,
        &shm,
    )
    .unwrap();
    let (notification_width, notification_height) = render::notification::banner_size();
    let notification_pool = SlotPool::new(
        notification_width as usize * notification_height as usize * 4,
        &shm,
    )
    .unwrap();

    let notification_preferences = notification_preferences::NotificationPreferences::load();
    let notification_mode = match notification_preferences.mode.as_str() {
        "sound" => render::quick_settings::NotificationMode::Sound,
        _ => render::quick_settings::NotificationMode::Silent,
    };

    let mut shell = VantaShell {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        pointer: None,
        left_button_pressed_surface: None,
        keyboard: None,
        keyboard_modifiers: Default::default(),
        compositor: compositor.clone(),
        layer_shell,
        shm,
        session_lock_state,
        session_lock: None,
        session_lock_sync_request_id: None,
        night_light_sync_request_id: None,
        location_sync_request_id: None,
        session_lock_requested: false,
        lock_surfaces: Vec::new(),
        lock_keyboard_focused: false,
        lock_password: Vec::new(),
        lock_status: String::new(),
        font_renderer,
        theme,
        theme_path,
        last_theme_contents: initial_theme_contents,
        panel_pool,
        dock_pool,
        notification_pool,
        calendar_pool: None,
        _world_clock_worker: world_clock_worker,
        _world_clock_search_worker: world_clock_search_worker,
        _weather_worker: weather_worker,
        weather_preferences,
        weather_snapshot: None,
        weather_scroll_offset: 0.0,
        weather_status: String::new(),
        weather_command_sender,
        weather_search_open: false,
        weather_search_query: String::new(),
        weather_search_cursor: 0,
        weather_search_all_selected: false,
        weather_search_caret_visible: true,
        weather_search_selected: 0,
        weather_search_results: Vec::new(),
        weather_search_status: String::new(),
        _alarm_worker: alarm_worker,
        alarm_preferences,
        alarm_update_sender,
        alarm_editor_open: false,
        alarm_editor_time: String::new(),
        alarm_editor_label: String::new(),
        alarm_editor_label_focused: false,
        alarm_editor_days: 0x7f,
        alarm_editor_error: String::new(),
        timer_mode: render::calendar::TimerMode::Countdown,
        stopwatch_started_at: None,
        stopwatch_elapsed: Duration::ZERO,
        stopwatch_laps: Vec::new(),
        stopwatch_last_displayed_centiseconds: 0,
        timer_duration_seconds: 300,
        timer_deadline: None,
        timer_paused_remaining: None,
        timer_last_displayed_seconds: 300,
        timer_completed: false,
        panel_layer: Some(panel_layer),
        dock_layer: Some(dock_layer),
        notification_layer: Some(notification_layer),
        notification_width,
        notification_height,
        notification_first_configure: true,
        active_notification: None,
        notification_deadline: None,
        alarm_ringer: alarm_ringer::AlarmRinger::new(),
        alarm_active: false,
        notification_opacity: 0.0,
        calendar_layer: None,
        calendar_visible: false,
        calendar_tab: render::calendar::CalendarTab::Calendar,
        calendar_first_configure: true,
        calendar_redraw_pending: false,
        calendar_keyboard_focused: false,
        calendar_width: 440,
        calendar_height: 580,
        calendar_entrance: 0.0,
        calendar_year: render::calendar::now().map(|d| d.year).unwrap_or(2026),
        calendar_month: render::calendar::now().map(|d| d.month).unwrap_or(1),
        calendar_selected_day: render::calendar::now().map(|d| d.day).unwrap_or(1),
        calendar_notifications: std::collections::VecDeque::new(),
        world_clocks: Vec::new(),
        world_clock_preferences,
        world_clock_update_sender,
        world_clock_picker_open: false,
        world_clock_picker_query: String::new(),
        world_clock_picker_cursor: 0,
        world_clock_picker_all_selected: false,
        world_clock_picker_caret_visible: true,
        world_clock_picker_caret_last_toggle: Instant::now(),
        world_clock_picker_selected: 0,
        world_clock_search_request_sender,
        world_clock_search_results: Vec::new(),
        world_clock_search_status: String::new(),
        calendar_clock_last_check: Instant::now(),
        calendar_clock_minute: None,
        quick_settings_layer: None,
        quick_settings_visible: false,
        quick_settings_entrance: 1.0,
        quick_settings_pool: None,
        quick_settings_width: QUICK_SETTINGS_WIDTH,
        quick_settings_height: QUICK_SETTINGS_HEIGHT,
        quick_settings_first_configure: true,
        quick_settings_redraw_pending: false,
        quick_settings_click_started: None,
        animation_manager: animation::AnimationManager::new(),
        notification_bell_slash: if notification_mode
            == render::quick_settings::NotificationMode::Silent
        {
            1.0
        } else {
            0.0
        },
        source_mute_values: HashMap::new(),
        application_grid_layer: None,
        application_grid_pool: None,
        application_grid_background_cache: None,
        application_grid_width: INITIAL_WIDTH,
        application_grid_height: 720,
        application_grid_first_configure: true,
        application_grid_redraw_pending: false,
        application_grid_query: String::new(),
        application_grid_selected: 0,
        application_grid_hovered: None,
        application_grid_keyboard_navigation: false,
        application_grid_keyboard_focused: false,
        application_grid_search_focused: false,
        quick_settings_expanded: render::quick_settings::ConnectivityPanel::None,
        night_light_supported: false,
        night_light_enabled: false,
        night_light_temperature_kelvin: 6500,
        location_supported: false,
        location_enabled: false,
        notification_mode,
        notification_preferences,
        notification_preferences_dirty: false,
        notification_volume_slider_dragging: false,
        notification_duration_slider_dragging: false,
        quick_settings_action_hovered: None,
        quick_settings_action_pressed: None,
        quick_settings_pointer_down: false,
        control_state: render::quick_settings::ControlState::default(),
        volume_slider_dragging: false,
        last_volume_slider_percent: None,
        output_volume_slider_dragging: false,
        last_output_volume_slider_percent: None,
        sink_volume_slider_dragging: None,
        last_sink_volume_slider_percent: None,
        source_volume_slider_dragging: None,
        last_source_volume_slider_percent: None,
        brightness_slider_dragging: false,
        last_brightness_slider_percent: None,
        night_light_slider_dragging: false,
        last_night_light_temperature_kelvin: None,
        controls_hovered: false,
        panel_revealed: true,
        panel_width: INITIAL_WIDTH,
        panel_height: BAR_H,
        dock_width: INITIAL_WIDTH,
        dock_height: DOCK_SURFACE_HEIGHT,
        panel_first_configure: true,
        dock_first_configure: true,
        dock_redraw_pending: false,
        exit: false,
        workspace_count: 1,
        active_workspace: 0,
        workspace_sync_request_id: None,
        application_sync_request_id: None,
        dock_activation_request: None,
        application_instances: Vec::new(),
        minimized_windows: Vec::new(),
        dock_icon_cache: None,
        dock_background_cache: None,
        control_worker,
        _notification_worker: notification_worker,
        _storage_worker: storage_worker,
        power_worker,
        application_worker,

        applications: Vec::new(),
        dock_preferences: dock_preferences::DockPreferences::default(),

        storage_view: None,
        power_snapshot: None,
        power_status: None,
        power_confirmation: None,
        critical_battery_mode: false,
        critical_battery_previous_profile: None,
        critical_battery_profile_pending: None,
        battery_warnings: battery_warnings::BatteryWarningState::default(),
        battery_blink_visible: false,
        ipc_client,
    };

    match shell.ipc_client.request(Action::GetNightLightState) {
        Ok(request_id) => shell.night_light_sync_request_id = Some(request_id),
        Err(error) => {
            eprintln!("vanta-shell: cannot request Night Light state: {error}");
        }
    }
    match shell.ipc_client.request(Action::GetLocationState) {
        Ok(request_id) => shell.location_sync_request_id = Some(request_id),
        Err(error) => eprintln!("vanta-shell: cannot request Location state: {error}"),
    }

    if let Err(error) = shell.ipc_client.request(Action::ListMinimizedWindows) {
        eprintln!("vanta-shell: cannot request minimized windows: {error}");
    }

    match shell.ipc_client.request(Action::ListWorkspaces) {
        Ok(request_id) => shell.workspace_sync_request_id = Some(request_id),
        Err(error) => {
            eprintln!("vanta-shell: cannot request workspace state: {error}");
        }
    }

    match shell.ipc_client.request(Action::ListApplicationInstances) {
        Ok(request_id) => shell.application_sync_request_id = Some(request_id),
        Err(error) => {
            eprintln!("vanta-shell: cannot request application instances: {error}");
        }
    }

    let mut last_workspace_sync = Instant::now();
    let mut last_application_sync = Instant::now();
    let mut last_session_lock_sync = Instant::now();
    let mut last_night_light_sync = Instant::now();
    let mut last_location_sync = Instant::now();
    let mut last_theme_check = Instant::now();

    let mut benchmark_render_enabled = std::env::var_os("VANTA_BENCH_RENDER").is_some();
    let mut benchmark_started: Option<Instant> = None;
    let mut last_benchmark_frame = Instant::now();
    let mut benchmark_frames: u64 = 0;

    let mut benchmark_panel_total = Duration::ZERO;
    let mut benchmark_dock_total = Duration::ZERO;

    let mut benchmark_panel_max = Duration::ZERO;
    let mut benchmark_dock_max = Duration::ZERO;
    let mut benchmark_dock_stage_total = [Duration::ZERO; 8];
    let mut benchmark_dock_stage_max = [Duration::ZERO; 8];
    let benchmark_duration = Duration::from_secs(30);
    let benchmark_interval = Duration::from_millis(33);

    while !shell.exit {
        if let Err(error) = event_loop.dispatch(Duration::from_millis(16), &mut shell) {
            eprintln!("vanta-shell: Wayland event dispatch failed: {error:?}");
            break;
        }

        if shell.session_lock_requested {
            shell.session_lock_requested = false;
            match shell.session_lock_state.lock(&qh) {
                Ok(session_lock) => {
                    shell.session_lock = Some(session_lock);
                    eprintln!("VANTA_SESSION_LOCK: lock request submitted");
                }
                Err(error) => {
                    eprintln!("VANTA_SESSION_LOCK: failed to submit lock request: {error}");
                }
            }
        }

        shell.tick_animations();
        shell.refresh_calendar_clock();
        shell.flush_quick_settings_redraw();
        shell.flush_calendar_redraw();
        shell.flush_application_grid_redraw();
        shell.flush_dock_redraw();

        if benchmark_render_enabled && !shell.panel_first_configure && !shell.dock_first_configure {
            let now = Instant::now();

            match benchmark_started {
                None => {
                    benchmark_started = Some(now);
                    last_benchmark_frame = now;
                    eprintln!("VANTA_BENCH: started; rendering panel and dock for 30 seconds");
                }
                Some(started) if now.duration_since(started) >= benchmark_duration => {
                    benchmark_render_enabled = false;
                    let elapsed = now.duration_since(started).as_secs_f64();
                    let frames = benchmark_frames.max(1) as f64;

                    eprintln!(
                        "VANTA_BENCH: completed frames={} rate={:.2}/s panel_avg={:.3}ms panel_max={:.3}ms dock_avg={:.3}ms dock_max={:.3}ms",
                        benchmark_frames,
                        benchmark_frames as f64 / elapsed,
                        benchmark_panel_total.as_secs_f64() * 1000.0 / frames,
                        benchmark_panel_max.as_secs_f64() * 1000.0,
                        benchmark_dock_total.as_secs_f64() * 1000.0 / frames,
                        benchmark_dock_max.as_secs_f64() * 1000.0,
                    );

                    const STAGE_NAMES: [&str; 8] = [
                        "buffer_alloc",
                        "canvas_clear",
                        "background_cache",
                        "glass_blit",
                        "app_icons",
                        "workspaces",
                        "minimized_cards",
                        "buffer_submit",
                    ];

                    for index in 0..STAGE_NAMES.len() {
                        eprintln!(
                            "VANTA_BENCH: dock_stage={} avg={:.3}ms max={:.3}ms",
                            STAGE_NAMES[index],
                            benchmark_dock_stage_total[index].as_secs_f64() * 1000.0 / frames,
                            benchmark_dock_stage_max[index].as_secs_f64() * 1000.0,
                        );
                    }
                }
                Some(_) if now.duration_since(last_benchmark_frame) >= benchmark_interval => {
                    let panel_started = Instant::now();
                    shell.draw_panel();
                    let panel_elapsed = panel_started.elapsed();

                    let dock_started = Instant::now();
                    let dock_timings = shell.draw_dock(true).unwrap_or([Duration::ZERO; 8]);
                    let dock_elapsed = dock_started.elapsed();

                    benchmark_frames += 1;

                    benchmark_panel_total += panel_elapsed;
                    benchmark_dock_total += dock_elapsed;

                    benchmark_panel_max = benchmark_panel_max.max(panel_elapsed);
                    benchmark_dock_max = benchmark_dock_max.max(dock_elapsed);

                    for index in 0..8 {
                        benchmark_dock_stage_total[index] += dock_timings[index];
                        benchmark_dock_stage_max[index] =
                            benchmark_dock_stage_max[index].max(dock_timings[index]);
                    }

                    last_benchmark_frame = now;
                }
                Some(_) => {}
            }
        }

        if shell.quick_settings_visible
            && last_night_light_sync.elapsed() >= Duration::from_secs(1)
            && shell.night_light_sync_request_id.is_none()
        {
            match shell.ipc_client.request(Action::GetNightLightState) {
                Ok(request_id) => {
                    shell.night_light_sync_request_id = Some(request_id);
                    last_night_light_sync = Instant::now();
                }
                Err(error) => {
                    eprintln!("vanta-shell: Night Light sync failed: {error}");
                    last_night_light_sync = Instant::now();
                }
            }
        }

        if shell.quick_settings_visible
            && last_location_sync.elapsed() >= Duration::from_secs(1)
            && shell.location_sync_request_id.is_none()
        {
            match shell.ipc_client.request(Action::GetLocationState) {
                Ok(request_id) => {
                    shell.location_sync_request_id = Some(request_id);
                    last_location_sync = Instant::now();
                }
                Err(error) => {
                    eprintln!("vanta-shell: Location sync failed: {error}");
                    last_location_sync = Instant::now();
                }
            }
        }

        if last_theme_check.elapsed() >= Duration::from_millis(200) {
            shell.reload_theme_if_changed();
            last_theme_check = Instant::now();
        }

        if last_application_sync.elapsed() >= Duration::from_secs(1)
            && shell.application_sync_request_id.is_none()
        {
            match shell.ipc_client.request(Action::ListApplicationInstances) {
                Ok(request_id) => {
                    shell.application_sync_request_id = Some(request_id);
                    last_application_sync = Instant::now();
                }
                Err(error) => {
                    eprintln!("vanta-shell: application instance sync failed: {error}");
                }
            }
        }

        if last_session_lock_sync.elapsed() >= Duration::from_millis(500)
            && shell.session_lock_sync_request_id.is_none()
            && !shell.session_lock_requested
        {
            match shell.ipc_client.request(Action::TakeSessionLockRequest) {
                Ok(request_id) => {
                    shell.session_lock_sync_request_id = Some(request_id);
                    last_session_lock_sync = Instant::now();
                }
                Err(error) => {
                    eprintln!("vanta-shell: session lock sync failed: {error}");
                    last_session_lock_sync = Instant::now();
                }
            }
        }

        if last_workspace_sync.elapsed() >= Duration::from_secs(1)
            && shell.workspace_sync_request_id.is_none()
        {
            match shell.ipc_client.request(Action::ListWorkspaces) {
                Ok(request_id) => {
                    shell.workspace_sync_request_id = Some(request_id);
                    last_workspace_sync = Instant::now();
                }
                Err(error) => {
                    eprintln!("vanta-shell: workspace sync request failed: {error}");
                }
            }
        }
    }
}

struct LockSurfaceState {
    surface: SessionLockSurface,
    pool: SlotPool,
    width: u32,
    height: u32,
}

struct VantaShell {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    pointer: Option<wl_pointer::WlPointer>,
    left_button_pressed_surface: Option<wl_surface::WlSurface>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    keyboard_modifiers: smithay_client_toolkit::seat::keyboard::Modifiers,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    session_lock_state: SessionLockState,
    session_lock: Option<SessionLock>,
    session_lock_sync_request_id: Option<u64>,
    night_light_sync_request_id: Option<u64>,
    location_sync_request_id: Option<u64>,
    session_lock_requested: bool,
    lock_surfaces: Vec<LockSurfaceState>,
    lock_keyboard_focused: bool,
    lock_password: Vec<u8>,
    lock_status: String,
    font_renderer: render::font::FontRenderer,
    theme: render::theme::Theme,
    theme_path: PathBuf,
    last_theme_contents: Option<String>,

    panel_pool: SlotPool,
    dock_pool: SlotPool,
    notification_pool: SlotPool,
    calendar_pool: Option<SlotPool>,
    _world_clock_worker: world_clock_worker::WorldClockWorker,
    _world_clock_search_worker: world_clock_search_worker::WorldClockSearchWorker,
    _weather_worker: weather_worker::WeatherWorker,
    weather_preferences: weather_preferences::WeatherPreferences,
    weather_snapshot: Option<weather_preferences::WeatherSnapshot>,
    weather_scroll_offset: f64,
    weather_status: String,
    weather_command_sender: std::sync::mpsc::Sender<weather_worker::WeatherCommand>,
    weather_search_open: bool,
    weather_search_query: String,
    weather_search_cursor: usize,
    weather_search_all_selected: bool,
    weather_search_caret_visible: bool,
    weather_search_selected: usize,
    weather_search_results: Vec<weather_worker::WeatherSearchResult>,
    weather_search_status: String,
    _alarm_worker: alarm_worker::AlarmWorker,
    alarm_preferences: alarm_preferences::AlarmPreferences,
    alarm_update_sender: std::sync::mpsc::Sender<Vec<alarm_preferences::Alarm>>,
    alarm_editor_open: bool,
    alarm_editor_time: String,
    alarm_editor_label: String,
    alarm_editor_label_focused: bool,
    alarm_editor_days: u8,
    alarm_editor_error: String,
    timer_mode: render::calendar::TimerMode,
    stopwatch_started_at: Option<Instant>,
    stopwatch_elapsed: Duration,
    stopwatch_laps: Vec<Duration>,
    stopwatch_last_displayed_centiseconds: u64,
    timer_duration_seconds: u64,
    timer_deadline: Option<Instant>,
    timer_paused_remaining: Option<Duration>,
    timer_last_displayed_seconds: u64,
    timer_completed: bool,

    panel_layer: Option<LayerSurface>,
    dock_layer: Option<LayerSurface>,
    notification_layer: Option<LayerSurface>,
    notification_width: u32,
    notification_height: u32,
    notification_first_configure: bool,
    active_notification: Option<vanta_notifications::NotificationData>,
    notification_deadline: Option<Instant>,
    alarm_ringer: alarm_ringer::AlarmRinger,
    alarm_active: bool,
    notification_opacity: f32,
    calendar_layer: Option<LayerSurface>,
    calendar_visible: bool,
    calendar_tab: render::calendar::CalendarTab,
    calendar_first_configure: bool,
    calendar_redraw_pending: bool,
    calendar_keyboard_focused: bool,
    calendar_width: u32,
    calendar_height: u32,
    calendar_entrance: f32,
    calendar_year: i32,
    calendar_month: u32,
    calendar_selected_day: u32,
    calendar_notifications: std::collections::VecDeque<vanta_notifications::NotificationData>,
    world_clocks: Vec<render::calendar::WorldClockEntry>,
    world_clock_preferences: world_clock_preferences::WorldClockPreferences,
    world_clock_update_sender:
        std::sync::mpsc::Sender<Vec<world_clock_preferences::WorldClockCity>>,
    world_clock_picker_open: bool,
    world_clock_picker_query: String,
    world_clock_picker_cursor: usize,
    world_clock_picker_all_selected: bool,
    world_clock_picker_caret_visible: bool,
    world_clock_picker_caret_last_toggle: Instant,
    world_clock_picker_selected: usize,
    world_clock_search_request_sender: std::sync::mpsc::Sender<String>,
    world_clock_search_results: Vec<world_clock_search_worker::WorldClockSearchResult>,
    world_clock_search_status: String,
    calendar_clock_last_check: Instant,
    calendar_clock_minute: Option<(i32, u32, u32, u32, u32, u32)>,
    quick_settings_layer: Option<LayerSurface>,
    quick_settings_visible: bool,
    quick_settings_entrance: f32,
    quick_settings_pool: Option<SlotPool>,
    quick_settings_width: u32,
    quick_settings_height: u32,
    quick_settings_first_configure: bool,
    quick_settings_redraw_pending: bool,
    quick_settings_click_started: Option<Instant>,
    animation_manager: animation::AnimationManager,
    notification_bell_slash: f32,
    source_mute_values: HashMap<String, f32>,

    application_grid_layer: Option<LayerSurface>,
    application_grid_pool: Option<SlotPool>,
    application_grid_background_cache: Option<render::app_grid::AppGridBackgroundCache>,
    application_grid_width: u32,
    application_grid_height: u32,
    application_grid_first_configure: bool,
    application_grid_redraw_pending: bool,
    application_grid_query: String,
    application_grid_selected: usize,
    application_grid_hovered: Option<usize>,
    application_grid_keyboard_navigation: bool,
    application_grid_keyboard_focused: bool,
    application_grid_search_focused: bool,
    quick_settings_expanded: render::quick_settings::ConnectivityPanel,
    night_light_supported: bool,
    night_light_enabled: bool,
    night_light_temperature_kelvin: u32,
    location_supported: bool,
    location_enabled: bool,
    notification_mode: render::quick_settings::NotificationMode,
    notification_preferences: notification_preferences::NotificationPreferences,
    notification_preferences_dirty: bool,
    notification_volume_slider_dragging: bool,
    notification_duration_slider_dragging: bool,
    quick_settings_action_hovered: Option<render::quick_settings::ControlAction>,
    quick_settings_action_pressed: Option<render::quick_settings::ControlAction>,
    quick_settings_pointer_down: bool,
    control_state: render::quick_settings::ControlState,
    control_worker: control_worker::ControlWorker,
    _notification_worker: notification_worker::NotificationWorker,
    _storage_worker: storage_worker::StorageWorker,
    power_worker: power_worker::PowerWorker,
    application_worker: application_worker::ApplicationWorker,
    applications: Vec<Application>,
    dock_preferences: dock_preferences::DockPreferences,

    storage_view: Option<vanta_system::storage_state::StorageStateView>,
    power_snapshot: Option<vanta_system::power::PowerSnapshot>,
    power_status: Option<String>,
    power_confirmation: Option<vanta_system::power::PowerAction>,
    critical_battery_mode: bool,
    critical_battery_previous_profile: Option<String>,
    critical_battery_profile_pending: Option<String>,
    battery_warnings: battery_warnings::BatteryWarningState,
    battery_blink_visible: bool,
    volume_slider_dragging: bool,
    last_volume_slider_percent: Option<u32>,
    output_volume_slider_dragging: bool,
    last_output_volume_slider_percent: Option<u32>,
    sink_volume_slider_dragging: Option<String>,
    last_sink_volume_slider_percent: Option<u32>,
    source_volume_slider_dragging: Option<String>,
    last_source_volume_slider_percent: Option<u32>,
    brightness_slider_dragging: bool,
    last_brightness_slider_percent: Option<u32>,
    night_light_slider_dragging: bool,
    last_night_light_temperature_kelvin: Option<u32>,
    controls_hovered: bool,
    panel_revealed: bool,

    panel_width: u32,
    panel_height: u32,
    dock_width: u32,
    dock_height: u32,

    panel_first_configure: bool,
    dock_first_configure: bool,
    dock_redraw_pending: bool,

    exit: bool,
    workspace_count: u32,
    active_workspace: u32,
    workspace_sync_request_id: Option<u64>,
    application_sync_request_id: Option<u64>,
    dock_activation_request: Option<(u64, String, DockActivationStage)>,
    application_instances: Vec<ApplicationInstanceInfo>,
    minimized_windows: Vec<MinimizedWindowInfo>,
    dock_icon_cache: Option<render::dock::IconCache>,
    dock_background_cache: Option<render::dock::DockBackgroundCache>,
    ipc_client: ipc::IpcClient,
}

fn window_matches_application(window: &OverviewWindowInfo, application: &Application) -> bool {
    let Some(window_app_id) = window.app_id.as_deref() else {
        return false;
    };

    let desktop_id = application
        .id
        .strip_suffix(".desktop")
        .unwrap_or(&application.id);

    window_app_id.eq_ignore_ascii_case(desktop_id)
        || application
            .startup_wm_class
            .as_deref()
            .is_some_and(|class| window_app_id.eq_ignore_ascii_case(class))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DockActivationStage {
    Inspect,
    Activate,
}

impl VantaShell {
    fn reload_theme_if_changed(&mut self) {
        let Ok(contents) = std::fs::read_to_string(&self.theme_path) else {
            return;
        };

        if self.last_theme_contents.as_deref() == Some(contents.as_str()) {
            return;
        }

        match render::theme::Theme::from_json(&contents) {
            Ok(theme) => {
                self.theme = theme;
                self.last_theme_contents = Some(contents);
                eprintln!("vanta-shell: theme reloaded");

                if !self.panel_first_configure {
                    self.draw_panel();
                }
                if !self.dock_first_configure {
                    let _ = self.draw_dock(false);
                }
                if self.quick_settings_visible {
                    self.request_quick_settings_redraw();
                }
            }
            Err(error) => {
                self.last_theme_contents = Some(contents);
                eprintln!("vanta-shell: invalid theme file: {error}");
            }
        }
    }

    fn update_volume_slider(&mut self, x: f64) {
        let percent = (((x - 44.0) / 288.0) * 100.0).round().clamp(0.0, 100.0) as u32;

        if self.last_volume_slider_percent == Some(percent) {
            return;
        }

        self.last_volume_slider_percent = Some(percent);

        let action = render::quick_settings::ControlAction::SetSystemVolumePercent(percent);

        render::quick_settings::apply_optimistic(&mut self.control_state, action.clone());
        if self.quick_settings_visible {
            self.request_quick_settings_redraw();
        }

        if let Err(error) = self.control_worker.perform(action) {
            eprintln!("vanta-shell: cannot queue volume update: {error}");
        }
    }

    fn update_output_volume_slider(&mut self, x: f64) {
        let percent = (((x - 44.0) / 288.0) * 150.0).round().clamp(0.0, 150.0) as u32;

        if self.last_output_volume_slider_percent == Some(percent) {
            return;
        }

        self.last_output_volume_slider_percent = Some(percent);

        let action = render::quick_settings::ControlAction::SetOutputVolumePercent(percent);

        render::quick_settings::apply_optimistic(&mut self.control_state, action.clone());
        if self.quick_settings_visible {
            self.request_quick_settings_redraw();
        }
    }

    fn update_sink_volume_slider(&mut self, x: f64) {
        let Some(sink_name) = self.sink_volume_slider_dragging.clone() else {
            return;
        };
        let percent = (((x - 44.0) / 288.0) * 150.0).round().clamp(0.0, 150.0) as u32;

        if self.last_sink_volume_slider_percent == Some(percent) {
            return;
        }
        self.last_sink_volume_slider_percent = Some(percent);

        let action =
            render::quick_settings::ControlAction::SetSinkVolumePercent { sink_name, percent };
        render::quick_settings::apply_optimistic(&mut self.control_state, action.clone());
        if self.quick_settings_visible {
            self.request_quick_settings_redraw();
        }
        if let Err(error) = self.control_worker.perform(action) {
            eprintln!("vanta-shell: cannot queue sink-volume update: {error}");
        }
    }

    fn update_source_volume_slider(&mut self, x: f64) {
        let Some(source_name) = self.source_volume_slider_dragging.clone() else {
            return;
        };
        let percent = (((x - 82.0) / 250.0) * 150.0).round().clamp(0.0, 150.0) as u32;
        if self.last_source_volume_slider_percent == Some(percent) {
            return;
        }
        self.last_source_volume_slider_percent = Some(percent);

        let action = render::quick_settings::ControlAction::SetSourceVolumePercent {
            source_name,
            percent,
        };
        render::quick_settings::apply_optimistic(&mut self.control_state, action.clone());
        if self.quick_settings_visible {
            self.request_quick_settings_redraw();
        }
        if let Err(error) = self.control_worker.perform(action) {
            eprintln!("vanta-shell: cannot queue microphone-volume update: {error}");
        }
    }

    fn update_notification_volume_slider(&mut self, x: f64) {
        let percent = (((x - 44.0) / 288.0) * 100.0).round().clamp(0.0, 100.0) as u32;

        if self.notification_preferences.volume_percent == percent {
            return;
        }

        self.notification_preferences.volume_percent = percent;
        self.notification_preferences_dirty = true;
        self.request_quick_settings_redraw();
    }

    fn update_notification_duration_slider(&mut self, x: f64) {
        let duration = (200.0 + ((x - 44.0) / 288.0) * 800.0)
            .round()
            .clamp(200.0, 1000.0) as u32;

        if self.notification_preferences.duration_ms == duration {
            return;
        }

        self.notification_preferences.duration_ms = duration;
        self.notification_preferences_dirty = true;
        self.request_quick_settings_redraw();
    }

    fn save_notification_preferences(&mut self) {
        if !self.notification_preferences_dirty {
            return;
        }

        match self.notification_preferences.save() {
            Ok(()) => self.notification_preferences_dirty = false,
            Err(error) => {
                eprintln!("vanta-shell: could not save notification preferences: {error}")
            }
        }
    }

    fn save_appearance_preferences(&mut self, style: u32, accent: u32, glass_percent: u32) {
        const ACCENTS: [&str; 9] = [
            "3584E4", "2190A4", "3A944A", "C88800", "E66100", "E01B24", "D56199", "9141AC",
            "6E7B8B",
        ];
        let result = (|| -> Result<(), String> {
            let mut value: serde_json::Value = match std::fs::read_to_string(&self.theme_path) {
                Ok(contents) => serde_json::from_str(&contents).map_err(|e| e.to_string())?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
                Err(error) => return Err(error.to_string()),
            };
            let object = value
                .as_object_mut()
                .ok_or_else(|| "theme JSON root must be an object".to_owned())?;
            let style = style.min(1);
            let accent = accent.min(8);
            let glass_percent = glass_percent.min(100);
            let rgb = ACCENTS[accent as usize];
            let intensity = glass_percent as f64 * 0.35 / 100.0;
            let alpha = (0x30u32 + (intensity / 0.35 * 0x70 as f64).round() as u32).min(0xA0);
            object.insert("appearance_style".into(), style.into());
            object.insert("appearance_accent".into(), accent.into());
            object.insert("glass_intensity".into(), serde_json::json!(intensity));
            object.insert("accent".into(), format!("FF{rgb}").into());
            object.insert("panel_accent".into(), format!("66{rgb}").into());

            let glass_rgb = object
                .get("glass_surface")
                .and_then(serde_json::Value::as_str)
                .and_then(|s| {
                    u32::from_str_radix(s.trim_start_matches('#').get(2..).unwrap_or("3D526D"), 16)
                        .ok()
                })
                .unwrap_or(0x3D526D);
            object.insert(
                "glass_surface".into(),
                format!("{alpha:02X}{glass_rgb:06X}").into(),
            );

            let palette: [(&str, &str); 10] = if style == 1 {
                [
                    ("panel", "E6EEF4FD"),
                    ("surface", "FFF7FAFF"),
                    ("surface_hover", "FFE5EDF8"),
                    ("text", "FF17263D"),
                    ("text_muted", "FF52647D"),
                    ("border", "557D91B5"),
                    ("quick_panel", "F0E8EEF7"),
                    ("quick_card", "FFFFFFFF"),
                    ("quick_active", "FFE0E9F5"),
                    ("quick_track", "FFB9C8DA"),
                ]
            } else {
                [
                    ("panel", "90101828"),
                    ("surface", "FF252D40"),
                    ("surface_hover", "FF35415A"),
                    ("text", "FFF2F5FC"),
                    ("text_muted", "FF9AA8BD"),
                    ("border", "557D91B5"),
                    ("quick_panel", "F0222427"),
                    ("quick_card", "FF34373B"),
                    ("quick_active", "FF45494E"),
                    ("quick_track", "FF555A61"),
                ]
            };
            for (key, colour) in palette {
                object.insert(key.into(), colour.into());
            }

            if let Some(parent) = self.theme_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let temporary = self.theme_path.with_extension("json.tmp");
            let encoded = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
            std::fs::write(&temporary, encoded).map_err(|e| e.to_string())?;
            std::fs::rename(&temporary, &self.theme_path).map_err(|e| e.to_string())?;
            Ok(())
        })();

        if let Err(error) = result {
            eprintln!("vanta-shell: could not save Appearance preferences: {error}");
        }
        self.request_quick_settings_redraw();
    }

    fn update_night_light_slider(&mut self, x: f64) {
        let temperature = (1000.0 + ((x - 44.0) / 288.0) * 5500.0)
            .round()
            .clamp(1000.0, 6500.0) as u32;

        if self.last_night_light_temperature_kelvin == Some(temperature) {
            return;
        }

        self.last_night_light_temperature_kelvin = Some(temperature);
        self.request_quick_settings_redraw();
    }

    fn update_brightness_slider(&mut self, x: f64) {
        let percent = (((x - 44.0) / 288.0) * 100.0).round().clamp(0.0, 100.0) as u32;

        if self.last_brightness_slider_percent == Some(percent) {
            return;
        }

        self.last_brightness_slider_percent = Some(percent);
        self.control_state.brightness_percent = Some(percent);

        if self.quick_settings_visible {
            self.request_quick_settings_redraw();
        }
    }

    fn publish_alarm_notification(&mut self, alarm: &alarm_preferences::Alarm) {
        self.alarm_ringer
            .start(self.notification_preferences.volume_percent);

        self.alarm_active = true;

        let now = Instant::now();
        let notification = vanta_notifications::NotificationData {
            id: u32::MAX,
            app_name: "Vanta Alarm".into(),
            app_icon: "alarm-clock".into(),
            summary: alarm.label.clone(),
            body: format!(
                "Alarm at {} — press a key or click to stop",
                alarm.time_text()
            ),
            actions: Vec::new(),
        };

        self.calendar_notifications.push_front(notification.clone());
        self.calendar_notifications.truncate(25);

        if self.calendar_visible {
            self.request_calendar_redraw();
        }

        self.active_notification = Some(notification);
        self.notification_deadline = Some(now + Duration::from_secs(60));

        let opacity = self.animation_manager.retarget(
            animation::AnimationId::NotificationOpacity,
            self.notification_opacity,
            1.0,
            now,
            Duration::from_millis(180),
            animation::Easing::EaseOutCubic,
        );

        self.notification_opacity = opacity;
        self.draw_notification_banner();

        eprintln!("vanta-shell: Vanta alarm banner displayed: {}", alarm.label);
    }

    fn dismiss_alarm_if_awake(&mut self) {
        if !self.alarm_active {
            return;
        }

        self.alarm_active = false;
        self.alarm_ringer.stop();
        self.notification_deadline = Some(Instant::now() + Duration::from_secs(5));

        eprintln!("vanta-shell: alarm dismissed by user input");
    }

    fn handle_notification_event(&mut self, event: vanta_notifications::NotificationEvent) {
        match event {
            vanta_notifications::NotificationEvent::Added(notification) => {
                eprintln!(
                    "vanta-shell: notification audio check: mode={:?}",
                    self.notification_mode
                );
                if self.notification_mode == render::quick_settings::NotificationMode::Sound {
                    notification_audio::play_notification_tone(
                        self.notification_preferences.volume_percent,
                        self.notification_preferences.duration_ms,
                    );
                }
                eprintln!(
                    "vanta-shell: notification {} from {}: {}",
                    notification.id, notification.app_name, notification.summary
                );

                self.calendar_notifications.push_front(notification.clone());
                self.calendar_notifications.truncate(25);
                if self.calendar_visible {
                    self.request_calendar_redraw();
                }

                let now = Instant::now();
                self.active_notification = Some(notification);
                self.notification_deadline = Some(now + Duration::from_secs(5));
                let opacity = self.animation_manager.retarget(
                    animation::AnimationId::NotificationOpacity,
                    self.notification_opacity,
                    1.0,
                    now,
                    Duration::from_millis(180),
                    animation::Easing::EaseOutCubic,
                );
                self.notification_opacity = opacity;
                self.draw_notification_banner();
            }
            vanta_notifications::NotificationEvent::Closed { id, reason } => {
                eprintln!("vanta-shell: notification {id} closed (reason {reason})");

                if self
                    .active_notification
                    .as_ref()
                    .is_some_and(|notification| notification.id == id)
                {
                    let now = Instant::now();
                    self.notification_deadline = None;
                    let opacity = self.animation_manager.retarget(
                        animation::AnimationId::NotificationOpacity,
                        self.notification_opacity,
                        0.0,
                        now,
                        Duration::from_millis(180),
                        animation::Easing::EaseInOutCubic,
                    );
                    self.notification_opacity = opacity;
                }
            }
            vanta_notifications::NotificationEvent::ActionInvoked { id, action_key } => {
                eprintln!("vanta-shell: notification {id} action: {action_key}");
            }
            vanta_notifications::NotificationEvent::Disconnected(error) => {
                eprintln!("vanta-shell: notification D-Bus error: {error}");
            }
        }
    }

    fn timer_remaining_seconds(&self) -> u64 {
        let remaining = if let Some(deadline) = self.timer_deadline {
            deadline.saturating_duration_since(Instant::now())
        } else if let Some(paused) = self.timer_paused_remaining {
            paused
        } else if self.timer_completed {
            Duration::ZERO
        } else {
            Duration::from_secs(self.timer_duration_seconds)
        };

        remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0)
    }

    fn stopwatch_elapsed_millis(&self, now: Instant) -> u64 {
        let elapsed = self.stopwatch_elapsed
            + self
                .stopwatch_started_at
                .map(|started| now.saturating_duration_since(started))
                .unwrap_or(Duration::ZERO);
        elapsed.as_millis().min(u64::MAX as u128) as u64
    }

    fn handle_timer_action(&mut self, action: render::calendar::TimerAction) {
        use render::calendar::TimerAction;

        match action {
            TimerAction::SwitchMode(mode) => self.timer_mode = mode,
            TimerAction::StopwatchStartPause => {
                let now = Instant::now();
                if let Some(started) = self.stopwatch_started_at.take() {
                    self.stopwatch_elapsed += now.saturating_duration_since(started);
                } else {
                    self.stopwatch_started_at = Some(now);
                }
                self.stopwatch_last_displayed_centiseconds =
                    self.stopwatch_elapsed_millis(now) / 10;
            }
            TimerAction::StopwatchLap => {
                if self.stopwatch_started_at.is_some() {
                    let elapsed =
                        Duration::from_millis(self.stopwatch_elapsed_millis(Instant::now()));
                    self.stopwatch_laps.push(elapsed);
                    if self.stopwatch_laps.len() > 100 {
                        self.stopwatch_laps.remove(0);
                    }
                }
            }
            TimerAction::StopwatchReset => {
                self.stopwatch_started_at = None;
                self.stopwatch_elapsed = Duration::ZERO;
                self.stopwatch_laps.clear();
                self.stopwatch_last_displayed_centiseconds = 0;
            }
            TimerAction::AdjustHours(delta) => self.adjust_timer_duration(delta * 3600),
            TimerAction::AdjustMinutes(delta) => self.adjust_timer_duration(delta * 60),
            TimerAction::AdjustSeconds(delta) => self.adjust_timer_duration(delta),
            TimerAction::StartPause => {
                let now = Instant::now();

                if let Some(deadline) = self.timer_deadline.take() {
                    self.timer_paused_remaining = Some(deadline.saturating_duration_since(now));
                } else if let Some(remaining) = self.timer_paused_remaining.take() {
                    self.timer_deadline = Some(now + remaining);
                } else if self.timer_duration_seconds > 0 {
                    self.timer_completed = false;
                    self.timer_deadline =
                        Some(now + Duration::from_secs(self.timer_duration_seconds));
                }

                self.timer_last_displayed_seconds = self.timer_remaining_seconds();
            }
            TimerAction::Reset => {
                self.timer_deadline = None;
                self.timer_paused_remaining = None;
                self.timer_completed = false;
                self.timer_last_displayed_seconds = self.timer_duration_seconds;
            }
        }
    }

    fn adjust_timer_duration(&mut self, delta: i64) {
        if self.timer_deadline.is_some() {
            return;
        }

        let current = if let Some(paused) = self.timer_paused_remaining {
            paused.as_secs()
        } else {
            self.timer_duration_seconds
        };

        let adjusted = if delta < 0 {
            current.saturating_sub(delta.unsigned_abs())
        } else {
            current.saturating_add(delta as u64)
        }
        .min(359_999);

        self.timer_duration_seconds = adjusted;
        self.timer_paused_remaining = None;
        self.timer_completed = false;
        self.timer_last_displayed_seconds = adjusted;
    }

    fn tick_timer(&mut self, now: Instant) {
        if self.stopwatch_started_at.is_some() {
            let centiseconds = self.stopwatch_elapsed_millis(now) / 10;
            if centiseconds != self.stopwatch_last_displayed_centiseconds {
                self.stopwatch_last_displayed_centiseconds = centiseconds;
                if self.timer_mode == render::calendar::TimerMode::Stopwatch {
                    self.request_calendar_redraw();
                }
            }
        }

        let Some(deadline) = self.timer_deadline else {
            return;
        };

        let remaining = deadline.saturating_duration_since(now);
        let displayed = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);

        if now >= deadline {
            self.timer_deadline = None;
            self.timer_paused_remaining = None;
            self.timer_completed = true;
            self.timer_last_displayed_seconds = 0;
            self.request_calendar_redraw();
            self.publish_timer_notification();
        } else if displayed != self.timer_last_displayed_seconds {
            self.timer_last_displayed_seconds = displayed;
            self.request_calendar_redraw();
        }
    }

    fn publish_timer_notification(&mut self) {
        let now = Instant::now();
        let notification = vanta_notifications::NotificationData {
            id: u32::MAX - 1,
            app_name: "Vanta Timer".into(),
            app_icon: "timer".into(),
            summary: "Timer complete".into(),
            body: "Your countdown has finished.".into(),
            actions: Vec::new(),
        };

        self.calendar_notifications.push_front(notification.clone());
        self.calendar_notifications.truncate(25);
        self.request_calendar_redraw();

        // Never replace or shorten an active alarm notification.
        if self.alarm_active {
            eprintln!("vanta-shell: timer completed while alarm is active");
            return;
        }

        self.active_notification = Some(notification);
        self.notification_deadline = Some(now + Duration::from_secs(5));

        let opacity = self.animation_manager.retarget(
            animation::AnimationId::NotificationOpacity,
            self.notification_opacity,
            1.0,
            now,
            Duration::from_millis(180),
            animation::Easing::EaseOutCubic,
        );
        self.notification_opacity = opacity;
        self.draw_notification_banner();

        eprintln!("vanta-shell: countdown timer completed");
    }

    fn tick_animations(&mut self) {
        if self.calendar_visible
            && (self.world_clock_picker_open || self.alarm_editor_open)
            && self.world_clock_picker_caret_last_toggle.elapsed() >= Duration::from_millis(500)
        {
            self.world_clock_picker_caret_visible = !self.world_clock_picker_caret_visible;
            self.world_clock_picker_caret_last_toggle = Instant::now();
            self.request_calendar_redraw();
        }
        let now = Instant::now();
        self.tick_timer(now);

        let expired = self
            .notification_deadline
            .is_some_and(|deadline| now >= deadline);

        if expired {
            self.notification_deadline = None;
            if self.alarm_active {
                self.alarm_active = false;
                self.alarm_ringer.stop();
            }

            if self.active_notification.is_some() {
                let opacity = self.animation_manager.retarget(
                    animation::AnimationId::NotificationOpacity,
                    self.notification_opacity,
                    0.0,
                    now,
                    Duration::from_millis(180),
                    animation::Easing::EaseInOutCubic,
                );
                self.notification_opacity = opacity;
            }
        }

        if self.animation_manager.is_empty() {
            return;
        }

        let updates = self.animation_manager.tick(now);
        let mut redraw_notification = false;
        let mut redraw_quick_settings = false;
        let mut redraw_panel = false;

        for update in updates {
            match update.id {
                animation::AnimationId::NotificationOpacity => {
                    self.notification_opacity = update.value;
                    redraw_notification = true;

                    if update.finished && update.value <= 0.0 {
                        self.active_notification = None;
                    }
                }
                animation::AnimationId::NotificationBellSlash => {
                    self.notification_bell_slash = update.value;
                    redraw_quick_settings = true;
                }
                animation::AnimationId::QuickSettingsEntrance => {
                    self.quick_settings_entrance = update.value;
                    redraw_quick_settings = true;
                }
                animation::AnimationId::CalendarEntrance => {
                    self.calendar_entrance = update.value;
                    self.request_calendar_redraw();
                }
                animation::AnimationId::BatteryLowBlink => {
                    let visible = update.value >= 0.5;
                    if self.battery_blink_visible != visible {
                        self.battery_blink_visible = visible;
                        redraw_panel = true;
                    }

                    if update.finished {
                        self.animation_manager.start(
                            animation::AnimationId::BatteryLowBlink,
                            animation::Tween::new(
                                update.value,
                                1.0,
                                now,
                                Duration::from_millis(500),
                                animation::Easing::Linear,
                            ),
                        );
                    }
                }
                animation::AnimationId::SourceMute(source_name) => {
                    redraw_quick_settings = true;

                    if update.finished {
                        self.source_mute_values.remove(&source_name);
                    } else {
                        self.source_mute_values.insert(source_name, update.value);
                    }
                }
            }
        }

        if redraw_notification {
            self.draw_notification_banner();
        }

        if redraw_quick_settings {
            self.request_quick_settings_redraw();
        }
        if redraw_panel {
            self.draw_panel();
        }
    }

    fn draw_notification_banner(&mut self) {
        let Some(layer) = self.notification_layer.as_ref() else {
            return;
        };

        if self.notification_first_configure {
            return;
        }

        let stride = self.notification_width as i32 * 4;
        let (buffer, canvas) = match self.notification_pool.create_buffer(
            self.notification_width as i32,
            self.notification_height as i32,
            stride,
            wl_shm::Format::Argb8888,
        ) {
            Ok(result) => result,
            Err(error) => {
                eprintln!("vanta-shell: notification buffer allocation failed: {error}");
                return;
            }
        };

        {
            let mut frame = render::primitives::Canvas::new(
                canvas,
                self.notification_width,
                self.notification_height,
            );
            frame.clear(0);

            if let Some(notification) = self.active_notification.as_ref() {
                render::notification::draw_banner(
                    &mut frame,
                    &self.font_renderer,
                    self.notification_width,
                    self.notification_height,
                    notification,
                    &self.theme,
                );
                frame.multiply_opacity(self.notification_opacity);
            }
        }

        let surface = layer.wl_surface();
        surface.damage_buffer(
            0,
            0,
            self.notification_width as i32,
            self.notification_height as i32,
        );
        buffer.attach_to(surface).unwrap();
        layer.commit();
    }

    fn handle_control_event(&mut self, event: control_worker::ControlEvent) {
        match event {
            control_worker::ControlEvent::State(state) => {
                if self.control_state != state {
                    self.control_state = state;
                    let target = if self.control_state.airplane_mode
                        || self.notification_mode
                            == render::quick_settings::NotificationMode::Silent
                    {
                        1.0
                    } else {
                        0.0
                    };
                    self.notification_bell_slash = self.animation_manager.retarget(
                        animation::AnimationId::NotificationBellSlash,
                        self.notification_bell_slash,
                        target,
                        Instant::now(),
                        std::time::Duration::from_millis(220),
                        animation::Easing::EaseInOutCubic,
                    );
                    if self.quick_settings_visible {
                        self.request_quick_settings_redraw();
                    }
                }
            }
        }
    }

    fn handle_application_event(&mut self, event: application_worker::ApplicationEvent) {
        match event {
            application_worker::ApplicationEvent::CatalogReady(applications) => {
                let count = applications.len();
                self.applications = applications;
                self.request_application_grid_redraw();
                self.dock_preferences = dock_preferences::DockPreferences::load();
                self.dock_preferences
                    .pinned
                    .retain(|id| self.applications.iter().any(|app| app.id == *id));
                eprintln!("vanta-shell: discovered {count} applications");
                let _ = self.draw_dock(false);
            }
            application_worker::ApplicationEvent::DbusActivated { application_id } => {
                eprintln!("vanta-shell: D-Bus application activated: {application_id}");
            }
            application_worker::ApplicationEvent::TerminalRequested {
                application_id,
                executable,
                arguments,
                working_directory,
                startup_wm_class,
            } => {
                eprintln!(
                    "vanta-shell: terminal launch requested for {application_id}: {} ({})",
                    executable.display(),
                    arguments.len()
                );
                let _ = (working_directory, startup_wm_class);
            }
            application_worker::ApplicationEvent::LaunchFailed {
                application_id,
                error,
            } => {
                eprintln!("vanta-shell: failed to launch {application_id}: {error}");
            }
            application_worker::ApplicationEvent::Unavailable(error) => {
                eprintln!("vanta-shell: application service unavailable: {error}");
            }
        }
    }

    fn handle_power_event(&mut self, event: power_worker::PowerEvent) {
        let visible_power_panel = self.quick_settings_visible
            && matches!(
                self.quick_settings_expanded,
                render::quick_settings::ConnectivityPanel::Power
                    | render::quick_settings::ConnectivityPanel::PowerMode
            );

        let needs_redraw = match event {
            power_worker::PowerEvent::Snapshot(snapshot) => {
                let capabilities_changed = self.power_snapshot.as_ref().is_none_or(|previous| {
                    previous.capabilities.suspend != snapshot.capabilities.suspend
                        || previous.capabilities.hibernate != snapshot.capabilities.hibernate
                        || previous.capabilities.power_off != snapshot.capabilities.power_off
                        || previous.capabilities.reboot != snapshot.capabilities.reboot
                });

                let profile_changed = self
                    .power_snapshot
                    .as_ref()
                    .and_then(|previous| previous.profiles.as_ref())
                    .map(|profiles| profiles.active_profile.as_str())
                    != snapshot
                        .profiles
                        .as_ref()
                        .map(|profiles| profiles.active_profile.as_str());

                let battery_percentage = snapshot.battery_percentage();
                let discharging = snapshot.batteries.iter().any(|battery| {
                    battery.present
                        && battery.state == vanta_system::power::BatteryState::Discharging
                });
                let discharging_on_battery = snapshot.on_battery && discharging;
                let low_battery_blink = discharging_on_battery
                    && battery_percentage.is_some_and(|percentage| percentage <= 10.0);
                let blink_was_visible = self.battery_blink_visible;
                let blink_id = animation::AnimationId::BatteryLowBlink;
                let now = Instant::now();

                if low_battery_blink {
                    if !self.animation_manager.is_active(&blink_id) {
                        self.battery_blink_visible = true;
                        self.animation_manager.start(
                            blink_id,
                            animation::Tween::new(
                                1.0,
                                0.0,
                                now,
                                Duration::from_millis(500),
                                animation::Easing::Linear,
                            ),
                        );
                    }
                } else {
                    self.animation_manager.cancel(&blink_id, now);
                    self.battery_blink_visible = false;
                }
                let blink_state_changed = blink_was_visible != self.battery_blink_visible;

                let charging = snapshot.batteries.iter().any(|battery| {
                    battery.present
                        && matches!(
                            battery.state,
                            vanta_system::power::BatteryState::Charging
                                | vanta_system::power::BatteryState::FullyCharged
                                | vanta_system::power::BatteryState::PendingCharge
                        )
                });
                let recovered = !snapshot.on_battery
                    || charging
                    || battery_percentage.is_some_and(|percentage| percentage >= 7.0);

                if let Some(warning) = self
                    .battery_warnings
                    .observe(discharging_on_battery, battery_percentage)
                {
                    match warning {
                        battery_warnings::BatteryWarning::Low(percentage) => {
                            self._notification_worker.notify_battery_low(percentage);
                        }
                        battery_warnings::BatteryWarning::VeryLow(percentage) => {
                            self._notification_worker
                                .notify_battery_very_low(percentage);
                        }
                    }
                }

                if self.critical_battery_mode {
                    if self.critical_battery_profile_pending.is_none() {
                        let active_profile = snapshot
                            .profiles
                            .as_ref()
                            .map(|profiles| profiles.active_profile.as_str());

                        if recovered {
                            if let Some(active_profile) = active_profile {
                                if active_profile == "power-saver" {
                                    if let Some(previous) =
                                        self.critical_battery_previous_profile.clone()
                                    {
                                        if previous != "power-saver" {
                                            self.critical_battery_profile_pending =
                                                Some(previous.clone());

                                            if let Err(error) =
                                                self.power_worker.set_profile(previous.clone())
                                            {
                                                self.critical_battery_profile_pending = None;
                                                self.power_status = Some(format!(
                                                    "Could not restore power profile; retrying: {error}"
                                                ));
                                            }
                                        } else {
                                            self.critical_battery_mode = false;
                                        }
                                    } else {
                                        self.critical_battery_mode = false;
                                    }
                                } else {
                                    self.critical_battery_mode = false;
                                    self.critical_battery_previous_profile = None;
                                }

                                eprintln!("vanta-shell: critical battery saver recovery detected");
                            }
                        } else if active_profile.is_some_and(|profile| profile != "power-saver") {
                            // A profile change made outside Vanta takes precedence.
                            self.critical_battery_mode = false;
                            self.critical_battery_previous_profile = None;
                            eprintln!(
                                "vanta-shell: critical battery saver cancelled after profile change"
                            );
                        }
                    }
                } else if discharging_on_battery
                    && battery_percentage.is_some_and(|percentage| percentage <= 5.0)
                    && self.critical_battery_profile_pending.is_none()
                {
                    if let Some(profiles) = snapshot.profiles.as_ref() {
                        let supports_power_saver = profiles
                            .profiles
                            .iter()
                            .any(|profile| profile.name == "power-saver");

                        if supports_power_saver {
                            let previous = profiles.active_profile.clone();
                            self.critical_battery_previous_profile =
                                (previous != "power-saver").then_some(previous);

                            self.critical_battery_mode = true;
                            eprintln!(
                                "vanta-shell: critical battery saver activated at {:.1}%",
                                battery_percentage.unwrap_or_default()
                            );

                            if profiles.active_profile != "power-saver" {
                                self.critical_battery_profile_pending =
                                    Some("power-saver".to_string());

                                if let Err(error) =
                                    self.power_worker.set_profile("power-saver".to_string())
                                {
                                    self.critical_battery_profile_pending = None;
                                    self.critical_battery_mode = false;
                                    self.critical_battery_previous_profile = None;
                                    self.power_status =
                                        Some(format!("Could not enable battery saver: {error}"));
                                }
                            }
                        }
                    }
                }

                let battery_panel_changed = self.power_snapshot.as_ref().is_none_or(|previous| {
                    previous.on_battery != snapshot.on_battery
                        || previous
                            .battery_percentage()
                            .map(|value| value.round() as i16)
                            != battery_percentage.map(|value| value.round() as i16)
                        || previous.power_sources != snapshot.power_sources
                        || previous
                            .batteries
                            .iter()
                            .filter(|battery| battery.present)
                            .map(|battery| (battery.state, battery.percentage.round() as i16))
                            .collect::<Vec<_>>()
                            != snapshot
                                .batteries
                                .iter()
                                .filter(|battery| battery.present)
                                .map(|battery| (battery.state, battery.percentage.round() as i16))
                                .collect::<Vec<_>>()
                });

                let status_cleared = self.power_status.take().is_some();
                self.power_snapshot = Some(snapshot);

                if battery_panel_changed || blink_state_changed {
                    self.draw_panel();
                }

                battery_panel_changed
                    || blink_state_changed
                    || capabilities_changed
                    || profile_changed
                    || status_cleared
            }
            power_worker::PowerEvent::ActionCompleted(action) => {
                self.power_status = Some(format!("{action:?} request accepted"));
                true
            }
            power_worker::PowerEvent::ActionFailed { action, error } => {
                self.power_status = Some(format!("{action:?} failed: {error}"));
                true
            }
            power_worker::PowerEvent::ProfileSetCompleted(profile) => {
                if self.critical_battery_profile_pending.as_deref() == Some(profile.as_str()) {
                    self.critical_battery_profile_pending = None;
                    if profile != "power-saver" {
                        self.critical_battery_mode = false;
                        self.critical_battery_previous_profile = None;
                    }
                }
                eprintln!("vanta-shell: power profile set to {profile}");
                true
            }
            power_worker::PowerEvent::ProfileSetFailed { profile, error } => {
                if self.critical_battery_profile_pending.as_deref() == Some(profile.as_str()) {
                    self.critical_battery_profile_pending = None;

                    if profile == "power-saver" {
                        self.critical_battery_mode = false;
                        self.critical_battery_previous_profile = None;
                    }
                }
                self.power_status = Some(format!("Could not set {profile} profile: {error}"));
                eprintln!("vanta-shell: power profile change failed: {error}");
                true
            }
            power_worker::PowerEvent::Unavailable(error) => {
                self.power_status = Some(format!("Power service unavailable: {error}"));
                true
            }
        };

        if visible_power_panel && needs_redraw {
            self.request_quick_settings_redraw();
        }
    }

    fn handle_storage_event(&mut self, event: storage_worker::StorageEvent) {
        match event {
            storage_worker::StorageEvent::State(view) => {
                let revision = view.revision;
                let previous_revision = self.storage_view.as_ref().map(|old| old.revision);
                self.storage_view = Some(view);

                if previous_revision != Some(revision) {
                    eprintln!("vanta-shell: storage state updated (revision {revision})");
                }
            }
            storage_worker::StorageEvent::Unavailable(error) => {
                eprintln!("vanta-shell: storage unavailable: {error}");
            }
        }
    }

    fn handle_ipc_event(&mut self, event: ipc::IpcEvent) {
        if self.workspace_sync_request_id == Some(event.request_id) {
            self.workspace_sync_request_id = None;
        }
        if self.application_sync_request_id == Some(event.request_id) {
            self.application_sync_request_id = None;
        }
        if self.session_lock_sync_request_id == Some(event.request_id) {
            self.session_lock_sync_request_id = None;
        }
        if self.night_light_sync_request_id == Some(event.request_id) {
            self.night_light_sync_request_id = None;
        }
        if self.location_sync_request_id == Some(event.request_id) {
            self.location_sync_request_id = None;
        }

        let dock_request = self
            .dock_activation_request
            .as_ref()
            .filter(|(request_id, _, _)| *request_id == event.request_id)
            .map(|(_, application_id, stage)| (application_id.clone(), *stage));

        if dock_request.is_some() {
            self.dock_activation_request = None;
        }

        match event.result {
            Ok(response) => match response.result {
                Some(ActionResult::OverviewData {
                    workspaces,
                    active_index,
                }) => {
                    if let Some((application_id, DockActivationStage::Inspect)) = dock_request {
                        self.activate_or_launch_dock_application(
                            &application_id,
                            &workspaces,
                            active_index,
                        );
                    }
                }

                Some(ActionResult::Workspaces {
                    count,
                    active_index,
                }) => {
                    if count > 0 && active_index < count {
                        let changed =
                            self.workspace_count != count || self.active_workspace != active_index;

                        self.workspace_count = count;
                        self.active_workspace = active_index;

                        if changed {
                            if !self.panel_first_configure {
                                self.draw_panel();
                            }

                            if !self.dock_first_configure {
                                let _ = self.draw_dock(false);
                            }

                            if self.quick_settings_visible {
                                self.request_quick_settings_redraw();
                            }
                        }
                    }
                }

                Some(ActionResult::MinimizedWindows { windows }) => {
                    if self.minimized_windows != windows {
                        self.minimized_windows = windows;

                        if !self.dock_first_configure {
                            let _ = self.draw_dock(false);
                        }
                    }
                }

                Some(ActionResult::ApplicationInstances { instances }) => {
                    if self.application_instances != instances {
                        self.application_instances = instances;
                        self.request_application_grid_redraw();
                    }
                }

                Some(ActionResult::Err { message }) => {
                    eprintln!(
                        "vanta-shell: IPC request {} was rejected: {}",
                        event.request_id, message
                    );
                    if let Some((application_id, DockActivationStage::Activate)) = dock_request {
                        self.launch_dock_application(&application_id);
                    }
                }

                Some(ActionResult::NightLight {
                    supported,
                    enabled,
                    temperature_kelvin,
                }) => {
                    self.night_light_supported = supported;
                    self.night_light_enabled = enabled;
                    self.night_light_temperature_kelvin = temperature_kelvin.clamp(1000, 6500);
                    self.last_night_light_temperature_kelvin = None;
                    if self.quick_settings_visible {
                        self.request_quick_settings_redraw();
                    }
                }

                Some(ActionResult::Location { supported, enabled }) => {
                    self.location_supported = supported;
                    self.location_enabled = enabled;
                    if self.quick_settings_visible {
                        self.request_quick_settings_redraw();
                    }
                }

                Some(ActionResult::SessionLockRequest { requested }) => {
                    if requested {
                        self.session_lock_requested = true;
                    }
                }

                Some(ActionResult::Ok) => {}

                Some(other) => {
                    eprintln!(
                        "vanta-shell: IPC request {} returned {:?}",
                        event.request_id, other
                    );
                }

                None => {}
            },

            Err(error) => {
                eprintln!(
                    "vanta-shell: IPC request {} failed: {}",
                    event.request_id, error
                );

                if let Some((application_id, _)) = dock_request {
                    self.launch_dock_application(&application_id);
                }
            }
        }
    }

    fn draw_panel(&mut self) {
        let Some(layer) = self.panel_layer.as_ref() else {
            return;
        };

        let stride = self.panel_width as i32 * 4;
        let (buffer, canvas) = self
            .panel_pool
            .create_buffer(
                self.panel_width as i32,
                self.panel_height as i32,
                stride,
                wl_shm::Format::Argb8888,
            )
            .expect("panel shm buffer");

        {
            let mut frame =
                render::primitives::Canvas::new(canvas, self.panel_width, self.panel_height);

            frame.clear(self.theme.panel);
            render::panel::draw(
                &mut frame,
                &self.font_renderer,
                self.panel_width,
                self.panel_height,
                self.workspace_count,
                self.active_workspace,
                self.controls_hovered,
                false,
                &render::calendar::date_label(),
                self.power_snapshot.as_ref(),
                self.battery_blink_visible,
                &self.theme,
            );
        }

        let surface = layer.wl_surface();
        surface.damage_buffer(0, 0, self.panel_width as i32, self.panel_height as i32);
        buffer.attach_to(surface).unwrap();
        layer.commit();
        eprintln!("VANTA_APP_GRID: buffer attached and layer committed");
    }

    fn draw_dock(&mut self, measure: bool) -> Option<[Duration; 8]> {
        let layer = self.dock_layer.as_ref()?;
        let pinned_applications = self.pinned_applications();

        let buffer_started = measure.then(Instant::now);
        let stride = self.dock_width as i32 * 4;
        let (buffer, canvas) = self
            .dock_pool
            .create_buffer(
                self.dock_width as i32,
                self.dock_height as i32,
                stride,
                wl_shm::Format::Argb8888,
            )
            .expect("dock shm buffer");
        let buffer_elapsed = buffer_started
            .map(|started| started.elapsed())
            .unwrap_or_default();

        let clear_started = measure.then(Instant::now);
        let mut frame = render::primitives::Canvas::new(canvas, self.dock_width, self.dock_height);
        frame.clear(0x00000000);
        let clear_elapsed = clear_started
            .map(|started| started.elapsed())
            .unwrap_or_default();

        let renderer_timings = render::dock::draw(
            &mut frame,
            &self.font_renderer,
            self.dock_width,
            self.dock_height,
            self.workspace_count,
            self.active_workspace,
            &self.minimized_windows,
            &pinned_applications,
            &self.theme,
            &mut self.dock_icon_cache,
            &mut self.dock_background_cache,
            measure,
        );
        drop(frame);

        let submit_started = measure.then(Instant::now);
        let surface = layer.wl_surface();
        surface.damage_buffer(0, 0, self.dock_width as i32, self.dock_height as i32);
        buffer.attach_to(surface).unwrap();
        layer.commit();
        let submit_elapsed = submit_started
            .map(|started| started.elapsed())
            .unwrap_or_default();

        if measure {
            Some([
                buffer_elapsed,
                clear_elapsed,
                renderer_timings[0],
                renderer_timings[1],
                renderer_timings[2],
                renderer_timings[3],
                renderer_timings[4],
                submit_elapsed,
            ])
        } else {
            None
        }
    }

    fn handle_quick_settings_action(
        &mut self,
        action: Option<render::quick_settings::ControlAction>,
    ) {
        match action {
            Some(render::quick_settings::ControlAction::LockScreen) => {
                if !self.session_lock_requested && self.session_lock_sync_request_id.is_none() {
                    match self.ipc_client.request(Action::TakeSessionLockRequest) {
                        Ok(request_id) => {
                            self.session_lock_sync_request_id = Some(request_id);
                        }
                        Err(error) => {
                            eprintln!("vanta-shell: cannot request session lock: {error}");
                        }
                    }
                }
            }
            Some(render::quick_settings::ControlAction::OpenSettings) => {
                let settings = self.applications.iter().find(|application| {
                    application.id.to_lowercase().contains("settings")
                        || application.name.eq_ignore_ascii_case("Settings")
                });

                if let Some(application) = settings {
                    if let Err(error) = self.queue_application_launch(application) {
                        eprintln!("vanta-shell: cannot launch Settings: {error}");
                    }
                } else {
                    eprintln!(
                        "vanta-shell: Settings application is not in the application catalog"
                    );
                }
            }
            Some(render::quick_settings::ControlAction::CaptureScreenshot) => {
                let result = (|| -> Result<PathBuf, String> {
                    let home = std::env::var_os("HOME")
                        .map(PathBuf::from)
                        .ok_or_else(|| "HOME is not set".to_owned())?;
                    let directory = home.join("Pictures");
                    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;

                    let timestamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_err(|error| error.to_string())?
                        .as_secs();

                    let path = directory.join(format!("Screenshot-{timestamp}.png"));
                    Command::new("grim")
                        .arg(&path)
                        .spawn()
                        .map_err(|error| format!("cannot start grim: {error}"))?;

                    Ok(path)
                })();

                match result {
                    Ok(path) => eprintln!(
                        "vanta-shell: screenshot capture started: {}",
                        path.display()
                    ),
                    Err(error) => eprintln!("vanta-shell: screenshot failed: {error}"),
                }
            }
            Some(render::quick_settings::ControlAction::OpenWifiDetails) => {
                self.quick_settings_expanded = render::quick_settings::ConnectivityPanel::Wifi;
                if let Err(error) = self.control_worker.refresh_connectivity() {
                    eprintln!("vanta-shell: cannot queue Wi-Fi discovery: {error}");
                }
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::OpenBluetoothDetails) => {
                self.quick_settings_expanded = render::quick_settings::ConnectivityPanel::Bluetooth;
                if let Err(error) = self.control_worker.refresh_connectivity() {
                    eprintln!("vanta-shell: cannot queue Bluetooth discovery: {error}");
                }
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::OpenEthernetDetails) => {
                self.quick_settings_expanded = render::quick_settings::ConnectivityPanel::Ethernet;
                if let Err(error) = self.control_worker.refresh_connectivity() {
                    eprintln!("vanta-shell: cannot queue Ethernet refresh: {error}");
                }
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::OpenAudio) => {
                self.quick_settings_expanded = render::quick_settings::ConnectivityPanel::Audio;
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::OpenBrightness) => {
                self.quick_settings_expanded =
                    render::quick_settings::ConnectivityPanel::Brightness;
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::OpenNightLight) => {
                self.quick_settings_expanded =
                    render::quick_settings::ConnectivityPanel::NightLight;
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::OpenPowerMode) => {
                self.quick_settings_expanded = render::quick_settings::ConnectivityPanel::PowerMode;
                if let Err(error) = self.power_worker.refresh() {
                    self.power_status = Some(error);
                }
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::SetPowerProfile(profile)) => {
                if let Err(error) = self.power_worker.set_profile(profile) {
                    self.power_status = Some(format!("Could not set power profile: {error}"));
                }
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::OpenLocation) => {
                self.quick_settings_expanded = render::quick_settings::ConnectivityPanel::Location;
                if self.location_sync_request_id.is_none() {
                    match self.ipc_client.request(Action::GetLocationState) {
                        Ok(request_id) => self.location_sync_request_id = Some(request_id),
                        Err(error) => {
                            eprintln!("vanta-shell: cannot refresh Location state: {error}")
                        }
                    }
                }
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::ToggleLocation) => {
                if self.location_supported {
                    match self.ipc_client.request(Action::SetLocation {
                        enabled: !self.location_enabled,
                    }) {
                        Ok(request_id) => self.location_sync_request_id = Some(request_id),
                        Err(error) => eprintln!("vanta-shell: cannot toggle Location: {error}"),
                    }
                }
            }
            Some(render::quick_settings::ControlAction::ToggleNightLight) => {
                if self.night_light_supported {
                    if let Err(error) = self.ipc_client.request(Action::SetNightLight {
                        enabled: !self.night_light_enabled,
                        temperature_kelvin: self.night_light_temperature_kelvin,
                    }) {
                        eprintln!("vanta-shell: cannot toggle Night Light: {error}");
                    }
                }
            }
            // Slider changes are submitted once, on pointer release.
            Some(render::quick_settings::ControlAction::SetNightLightTemperature(_)) => {}
            Some(render::quick_settings::ControlAction::OpenAppearance) => {
                self.quick_settings_expanded =
                    render::quick_settings::ConnectivityPanel::Appearance;
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::OpenNotifications) => {
                self.quick_settings_expanded =
                    render::quick_settings::ConnectivityPanel::Notifications;
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::SetNotificationVolumePercent(percent)) => {
                self.notification_preferences.volume_percent = percent.clamp(0, 100);
                self.notification_preferences_dirty = true;
                self.save_notification_preferences();
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::SetNotificationDurationMs(duration)) => {
                self.notification_preferences.duration_ms = duration.clamp(200, 1000);
                self.notification_preferences_dirty = true;
                self.save_notification_preferences();
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::SetAppearanceStyle(style)) => {
                self.save_appearance_preferences(
                    style,
                    self.theme.appearance_accent,
                    (self.theme.glass_intensity * 100.0 / 0.35).round() as u32,
                );
            }
            Some(render::quick_settings::ControlAction::SetAppearanceAccent(accent)) => {
                self.save_appearance_preferences(
                    self.theme.appearance_style,
                    accent,
                    (self.theme.glass_intensity * 100.0 / 0.35).round() as u32,
                );
            }
            Some(render::quick_settings::ControlAction::SetGlassIntensityPercent(percent)) => {
                self.save_appearance_preferences(
                    self.theme.appearance_style,
                    self.theme.appearance_accent,
                    percent,
                );
            }
            Some(render::quick_settings::ControlAction::SetNotificationMode(mode)) => {
                eprintln!("vanta-shell: notification mode selected: {mode:?}");
                self.notification_mode = mode;
                let target = if mode == render::quick_settings::NotificationMode::Silent
                    || self.control_state.airplane_mode
                {
                    1.0
                } else {
                    0.0
                };
                self.notification_bell_slash = self.animation_manager.retarget(
                    animation::AnimationId::NotificationBellSlash,
                    self.notification_bell_slash,
                    target,
                    Instant::now(),
                    std::time::Duration::from_millis(220),
                    animation::Easing::EaseInOutCubic,
                );

                if mode == render::quick_settings::NotificationMode::Sound {
                    notification_audio::play_notification_tone(
                        self.notification_preferences.volume_percent,
                        self.notification_preferences.duration_ms,
                    );
                }

                self.notification_preferences.mode = match mode {
                    render::quick_settings::NotificationMode::Sound => "sound",
                    render::quick_settings::NotificationMode::Silent => "silent",
                }
                .to_string();
                self.notification_preferences_dirty = true;
                self.save_notification_preferences();
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::OpenKeyboardBacklight) => {
                if self.control_state.keyboard_backlight.is_some() {
                    self.quick_settings_expanded =
                        render::quick_settings::ConnectivityPanel::KeyboardBacklight;
                    self.request_quick_settings_redraw();
                }
            }
            Some(render::quick_settings::ControlAction::OpenPower) => {
                self.quick_settings_expanded = render::quick_settings::ConnectivityPanel::Power;
                if let Err(error) = self.power_worker.refresh() {
                    self.power_status = Some(error);
                }
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::RequestPowerAction(action)) => {
                use vanta_system::power::PowerAction;

                if matches!(action, PowerAction::PowerOff | PowerAction::Reboot) {
                    self.power_confirmation = Some(action);
                } else if let Err(error) = self.power_worker.request(action) {
                    self.power_status = Some(error);
                }

                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::ConfirmPowerAction) => {
                if let Some(action) = self.power_confirmation.take() {
                    if let Err(error) = self.power_worker.request(action) {
                        self.power_status = Some(error);
                    }
                }

                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::CancelPowerAction) => {
                self.power_confirmation = None;
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::BackToControls) => {
                self.quick_settings_expanded = render::quick_settings::ConnectivityPanel::None;
                self.request_quick_settings_redraw();
            }
            Some(render::quick_settings::ControlAction::RefreshConnectivity) => {
                if let Err(error) = self.control_worker.refresh_connectivity() {
                    eprintln!("vanta-shell: cannot queue connectivity refresh: {error}");
                }
            }
            Some(
                action @ (render::quick_settings::ControlAction::ToggleWifi
                | render::quick_settings::ControlAction::ToggleBluetooth
                | render::quick_settings::ControlAction::ToggleAirplaneMode
                | render::quick_settings::ControlAction::ConnectWifi(_)
                | render::quick_settings::ControlAction::ToggleMute
                | render::quick_settings::ControlAction::SetVolumePercent(_)
                | render::quick_settings::ControlAction::SetSystemVolumePercent(_)
                | render::quick_settings::ControlAction::SetOutputVolumePercent(_)
                | render::quick_settings::ControlAction::SetSinkVolumePercent { .. }
                | render::quick_settings::ControlAction::SetSourceVolumePercent { .. }
                | render::quick_settings::ControlAction::SetSourceMuted { .. }
                | render::quick_settings::ControlAction::SetBrightnessPercent(_)
                | render::quick_settings::ControlAction::SetKeyboardBacklight(_)),
            ) => {
                // Start the visual transition before changing the optimistic state.
                if let render::quick_settings::ControlAction::SetSourceMuted {
                    source_name,
                    muted,
                } = &action
                {
                    self.start_source_mute_animation(source_name, *muted);
                }

                // Update the visible control in this event cycle.
                render::quick_settings::apply_optimistic(&mut self.control_state, action.clone());
                self.request_quick_settings_redraw();

                if let Err(error) = self.control_worker.perform(action) {
                    eprintln!("vanta-shell: cannot queue Controls action: {error}");
                }
            }
            None => {}
        }
    }
    fn open_quick_settings(&mut self, qh: &QueueHandle<Self>) {
        if self.quick_settings_visible {
            return;
        }

        let now = Instant::now();
        self.quick_settings_entrance = self.animation_manager.retarget(
            animation::AnimationId::QuickSettingsEntrance,
            0.0,
            1.0,
            now,
            Duration::from_millis(560),
            animation::Easing::EaseOutCubic,
        );

        if let Err(error) = self.control_worker.set_visible(true) {
            eprintln!("vanta-shell: cannot refresh Controls: {error}");
        }

        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("vanta-quick-settings"),
            None,
        );

        self.quick_settings_height = render::quick_settings::overview_height(&self.control_state);

        layer.set_anchor(Anchor::TOP | Anchor::RIGHT);
        layer.set_margin(8, 8, 0, 0);
        layer.set_exclusive_zone(0);
        layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
        layer.set_size(self.quick_settings_width, self.quick_settings_height);
        layer.commit();

        let pool_size =
            self.quick_settings_width as usize * self.quick_settings_height as usize * 4;
        if let Some(pool) = self.quick_settings_pool.as_mut() {
            pool.resize(pool_size)
                .expect("resize quick settings shm pool on open");
        } else {
            self.quick_settings_pool =
                Some(SlotPool::new(pool_size, &self.shm).expect("quick settings shm pool"));
        }

        self.quick_settings_first_configure = true;
        self.quick_settings_layer = Some(layer);
        self.quick_settings_visible = true;
    }

    fn close_quick_settings(&mut self) {
        if !self.quick_settings_visible {
            return;
        }

        self.animation_manager.cancel(
            &animation::AnimationId::QuickSettingsEntrance,
            Instant::now(),
        );
        self.quick_settings_entrance = 1.0;

        if let Err(error) = self.control_worker.set_visible(false) {
            eprintln!("vanta-shell: cannot pause Controls polling: {error}");
        }

        self.quick_settings_layer = None;
        self.quick_settings_visible = false;
        self.quick_settings_redraw_pending = false;
        self.quick_settings_first_configure = true;
        self.quick_settings_expanded = render::quick_settings::ConnectivityPanel::None;
        self.quick_settings_action_hovered = None;
        self.quick_settings_action_pressed = None;
        self.quick_settings_pointer_down = false;
    }

    fn refresh_calendar_clock(&mut self) {
        if self.calendar_clock_last_check.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.calendar_clock_last_check = Instant::now();

        let Some(date) = render::calendar::now() else {
            return;
        };

        let current = (
            date.year,
            date.month,
            date.day,
            date.hour,
            date.minute,
            date.second,
        );
        if self.calendar_clock_minute == Some(current) {
            return;
        }

        self.calendar_clock_minute = Some(current);

        if self.calendar_visible {
            self.request_calendar_redraw();
        }

        // Refresh the collapsed date and clock whenever the second changes.
        self.draw_panel();
    }

    fn open_calendar(&mut self, qh: &QueueHandle<Self>) {
        if self.calendar_visible {
            return;
        }

        self.calendar_tab = render::calendar::CalendarTab::Calendar;
        self.world_clock_picker_open = false;
        self.world_clock_picker_query.clear();
        self.world_clock_picker_cursor = 0;
        self.world_clock_picker_all_selected = false;
        self.world_clock_picker_selected = 0;
        self.world_clock_search_results.clear();
        self.world_clock_search_status.clear();
        if let Some(date) = render::calendar::now() {
            self.calendar_year = date.year;
            self.calendar_month = date.month;
            self.calendar_selected_day = date.day;
        }

        let now = Instant::now();
        self.calendar_entrance = self.animation_manager.retarget(
            animation::AnimationId::CalendarEntrance,
            0.0,
            1.0,
            now,
            Duration::from_millis(360),
            animation::Easing::EaseOutCubic,
        );

        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("vanta-calendar"),
            None,
        );
        layer.set_anchor(Anchor::TOP);
        layer.set_margin((BAR_H + 8) as i32, 0, 0, 0);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.set_size(self.calendar_width, self.calendar_height);
        layer.commit();

        let pool_size = self.calendar_width as usize * self.calendar_height as usize * 4;
        self.calendar_pool = Some(SlotPool::new(pool_size, &self.shm).expect("calendar shm pool"));
        self.calendar_first_configure = true;
        self.calendar_redraw_pending = false;
        self.calendar_layer = Some(layer);
        self.calendar_visible = true;
    }

    fn open_alarm_editor(&mut self) {
        self.alarm_editor_time.clear();
        self.alarm_editor_label.clear();
        self.alarm_editor_label_focused = false;
        self.alarm_editor_days = 0x7f;
        self.alarm_editor_error.clear();
        self.alarm_editor_open = true;
        self.world_clock_picker_caret_visible = true;
        self.world_clock_picker_caret_last_toggle = Instant::now();
        self.request_calendar_redraw();
    }

    fn sync_alarm_preferences(&mut self) {
        if let Err(error) = self.alarm_preferences.save() {
            eprintln!("vanta-shell: failed to save alarms: {error}");
        }
        let _ = self
            .alarm_update_sender
            .send(self.alarm_preferences.alarms.clone());
        self.request_calendar_redraw();
    }

    fn save_alarm_editor(&mut self) {
        let Some((hour, minute)) = self.alarm_editor_time.split_once(':') else {
            self.alarm_editor_error = "Enter a time as HH:MM.".to_owned();
            self.request_calendar_redraw();
            return;
        };
        let (Ok(hour), Ok(minute)) = (hour.parse::<u8>(), minute.parse::<u8>()) else {
            self.alarm_editor_error = "Enter a valid 24-hour time.".to_owned();
            self.request_calendar_redraw();
            return;
        };
        if hour >= 24 || minute >= 60 || self.alarm_editor_label.trim().is_empty() {
            self.alarm_editor_error = "Check the time and enter a label.".to_owned();
            self.request_calendar_redraw();
            return;
        }
        if self
            .alarm_preferences
            .add_with_days(
                hour,
                minute,
                &self.alarm_editor_label,
                self.alarm_editor_days,
            )
            .is_none()
        {
            self.alarm_editor_error = "Alarm limit reached (12) or label too long.".to_owned();
            self.request_calendar_redraw();
            return;
        }
        self.alarm_editor_open = false;
        self.sync_alarm_preferences();
    }

    fn handle_alarm_editor_key(
        &mut self,
        event: &smithay_client_toolkit::seat::keyboard::KeyEvent,
    ) {
        use smithay_client_toolkit::seat::keyboard::Keysym;

        match event.keysym {
            Keysym::Escape => self.alarm_editor_open = false,
            Keysym::Tab => self.alarm_editor_label_focused = !self.alarm_editor_label_focused,
            Keysym::Return | Keysym::KP_Enter => {
                self.save_alarm_editor();
                return;
            }
            Keysym::BackSpace => {
                if self.alarm_editor_label_focused {
                    self.alarm_editor_label.pop();
                } else {
                    self.alarm_editor_time.pop();
                }
            }
            Keysym::a if self.keyboard_modifiers.ctrl => {
                if self.alarm_editor_label_focused {
                    self.alarm_editor_label.clear();
                } else {
                    self.alarm_editor_time.clear();
                }
            }
            _ if !self.keyboard_modifiers.ctrl && !self.keyboard_modifiers.alt => {
                if let Some(text) = event.utf8.as_deref() {
                    for character in text.chars().filter(|c| !c.is_control()) {
                        if self.alarm_editor_label_focused {
                            if self.alarm_editor_label.chars().count() < 48 {
                                self.alarm_editor_label.push(character);
                            }
                        } else if (character.is_ascii_digit() || character == ':')
                            && self.alarm_editor_time.len() < 5
                        {
                            self.alarm_editor_time.push(character);
                        }
                    }
                }
            }
            _ => {}
        }
        self.alarm_editor_error.clear();
        self.world_clock_picker_caret_visible = true;
        self.world_clock_picker_caret_last_toggle = Instant::now();
        self.request_calendar_redraw();
    }

    fn close_calendar(&mut self) {
        if !self.calendar_visible {
            return;
        }
        self.animation_manager
            .cancel(&animation::AnimationId::CalendarEntrance, Instant::now());
        self.calendar_layer = None;
        self.calendar_visible = false;
        self.calendar_first_configure = true;
        self.calendar_redraw_pending = false;
        self.calendar_keyboard_focused = false;
        self.calendar_entrance = 0.0;
        self.calendar_pool = None;
    }

    fn draw_lock_surfaces(&mut self) {
        let font = &self.font_renderer;
        let theme = &self.theme;
        let password_len = std::str::from_utf8(&self.lock_password)
            .map(|value| value.chars().count())
            .unwrap_or(0);
        let masked = "•".repeat(password_len.min(64));
        let status = self.lock_status.clone();

        for state in &mut self.lock_surfaces {
            let (width, height) = (state.width, state.height);
            if width == 0 || height == 0 {
                continue;
            }

            let stride = (width * 4) as i32;
            let (buffer, pixels) = match state.pool.create_buffer(
                width as i32,
                height as i32,
                stride,
                wl_shm::Format::Argb8888,
            ) {
                Ok(result) => result,
                Err(error) => {
                    eprintln!("VANTA_SESSION_LOCK: redraw buffer allocation failed: {error}");
                    continue;
                }
            };

            {
                let mut canvas = render::primitives::Canvas::new(pixels, width, height);
                canvas.clear(0xFF101722);

                let card_width = width.min(520);
                let card_height = 300.min(height.saturating_sub(32));
                let x = width.saturating_sub(card_width) / 2;
                let y = height.saturating_sub(card_height) / 2;

                canvas.rounded_rect(x, y, card_width, card_height, 22, theme.dock);
                canvas.rounded_rect(
                    x + 1,
                    y + 1,
                    card_width.saturating_sub(2),
                    card_height.saturating_sub(2),
                    21,
                    theme.border,
                );

                let center = x as f32 + card_width as f32 / 2.0;
                let title = "Vanta";
                let title_width = title.chars().count() as f32 * 22.0;
                font.draw_text(
                    &mut canvas,
                    center - title_width / 2.0,
                    y as f32 + 76.0,
                    title,
                    theme.text,
                    36.0,
                );

                let subtitle = "Your session is locked";
                let subtitle_width = subtitle.chars().count() as f32 * 8.0;
                font.draw_text(
                    &mut canvas,
                    center - subtitle_width / 2.0,
                    y as f32 + 112.0,
                    subtitle,
                    theme.text_muted,
                    14.0,
                );

                let field_x = x + 36;
                let field_y = y + 145;
                let field_width = card_width.saturating_sub(72);
                canvas.rounded_rect(field_x, field_y, field_width, 48, 10, theme.surface);

                let visible_mask = if masked.is_empty() {
                    "Enter your password"
                } else {
                    &masked
                };
                font.draw_text(
                    &mut canvas,
                    field_x as f32 + 16.0,
                    field_y as f32 + 30.0,
                    visible_mask,
                    if masked.is_empty() {
                        theme.text_muted
                    } else {
                        theme.text
                    },
                    16.0,
                );

                if !status.is_empty() {
                    let status_width = status.chars().count() as f32 * 7.0;
                    font.draw_text(
                        &mut canvas,
                        center - status_width / 2.0,
                        y as f32 + 238.0,
                        &status,
                        theme.text_muted,
                        12.0,
                    );
                }
            }

            let surface = state.surface.wl_surface();
            surface.damage_buffer(0, 0, width as i32, height as i32);
            if buffer.attach_to(surface).is_ok() {
                surface.commit();
            }
        }
    }

    fn clear_lock_password(&mut self) {
        for byte in &mut self.lock_password {
            unsafe {
                std::ptr::write_volatile(byte, 0);
            }
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        self.lock_password.clear();
    }

    fn request_calendar_redraw(&mut self) {
        if self.calendar_visible {
            self.calendar_redraw_pending = true;
        }
    }

    fn flush_calendar_redraw(&mut self) {
        if self.calendar_first_configure || !self.calendar_redraw_pending {
            return;
        }
        self.calendar_redraw_pending = false;
        self.draw_calendar();
    }

    fn draw_calendar(&mut self) {
        if self.calendar_first_configure {
            return;
        }
        let timer_remaining_seconds = self.timer_remaining_seconds();
        let timer_mode = self.timer_mode;
        let stopwatch_elapsed_ms = self.stopwatch_elapsed_millis(Instant::now());
        let stopwatch_running = self.stopwatch_started_at.is_some();
        let stopwatch_laps_ms: Vec<u64> = self
            .stopwatch_laps
            .iter()
            .map(|lap| lap.as_millis().min(u64::MAX as u128) as u64)
            .collect();
        let Some(layer) = self.calendar_layer.as_ref() else {
            return;
        };
        let Some(pool) = self.calendar_pool.as_mut() else {
            return;
        };
        let Some(date) = render::calendar::now() else {
            return;
        };

        let width = self.calendar_width;
        let height = self.calendar_height;
        let stride = width as i32 * 4;
        let (buffer, canvas) = pool
            .create_buffer(
                width as i32,
                height as i32,
                stride,
                wl_shm::Format::Argb8888,
            )
            .expect("calendar shm buffer");

        {
            let mut frame = render::primitives::Canvas::new(canvas, width, height);
            frame.clear(0x00000000);
            let notifications: Vec<_> = self.calendar_notifications.iter().cloned().collect();
            render::calendar::draw(
                &mut frame,
                &self.font_renderer,
                width,
                height,
                date,
                self.calendar_tab,
                self.calendar_year,
                self.calendar_month,
                self.calendar_selected_day,
                self.calendar_entrance,
                &notifications,
                &self.world_clocks,
                &self.alarm_preferences.alarms,
                self.alarm_editor_open,
                &self.alarm_editor_time,
                &self.alarm_editor_label,
                self.alarm_editor_label_focused,
                self.alarm_editor_days,
                self.world_clock_picker_caret_visible,
                &self.alarm_editor_error,
                &self.world_clock_preferences.cities,
                self.world_clock_picker_open,
                &self.world_clock_picker_query,
                self.world_clock_picker_cursor,
                self.world_clock_picker_all_selected,
                self.world_clock_picker_caret_visible,
                self.world_clock_picker_selected,
                &self.world_clock_search_results,
                &self.world_clock_search_status,
                self.weather_snapshot.as_ref(),
                self.weather_scroll_offset,
                &self.weather_status,
                self.weather_search_open,
                &self.weather_search_query,
                self.weather_search_cursor,
                self.weather_search_all_selected,
                self.weather_search_caret_visible,
                self.weather_search_selected,
                &self.weather_search_results,
                &self.weather_search_status,
                timer_mode,
                stopwatch_elapsed_ms,
                stopwatch_running,
                &stopwatch_laps_ms,
                self.timer_duration_seconds,
                timer_remaining_seconds,
                self.timer_deadline.is_some(),
                self.timer_paused_remaining.is_some(),
                &self.theme,
            );
        }

        let surface = layer.wl_surface();
        surface.damage_buffer(0, 0, width as i32, height as i32);
        buffer.attach_to(surface).unwrap();
        layer.commit();
    }

    fn start_source_mute_animation(&mut self, source_name: &str, muted: bool) {
        let now = Instant::now();
        let id = animation::AnimationId::SourceMute(source_name.to_owned());

        let fallback_from = self
            .control_state
            .inputs
            .iter()
            .find(|input| input.name == source_name)
            .map(|input| if input.muted { 0.0 } else { 1.0 })
            .unwrap_or(if muted { 1.0 } else { 0.0 });

        let from = self.animation_manager.retarget(
            id,
            fallback_from,
            if muted { 0.0 } else { 1.0 },
            now,
            Duration::from_millis(180),
            animation::Easing::EaseOutCubic,
        );

        self.source_mute_values.insert(source_name.to_owned(), from);
    }

    fn sync_quick_settings_surface_size(&mut self) {
        let target_height =
            if self.quick_settings_expanded == render::quick_settings::ConnectivityPanel::None {
                render::quick_settings::overview_height(&self.control_state)
            } else {
                QUICK_SETTINGS_HEIGHT
            };

        if target_height == self.quick_settings_height {
            return;
        }

        self.quick_settings_height = target_height;

        if let Some(layer) = self.quick_settings_layer.as_ref() {
            layer.set_size(self.quick_settings_width, target_height);
            layer.commit();
        }

        let pool_size = self.quick_settings_width as usize * target_height as usize * 4;
        if let Some(pool) = self.quick_settings_pool.as_mut() {
            pool.resize(pool_size)
                .expect("resize quick settings shm pool");
        }

        // Wait for the layer-shell configure before drawing into the new size.
        self.quick_settings_first_configure = true;
    }

    fn request_quick_settings_redraw(&mut self) {
        if self.quick_settings_visible {
            self.sync_quick_settings_surface_size();
            self.quick_settings_redraw_pending = true;
        }
    }

    fn flush_quick_settings_redraw(&mut self) {
        if self.quick_settings_first_configure || !self.quick_settings_redraw_pending {
            return;
        }

        self.quick_settings_redraw_pending = false;

        if let Some(started) = self.quick_settings_click_started {
            eprintln!(
                "VANTA_CLICK_PROFILE: release_to_draw_start={:.2}ms",
                started.elapsed().as_secs_f64() * 1000.0,
            );
        }

        self.draw_quick_settings();
    }

    fn draw_quick_settings(&mut self) {
        if self.quick_settings_first_configure {
            return;
        }

        let Some(layer) = self.quick_settings_layer.as_ref() else {
            return;
        };
        let Some(pool) = self.quick_settings_pool.as_mut() else {
            return;
        };

        let width = self.quick_settings_width;
        let height = self.quick_settings_height;
        if width == 0 || height == 0 {
            return;
        }

        let render_started = Instant::now();
        let stride = width as i32 * 4;
        let (buffer, canvas) = pool
            .create_buffer(
                width as i32,
                height as i32,
                stride,
                wl_shm::Format::Argb8888,
            )
            .expect("quick settings shm buffer");

        static PROFILE_ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let profile_enabled =
            *PROFILE_ENABLED.get_or_init(|| std::env::var_os("VANTA_PROFILE_RENDER").is_some());

        let buffer_elapsed = profile_enabled.then(|| render_started.elapsed());
        let draw_started = profile_enabled.then(Instant::now);

        {
            let mut frame = if profile_enabled {
                render::primitives::Canvas::new_profiled(canvas, width, height)
            } else {
                render::primitives::Canvas::new(canvas, width, height)
            };
            frame.clear(0x00000000);
            render::quick_settings::draw(
                &mut frame,
                &self.font_renderer,
                width,
                height,
                &self.control_state,
                self.power_snapshot.as_ref(),
                self.power_status.as_deref(),
                self.power_confirmation,
                &self.theme,
                self.quick_settings_expanded,
                self.notification_mode,
                self.notification_bell_slash,
                self.notification_preferences.volume_percent,
                self.notification_preferences.duration_ms,
                self.quick_settings_action_hovered.clone(),
                self.quick_settings_action_pressed.clone(),
                &self.source_mute_values,
                self.night_light_supported,
                self.night_light_enabled,
                self.last_night_light_temperature_kelvin
                    .unwrap_or(self.night_light_temperature_kelvin),
                self.location_supported,
                self.location_enabled,
                self.quick_settings_entrance,
            );

            if profile_enabled {
                let primitive_profile = frame.take_profile();
                let draw_elapsed = draw_started
                    .as_ref()
                    .map(Instant::elapsed)
                    .unwrap_or_default();
                let (text_calls, text_ns) = self.font_renderer.take_draw_metrics();

                eprintln!(
                    "VANTA_RENDER_PROFILE: surface=quick_settings buffer={:.2}ms draw={:.2}ms text_calls={} text={:.2}ms",
                    buffer_elapsed.unwrap_or_default().as_secs_f64() * 1000.0,
                    draw_elapsed.as_secs_f64() * 1000.0,
                    text_calls,
                    text_ns as f64 / 1_000_000.0,
                );
                eprintln!(
                    "VANTA_PRIMITIVE_PROFILE: surface=quick_settings fill={} {:.2}ms rounded={} {:.2}ms blit={} {:.2}ms",
                    primitive_profile[0],
                    primitive_profile[1] as f64 / 1_000_000.0,
                    primitive_profile[2],
                    primitive_profile[3] as f64 / 1_000_000.0,
                    primitive_profile[4],
                    primitive_profile[5] as f64 / 1_000_000.0,
                );
            }
        }

        let render_elapsed = render_started.elapsed();
        let submit_started = Instant::now();

        let surface = layer.wl_surface();
        surface.damage_buffer(0, 0, width as i32, height as i32);
        buffer.attach_to(surface).unwrap();
        layer.commit();

        let submit_elapsed = submit_started.elapsed();

        if let Some(started) = self.quick_settings_click_started.take() {
            eprintln!(
                "VANTA_CLICK_PROFILE: render={:.2}ms submit={:.2}ms release_to_commit={:.2}ms",
                render_elapsed.as_secs_f64() * 1000.0,
                submit_elapsed.as_secs_f64() * 1000.0,
                started.elapsed().as_secs_f64() * 1000.0,
            );
        }
    }

    fn open_application_grid(&mut self, qh: &QueueHandle<Self>) {
        if self.application_grid_layer.is_some() {
            return;
        }

        if self.quick_settings_visible {
            self.close_quick_settings();
        }

        self.application_grid_query.clear();
        self.application_grid_selected = 0;
        self.application_grid_hovered = None;
        self.application_grid_keyboard_navigation = false;
        self.application_grid_keyboard_focused = false;
        self.application_grid_search_focused = true;

        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("vanta-application-grid"),
            None,
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(0);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.set_size(0, 0);
        layer.commit();

        if self.application_grid_pool.is_none() {
            let size =
                self.application_grid_width as usize * self.application_grid_height as usize * 4;
            self.application_grid_pool =
                Some(SlotPool::new(size, &self.shm).expect("application grid shm pool"));
        }

        self.application_grid_first_configure = true;
        self.application_grid_layer = Some(layer);
        self.request_application_grid_redraw();
        eprintln!("vanta-shell: application grid opened");
    }

    fn close_application_grid(&mut self) {
        self.application_grid_layer = None;
        self.application_grid_redraw_pending = false;
        self.application_grid_first_configure = true;
        self.application_grid_keyboard_focused = false;
        self.application_grid_search_focused = false;
        self.application_grid_query.clear();
        self.application_grid_selected = 0;
        self.application_grid_hovered = None;
        self.application_grid_keyboard_navigation = false;
        eprintln!("vanta-shell: application grid closed");
    }

    fn request_dock_redraw(&mut self) {
        if self.dock_layer.is_some() && !self.dock_first_configure {
            self.dock_redraw_pending = true;
        }
    }

    fn flush_dock_redraw(&mut self) {
        if !self.dock_redraw_pending {
            return;
        }
        self.dock_redraw_pending = false;
        let _ = self.draw_dock(false);
    }

    fn request_application_grid_redraw(&mut self) {
        if self.application_grid_layer.is_some() && !self.application_grid_first_configure {
            self.application_grid_redraw_pending = true;
        }
    }

    fn flush_application_grid_redraw(&mut self) {
        if !self.application_grid_redraw_pending {
            return;
        }
        self.application_grid_redraw_pending = false;
        self.draw_application_grid();
    }

    fn pinned_applications(&self) -> Vec<Application> {
        self.dock_preferences
            .pinned
            .iter()
            .filter_map(|id| {
                self.applications
                    .iter()
                    .find(|app| app.id == *id && render::dock::is_dock_application(app))
                    .cloned()
            })
            .collect()
    }

    fn filtered_applications(&self) -> Vec<Application> {
        let query = self.application_grid_query.trim().to_lowercase();
        if query.is_empty() {
            return self.applications.clone();
        }

        self.applications
            .iter()
            .filter(|application| {
                application.name.to_lowercase().contains(&query)
                    || application
                        .generic_name
                        .as_deref()
                        .is_some_and(|value| value.to_lowercase().contains(&query))
                    || application
                        .comment
                        .as_deref()
                        .is_some_and(|value| value.to_lowercase().contains(&query))
                    || application
                        .categories
                        .iter()
                        .any(|value| value.to_lowercase().contains(&query))
            })
            .cloned()
            .collect()
    }

    fn move_selected_pin(&mut self, delta: isize) {
        let applications = self.filtered_applications();
        let Some(application) = applications.get(self.application_grid_selected) else {
            return;
        };
        let id = application.id.clone();

        if self.dock_preferences.move_pin(&id, delta) {
            if let Err(error) = self.dock_preferences.save() {
                eprintln!("vanta-shell: failed to save dock order: {error}");
            }
            let _ = self.draw_dock(false);
            self.request_application_grid_redraw();
        }
    }

    fn toggle_selected_application_pin(&mut self) {
        let applications = self.filtered_applications();
        let Some(application) = applications.get(self.application_grid_selected) else {
            return;
        };

        if !render::dock::is_dock_application(application) {
            eprintln!(
                "vanta-shell: application cannot be pinned: {}",
                application.name
            );
            return;
        }

        let id = application.id.clone();
        let pinned = self.dock_preferences.toggle(&id);
        match self.dock_preferences.save() {
            Ok(()) => eprintln!(
                "vanta-shell: {} {}",
                if pinned { "pinned" } else { "unpinned" },
                id
            ),
            Err(error) => eprintln!("vanta-shell: failed to save dock preferences: {error}"),
        }
        let _ = self.draw_dock(false);
        self.request_application_grid_redraw();
    }

    fn activate_or_launch_dock_application(
        &mut self,
        application_id: &str,
        workspaces: &[vanta_ipc::OverviewWorkspaceInfo],
        active_index: u32,
    ) {
        let Some(application) = self
            .applications
            .iter()
            .find(|application| application.id == application_id)
            .cloned()
        else {
            eprintln!("vanta-shell: dock application not found: {application_id}");
            return;
        };

        let active_windows = workspaces
            .iter()
            .find(|workspace| workspace.index == active_index)
            .into_iter()
            .flat_map(|workspace| workspace.windows.iter());

        let other_windows = workspaces
            .iter()
            .filter(|workspace| workspace.index != active_index)
            .flat_map(|workspace| workspace.windows.iter());

        let window_id = active_windows
            .chain(other_windows)
            .find(|window| window_matches_application(window, &application))
            .map(|window| window.id);

        if let Some(id) = window_id {
            match self.ipc_client.request(Action::ActivateWindow { id }) {
                Ok(request_id) => {
                    self.dock_activation_request = Some((
                        request_id,
                        application_id.to_owned(),
                        DockActivationStage::Activate,
                    ));
                }
                Err(error) => {
                    eprintln!("vanta-shell: cannot activate dock window {id}: {error}");
                    self.launch_dock_application(application_id);
                }
            }
        } else {
            self.launch_dock_application(application_id);
        }
    }

    fn launch_dock_application(&self, application_id: &str) {
        let Some(application) = self
            .applications
            .iter()
            .find(|application| application.id == application_id)
        else {
            eprintln!("vanta-shell: dock application not found: {application_id}");
            return;
        };

        if let Err(error) = self.queue_application_launch(application) {
            eprintln!("vanta-shell: cannot queue dock application {application_id}: {error}");
        }
    }

    fn queue_application_launch(&self, application: &Application) -> Result<(), String> {
        self.ipc_client
            .request(Action::LaunchApplication {
                application_id: application.id.clone(),
            })
            .map(|_| ())
    }

    fn launch_grid_application(&mut self, index: usize) {
        let applications = self.filtered_applications();
        let Some(application) = applications.get(index).cloned() else {
            return;
        };
        if application.terminal {
            eprintln!(
                "vanta-shell: {} requires Vanta Terminal; launch deferred",
                application.name
            );
            return;
        }
        match self.queue_application_launch(&application) {
            Ok(()) => self.close_application_grid(),
            Err(error) => eprintln!("vanta-shell: cannot queue {}: {error}", application.id),
        }
    }

    fn draw_application_grid(&mut self) {
        let Some(layer) = self.application_grid_layer.as_ref() else {
            return;
        };

        let total_started = std::time::Instant::now();
        let stage_started = std::time::Instant::now();
        let applications = self.filtered_applications();
        let filter_ms = stage_started.elapsed().as_secs_f64() * 1000.0;
        if self.application_grid_selected >= applications.len() {
            self.application_grid_selected = applications.len().saturating_sub(1);
        }

        let stage_started = std::time::Instant::now();
        let running_application_ids: Vec<String> = applications
            .iter()
            .filter(|application| {
                application.startup_wm_class.as_ref().is_some_and(|class| {
                    self.application_instances.iter().any(|instance| {
                        instance.state == ApplicationInstanceState::Running
                            && instance
                                .startup_wm_class
                                .as_ref()
                                .is_some_and(|running_class| {
                                    running_class.eq_ignore_ascii_case(class)
                                })
                    })
                })
            })
            .map(|application| application.id.clone())
            .collect();
        let running_ms = stage_started.elapsed().as_secs_f64() * 1000.0;

        let Some(pool) = self.application_grid_pool.as_mut() else {
            return;
        };

        let width = self.application_grid_width;
        let height = self.application_grid_height;
        if width == 0 || height == 0 {
            return;
        }

        let stride = width as i32 * 4;
        let stage_started = std::time::Instant::now();
        let (buffer, canvas) = pool
            .create_buffer(
                width as i32,
                height as i32,
                stride,
                wl_shm::Format::Argb8888,
            )
            .expect("application grid shm buffer");
        let buffer_ms = stage_started.elapsed().as_secs_f64() * 1000.0;

        let stage_started = std::time::Instant::now();
        {
            let mut frame = render::primitives::Canvas::new(canvas, width, height);
            frame.clear(0x00000000);
            render::app_grid::draw(
                &mut frame,
                &mut self.application_grid_background_cache,
                &self.font_renderer,
                width,
                height,
                &applications,
                self.application_grid_selected,
                self.application_grid_hovered,
                self.application_grid_keyboard_navigation,
                &running_application_ids,
                &self.dock_preferences.pinned,
                &self.application_grid_query,
                self.application_grid_search_focused,
            );
        }
        let render_ms = stage_started.elapsed().as_secs_f64() * 1000.0;

        let stage_started = std::time::Instant::now();
        let surface = layer.wl_surface();
        surface.damage_buffer(0, 0, width as i32, height as i32);
        buffer.attach_to(surface).unwrap();
        layer.commit();
        let commit_ms = stage_started.elapsed().as_secs_f64() * 1000.0;

        eprintln!(
            "VANTA_APP_GRID_PROFILE filter={filter_ms:.2}ms running={running_ms:.2}ms buffer={buffer_ms:.2}ms render={render_ms:.2}ms commit={commit_ms:.2}ms total={:.2}ms",
            total_started.elapsed().as_secs_f64() * 1000.0
        );
    }
}

impl CompositorHandler for VantaShell {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if self
            .panel_layer
            .as_ref()
            .is_some_and(|layer| surface == layer.wl_surface())
        {
            self.draw_panel();
        } else if self
            .dock_layer
            .as_ref()
            .is_some_and(|layer| surface == layer.wl_surface())
        {
            let _ = self.draw_dock(false);
        } else if self
            .calendar_layer
            .as_ref()
            .is_some_and(|layer| surface == layer.wl_surface())
        {
            self.request_calendar_redraw();
        } else if self
            .quick_settings_layer
            .as_ref()
            .is_some_and(|layer| surface == layer.wl_surface())
        {
            self.request_quick_settings_redraw();
        } else if self
            .application_grid_layer
            .as_ref()
            .is_some_and(|layer| surface == layer.wl_surface())
        {
            self.request_application_grid_redraw();
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for VantaShell {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl SeatHandler for VantaShell {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        eprintln!(
            "VANTA_INPUT: new seat detected: {:?}",
            self.seat_state.info(&seat)
        );
    }

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        eprintln!(
            "VANTA_INPUT: capability added: {:?}, seat={:?}",
            capability,
            self.seat_state.info(&seat)
        );

        if capability == Capability::Pointer && self.pointer.is_none() {
            match self.seat_state.get_pointer(qh, &seat) {
                Ok(pointer) => {
                    eprintln!("VANTA_INPUT: pointer successfully registered");
                    self.pointer = Some(pointer);
                }
                Err(error) => eprintln!("VANTA_INPUT: pointer registration failed: {error}"),
            }
        }

        if capability == Capability::Keyboard && self.keyboard.is_none() {
            match self.seat_state.get_keyboard(qh, &seat, None) {
                Ok(keyboard) => {
                    eprintln!("VANTA_INPUT: keyboard successfully registered");
                    self.keyboard = Some(keyboard);
                }
                Err(error) => eprintln!("VANTA_INPUT: keyboard registration failed: {error}"),
            }
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        eprintln!("VANTA_INPUT: capability removed: {:?}", capability);

        if capability == Capability::Pointer {
            if let Some(pointer) = self.pointer.take() {
                pointer.release();
                eprintln!("VANTA_INPUT: pointer released");
            }
        }

        if capability == Capability::Keyboard {
            if let Some(keyboard) = self.keyboard.take() {
                keyboard.release();
                eprintln!("VANTA_INPUT: keyboard released");
            }
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for VantaShell {
    fn enter(
        &mut self,
        _: &wayland_client::Connection,
        _: &wayland_client::QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[smithay_client_toolkit::seat::keyboard::Keysym],
    ) {
        self.lock_keyboard_focused = self
            .lock_surfaces
            .iter()
            .any(|state| surface == state.surface.wl_surface());
        self.application_grid_keyboard_focused = self
            .application_grid_layer
            .as_ref()
            .is_some_and(|layer| surface == layer.wl_surface());
        self.calendar_keyboard_focused = self
            .calendar_layer
            .as_ref()
            .is_some_and(|layer| surface == layer.wl_surface());
        eprintln!(
            "VANTA_INPUT: keyboard enter; launcher_surface_match={}, calendar_surface_match={}",
            self.application_grid_keyboard_focused, self.calendar_keyboard_focused
        );
    }

    fn leave(
        &mut self,
        _: &wayland_client::Connection,
        _: &wayland_client::QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if self
            .lock_surfaces
            .iter()
            .any(|state| surface == state.surface.wl_surface())
        {
            self.lock_keyboard_focused = false;
        }
        if self
            .application_grid_layer
            .as_ref()
            .is_some_and(|layer| surface == layer.wl_surface())
        {
            self.application_grid_keyboard_focused = false;
        }
        if self
            .calendar_layer
            .as_ref()
            .is_some_and(|layer| surface == layer.wl_surface())
        {
            self.calendar_keyboard_focused = false;
        }
        eprintln!("VANTA_INPUT: keyboard focus left shell surface");
    }

    fn press_key(
        &mut self,
        _: &wayland_client::Connection,
        _: &wayland_client::QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: smithay_client_toolkit::seat::keyboard::KeyEvent,
    ) {
        use smithay_client_toolkit::seat::keyboard::Keysym;

        if self.session_lock.is_some() || !self.lock_surfaces.is_empty() {
            if self.lock_keyboard_focused {
                match event.keysym {
                    Keysym::BackSpace => {
                        if let Ok(value) = std::str::from_utf8(&self.lock_password) {
                            let mut end = value.len();
                            while end > 0 {
                                end -= 1;
                                if value.is_char_boundary(end) {
                                    break;
                                }
                            }
                            self.lock_password.truncate(end);
                        } else {
                            self.clear_lock_password();
                        }
                        self.lock_status.clear();
                        self.draw_lock_surfaces();
                    }
                    Keysym::Return | Keysym::KP_Enter => {
                        self.lock_status = "Password verification is not configured yet".to_owned();
                        self.draw_lock_surfaces();
                    }
                    _ => {
                        if !self.keyboard_modifiers.ctrl
                            && !self.keyboard_modifiers.alt
                            && !self.keyboard_modifiers.logo
                        {
                            if let Some(text) = event.utf8.as_deref() {
                                for character in text.chars().filter(|ch| !ch.is_control()) {
                                    let mut encoded = [0u8; 4];
                                    let bytes = character.encode_utf8(&mut encoded).as_bytes();
                                    if self.lock_password.len() + bytes.len() <= 256 {
                                        self.lock_password.extend_from_slice(bytes);
                                        self.lock_status.clear();
                                    }
                                }
                                self.draw_lock_surfaces();
                            }
                        }
                    }
                }
            }
            return;
        }

        self.dismiss_alarm_if_awake();

        if self.calendar_visible && (self.calendar_keyboard_focused || self.alarm_editor_open) {
            if self.alarm_editor_open {
                self.handle_alarm_editor_key(&event);
                return;
            }

            let mut redraw = false;
            let mut query_changed = false;

            match event.keysym {
                Keysym::Escape => {
                    if self.weather_search_open {
                        self.weather_search_open = false;
                        self.weather_search_query.clear();
                        self.weather_search_results.clear();
                        self.weather_search_status.clear();
                        redraw = true;
                    } else if self.world_clock_picker_open {
                        self.world_clock_picker_open = false;
                        self.world_clock_picker_query.clear();
                        self.world_clock_picker_cursor = 0;
                        self.world_clock_picker_all_selected = false;
                        self.world_clock_picker_selected = 0;
                        self.world_clock_search_results.clear();
                        self.world_clock_search_status.clear();
                        redraw = true;
                    } else {
                        self.close_calendar();
                    }
                }

                Keysym::Tab => {
                    use render::calendar::CalendarTab;

                    let current = match self.calendar_tab {
                        CalendarTab::Calendar => 0,
                        CalendarTab::WorldClock => 1,
                        CalendarTab::Alarm => 2,
                        CalendarTab::Timer => 3,
                        CalendarTab::Weather => 4,
                    };
                    let next = if self.keyboard_modifiers.shift {
                        (current + 4) % 5
                    } else {
                        (current + 1) % 5
                    };

                    self.calendar_tab = match next {
                        0 => CalendarTab::Calendar,
                        1 => CalendarTab::WorldClock,
                        2 => CalendarTab::Alarm,
                        3 => CalendarTab::Timer,
                        _ => CalendarTab::Weather,
                    };

                    if self.calendar_tab != CalendarTab::WorldClock {
                        self.world_clock_picker_open = false;
                        self.world_clock_picker_query.clear();
                        self.world_clock_picker_cursor = 0;
                        self.world_clock_picker_all_selected = false;
                        self.world_clock_picker_selected = 0;
                        self.world_clock_search_results.clear();
                        self.world_clock_search_status.clear();
                    }
                    redraw = true;
                }

                Keysym::Left | Keysym::Right
                    if self.calendar_tab == render::calendar::CalendarTab::Calendar =>
                {
                    let direction = if event.keysym == Keysym::Left { -1 } else { 1 };
                    let month = self.calendar_month as i32 + direction;

                    if month < 1 {
                        self.calendar_month = 12;
                        self.calendar_year -= 1;
                    } else if month > 12 {
                        self.calendar_month = 1;
                        self.calendar_year += 1;
                    } else {
                        self.calendar_month = month as u32;
                    }

                    self.calendar_selected_day =
                        self.calendar_selected_day
                            .min(render::calendar::days_in_month(
                                self.calendar_year,
                                self.calendar_month,
                            ));
                    redraw = true;
                }

                Keysym::Up | Keysym::Down
                    if self.calendar_tab == render::calendar::CalendarTab::Weather
                        && self.weather_search_open =>
                {
                    let count = self.weather_search_results.len();
                    if count > 0 {
                        if event.keysym == Keysym::Up {
                            self.weather_search_selected =
                                self.weather_search_selected.saturating_sub(1);
                        } else {
                            self.weather_search_selected =
                                (self.weather_search_selected + 1).min(count - 1);
                        }
                        redraw = true;
                    }
                }

                Keysym::Return | Keysym::KP_Enter
                    if self.calendar_tab == render::calendar::CalendarTab::Weather =>
                {
                    if self.weather_search_open {
                        if let Some(result) = self
                            .weather_search_results
                            .get(self.weather_search_selected)
                            .cloned()
                        {
                            let location = result.location;
                            self.weather_preferences.location = Some(location.clone());
                            if let Err(error) = self.weather_preferences.save() {
                                eprintln!("vanta-shell: failed to save weather location: {error}");
                            }
                            let _ = self
                                .weather_command_sender
                                .send(weather_worker::WeatherCommand::Select(location));
                            self.weather_search_open = false;
                            self.weather_search_query.clear();
                            self.weather_search_results.clear();
                            self.weather_search_status.clear();
                        }
                    } else {
                        self.weather_search_open = true;
                        self.weather_search_query.clear();
                        self.weather_search_cursor = 0;
                        self.weather_search_selected = 0;
                        self.weather_search_results.clear();
                        self.weather_search_status = "Start typing a city or country...".to_owned();
                    }
                    redraw = true;
                }

                Keysym::BackSpace
                    if self.calendar_tab == render::calendar::CalendarTab::Weather
                        && self.weather_search_open =>
                {
                    if self.weather_search_all_selected {
                        self.weather_search_query.clear();
                        self.weather_search_cursor = 0;
                        self.weather_search_all_selected = false;
                        query_changed = true;
                    } else if self.weather_search_cursor > 0 {
                        let mut chars: Vec<char> = self.weather_search_query.chars().collect();
                        self.weather_search_cursor -= 1;
                        chars.remove(self.weather_search_cursor);
                        self.weather_search_query = chars.into_iter().collect();
                        query_changed = true;
                    }
                    redraw = true;
                }

                Keysym::a
                    if self.calendar_tab == render::calendar::CalendarTab::Weather
                        && self.weather_search_open
                        && self.keyboard_modifiers.ctrl =>
                {
                    self.weather_search_all_selected = true;
                    self.weather_search_cursor = self.weather_search_query.chars().count();
                    redraw = true;
                }

                Keysym::Up | Keysym::Down
                    if self.calendar_tab == render::calendar::CalendarTab::WorldClock
                        && self.world_clock_picker_open =>
                {
                    let count = self.world_clock_search_results.len();
                    if count > 0 {
                        if event.keysym == Keysym::Up {
                            self.world_clock_picker_selected =
                                self.world_clock_picker_selected.saturating_sub(1);
                        } else {
                            self.world_clock_picker_selected =
                                (self.world_clock_picker_selected + 1).min(count - 1);
                        }
                        redraw = true;
                    }
                }

                Keysym::space
                    if self.calendar_tab == render::calendar::CalendarTab::WorldClock
                        && !self.world_clock_picker_open =>
                {
                    self.world_clock_picker_open = true;
                    self.world_clock_picker_query.clear();
                    self.world_clock_picker_cursor = 0;
                    self.world_clock_picker_all_selected = false;
                    self.world_clock_picker_caret_visible = true;
                    self.world_clock_picker_caret_last_toggle = Instant::now();
                    self.world_clock_picker_selected = 0;
                    query_changed = true;
                    redraw = true;
                }

                Keysym::Return | Keysym::KP_Enter
                    if self.calendar_tab == render::calendar::CalendarTab::WorldClock =>
                {
                    if !self.world_clock_picker_open {
                        self.world_clock_picker_open = true;
                        self.world_clock_picker_query.clear();
                        self.world_clock_picker_cursor = 0;
                        self.world_clock_picker_all_selected = false;
                        self.world_clock_picker_selected = 0;
                    } else {
                        if let Some(result) = self
                            .world_clock_search_results
                            .get(self.world_clock_picker_selected)
                            .cloned()
                        {
                            if self
                                .world_clock_preferences
                                .add_city(&result.display_name(), &result.timezone)
                            {
                                if let Err(error) = self.world_clock_preferences.save() {
                                    eprintln!(
                                        "vanta-shell: failed to save World Clock cities: {error}"
                                    );
                                }
                                let _ = self
                                    .world_clock_update_sender
                                    .send(self.world_clock_preferences.cities.clone());
                                self.world_clock_picker_open = false;
                                self.world_clock_picker_query.clear();
                                self.world_clock_picker_cursor = 0;
                                self.world_clock_picker_all_selected = false;
                                self.world_clock_picker_selected = 0;
                                self.world_clock_search_results.clear();
                                self.world_clock_search_status.clear();
                            }
                        }
                    }
                    redraw = true;
                }

                Keysym::c
                    if self.calendar_tab == render::calendar::CalendarTab::WorldClock
                        && self.world_clock_picker_open
                        && self.keyboard_modifiers.ctrl =>
                {
                    if self.world_clock_picker_all_selected {
                        if let Ok(mut child) = Command::new("wl-copy").stdin(Stdio::piped()).spawn()
                        {
                            if let Some(mut stdin) = child.stdin.take() {
                                let _ = stdin.write_all(self.world_clock_picker_query.as_bytes());
                            }
                            let _ = child.wait();
                        }
                    }
                }

                Keysym::x
                    if self.calendar_tab == render::calendar::CalendarTab::WorldClock
                        && self.world_clock_picker_open
                        && self.keyboard_modifiers.ctrl =>
                {
                    if self.world_clock_picker_all_selected {
                        if let Ok(mut child) = Command::new("wl-copy").stdin(Stdio::piped()).spawn()
                        {
                            if let Some(mut stdin) = child.stdin.take() {
                                let _ = stdin.write_all(self.world_clock_picker_query.as_bytes());
                            }
                            let _ = child.wait();
                        }
                        self.world_clock_picker_query.clear();
                        self.world_clock_picker_cursor = 0;
                        self.world_clock_picker_all_selected = false;
                        self.world_clock_picker_selected = 0;
                        query_changed = true;
                        redraw = true;
                    }
                }

                Keysym::v
                    if self.calendar_tab == render::calendar::CalendarTab::WorldClock
                        && self.world_clock_picker_open
                        && self.keyboard_modifiers.ctrl =>
                {
                    if let Ok(output) = Command::new("wl-paste")
                        .args(["--no-newline", "--type", "text/plain"])
                        .output()
                    {
                        if output.status.success() {
                            let pasted: String = String::from_utf8_lossy(&output.stdout)
                                .chars()
                                .filter(|c| !c.is_control())
                                .collect();
                            let mut chars: Vec<char> =
                                self.world_clock_picker_query.chars().collect();
                            if self.world_clock_picker_all_selected {
                                chars.clear();
                                self.world_clock_picker_cursor = 0;
                                self.world_clock_picker_all_selected = false;
                            }
                            self.world_clock_picker_cursor =
                                self.world_clock_picker_cursor.min(chars.len());
                            for c in pasted.chars() {
                                if chars.len() >= 64 {
                                    break;
                                }
                                let cursor = self.world_clock_picker_cursor.min(chars.len());
                                chars.insert(cursor, c);
                                self.world_clock_picker_cursor = cursor + 1;
                            }
                            self.world_clock_picker_query = chars.into_iter().collect();
                            self.world_clock_picker_selected = 0;
                            self.world_clock_picker_caret_visible = true;
                            self.world_clock_picker_caret_last_toggle = Instant::now();
                            query_changed = true;
                            redraw = true;
                        }
                    }
                }

                Keysym::a
                    if self.calendar_tab == render::calendar::CalendarTab::WorldClock
                        && self.world_clock_picker_open
                        && self.keyboard_modifiers.ctrl =>
                {
                    self.world_clock_picker_all_selected = true;
                    self.world_clock_picker_cursor = self.world_clock_picker_query.chars().count();
                    redraw = true;
                }

                Keysym::Left | Keysym::Right
                    if self.calendar_tab == render::calendar::CalendarTab::WorldClock
                        && self.world_clock_picker_open =>
                {
                    let count = self.world_clock_picker_query.chars().count();
                    if self.world_clock_picker_all_selected {
                        self.world_clock_picker_cursor = if event.keysym == Keysym::Left {
                            0
                        } else {
                            count
                        };
                        self.world_clock_picker_all_selected = false;
                    } else if event.keysym == Keysym::Left {
                        self.world_clock_picker_cursor =
                            self.world_clock_picker_cursor.saturating_sub(1);
                    } else {
                        self.world_clock_picker_cursor =
                            (self.world_clock_picker_cursor + 1).min(count);
                    }
                    redraw = true;
                }

                Keysym::Home | Keysym::End
                    if self.calendar_tab == render::calendar::CalendarTab::WorldClock
                        && self.world_clock_picker_open =>
                {
                    self.world_clock_picker_cursor = if event.keysym == Keysym::Home {
                        0
                    } else {
                        self.world_clock_picker_query.chars().count()
                    };
                    self.world_clock_picker_all_selected = false;
                    redraw = true;
                }

                Keysym::Delete
                    if self.calendar_tab == render::calendar::CalendarTab::WorldClock
                        && self.world_clock_picker_open =>
                {
                    let mut chars: Vec<char> = self.world_clock_picker_query.chars().collect();
                    if self.world_clock_picker_all_selected {
                        chars.clear();
                        self.world_clock_picker_cursor = 0;
                        self.world_clock_picker_all_selected = false;
                        query_changed = true;
                    } else if self.world_clock_picker_cursor < chars.len() {
                        chars.remove(self.world_clock_picker_cursor);
                        query_changed = true;
                    }
                    self.world_clock_picker_query = chars.into_iter().collect();
                    if query_changed {
                        self.world_clock_picker_selected = 0;
                    }
                    redraw = true;
                }

                Keysym::BackSpace
                    if self.calendar_tab == render::calendar::CalendarTab::WorldClock
                        && self.world_clock_picker_open =>
                {
                    let mut chars: Vec<char> = self.world_clock_picker_query.chars().collect();
                    if self.world_clock_picker_all_selected {
                        chars.clear();
                        self.world_clock_picker_cursor = 0;
                        self.world_clock_picker_all_selected = false;
                        query_changed = true;
                    } else if self.world_clock_picker_cursor > 0 {
                        self.world_clock_picker_cursor -= 1;
                        chars.remove(self.world_clock_picker_cursor);
                        query_changed = true;
                    }
                    self.world_clock_picker_query = chars.into_iter().collect();
                    if query_changed {
                        self.world_clock_picker_selected = 0;
                    }
                    redraw = true;
                }

                _ => {
                    if self.calendar_tab == render::calendar::CalendarTab::Weather
                        && self.weather_search_open
                        && !self.keyboard_modifiers.ctrl
                        && !self.keyboard_modifiers.alt
                    {
                        if let Some(text) = event.utf8.as_deref() {
                            let printable: String = text
                                .chars()
                                .filter(|character| !character.is_control())
                                .collect();
                            if !printable.is_empty()
                                && self.weather_search_query.chars().count() < 64
                            {
                                let mut chars: Vec<char> =
                                    self.weather_search_query.chars().collect();
                                if self.weather_search_all_selected {
                                    chars.clear();
                                    self.weather_search_cursor = 0;
                                    self.weather_search_all_selected = false;
                                }
                                self.weather_search_cursor =
                                    self.weather_search_cursor.min(chars.len());
                                for character in printable.chars() {
                                    if chars.len() >= 64 {
                                        break;
                                    }
                                    let cursor = self.weather_search_cursor.min(chars.len());
                                    chars.insert(cursor, character);
                                    self.weather_search_cursor = cursor + 1;
                                }
                                self.weather_search_query = chars.into_iter().collect();
                                self.weather_search_selected = 0;
                                query_changed = true;
                                self.weather_search_caret_visible = true;
                                redraw = true;
                            }
                        }
                    } else if self.calendar_tab == render::calendar::CalendarTab::WorldClock
                        && self.world_clock_picker_open
                        && !self.keyboard_modifiers.ctrl
                        && !self.keyboard_modifiers.alt
                    {
                        if let Some(text) = event.utf8.as_deref() {
                            let printable: String = text
                                .chars()
                                .filter(|character| !character.is_control())
                                .collect();

                            if !printable.is_empty()
                                && self.world_clock_picker_query.chars().count() < 64
                            {
                                let mut chars: Vec<char> =
                                    self.world_clock_picker_query.chars().collect();
                                if self.world_clock_picker_all_selected {
                                    chars.clear();
                                    self.world_clock_picker_cursor = 0;
                                    self.world_clock_picker_all_selected = false;
                                }
                                self.world_clock_picker_cursor =
                                    self.world_clock_picker_cursor.min(chars.len());
                                for character in printable.chars() {
                                    if chars.len() >= 64 {
                                        break;
                                    }
                                    let cursor = self.world_clock_picker_cursor.min(chars.len());
                                    chars.insert(cursor, character);
                                    self.world_clock_picker_cursor = cursor + 1;
                                }
                                self.world_clock_picker_query = chars.into_iter().collect();
                                self.world_clock_picker_selected = 0;
                                query_changed = true;
                                self.world_clock_picker_caret_visible = true;
                                self.world_clock_picker_caret_last_toggle = Instant::now();
                                redraw = true;
                            }
                        }
                    }
                }
            }

            if redraw {
                if self.weather_search_open && query_changed {
                    self.weather_search_status = if self.weather_search_query.trim().is_empty() {
                        "Start typing a city or country...".to_owned()
                    } else {
                        "Searching...".to_owned()
                    };
                    let _ =
                        self.weather_command_sender
                            .send(weather_worker::WeatherCommand::Search(
                                self.weather_search_query.clone(),
                            ));
                }
                if self.world_clock_picker_open && query_changed {
                    self.world_clock_search_status =
                        if self.world_clock_picker_query.trim().is_empty() {
                            "Start typing a city or country...".to_owned()
                        } else {
                            "Searching...".to_owned()
                        };
                    eprintln!(
                        "VANTA_WORLD_CLOCK_SEARCH: dispatch query={:?}",
                        self.world_clock_picker_query
                    );
                    if let Err(error) = self
                        .world_clock_search_request_sender
                        .send(self.world_clock_picker_query.clone())
                    {
                        eprintln!("VANTA_WORLD_CLOCK_SEARCH: dispatch failed: {error}");
                    }
                }
                self.request_calendar_redraw();
            }
            return;
        }

        eprintln!(
            "VANTA_INPUT: key event; keysym={:?}, utf8={:?}, launcher_focus={}, layer_present={}",
            event.keysym,
            event.utf8,
            self.application_grid_keyboard_focused,
            self.application_grid_layer.is_some()
        );

        if !self.application_grid_keyboard_focused || self.application_grid_layer.is_none() {
            eprintln!("VANTA_INPUT: key event ignored by launcher focus guard");
            return;
        }

        let count = self.filtered_applications().len().min(16);
        let columns = 4usize;

        if self.keyboard_modifiers.ctrl {
            match event.keysym {
                Keysym::p | Keysym::P => {
                    self.application_grid_keyboard_navigation = true;
                    self.application_grid_search_focused = false;
                    self.application_grid_hovered = None;
                    self.request_application_grid_redraw();
                    self.toggle_selected_application_pin();
                    return;
                }
                Keysym::Left => {
                    self.application_grid_keyboard_navigation = true;
                    self.application_grid_search_focused = false;
                    self.application_grid_hovered = None;
                    self.request_application_grid_redraw();
                    self.move_selected_pin(-1);
                    return;
                }
                Keysym::Right => {
                    self.application_grid_keyboard_navigation = true;
                    self.application_grid_search_focused = false;
                    self.application_grid_hovered = None;
                    self.request_application_grid_redraw();
                    self.move_selected_pin(1);
                    return;
                }
                _ => {}
            }
        }

        match event.keysym {
            Keysym::Escape => self.close_application_grid(),

            Keysym::BackSpace => {
                if !self.application_grid_query.is_empty() {
                    self.application_grid_query.pop();
                    self.application_grid_selected = 0;
                    self.application_grid_hovered = None;
                    self.application_grid_keyboard_navigation = false;
                    self.application_grid_search_focused = true;
                    self.request_application_grid_redraw();
                }
            }

            Keysym::Return => {
                self.application_grid_keyboard_navigation = true;
                self.application_grid_search_focused = false;
                self.application_grid_hovered = None;
                self.request_application_grid_redraw();
                self.launch_grid_application(self.application_grid_selected);
            }

            Keysym::Left if count > 0 => {
                self.application_grid_keyboard_navigation = true;
                self.application_grid_search_focused = false;
                self.application_grid_hovered = None;
                self.application_grid_selected = self.application_grid_selected.saturating_sub(1);
                self.request_application_grid_redraw();
            }

            Keysym::Right if count > 0 => {
                self.application_grid_keyboard_navigation = true;
                self.application_grid_search_focused = false;
                self.application_grid_hovered = None;
                self.application_grid_selected =
                    (self.application_grid_selected + 1).min(count - 1);
                self.request_application_grid_redraw();
            }

            Keysym::Up if count > 0 => {
                self.application_grid_keyboard_navigation = true;
                self.application_grid_search_focused = false;
                self.application_grid_hovered = None;
                self.application_grid_selected =
                    self.application_grid_selected.saturating_sub(columns);
                self.request_application_grid_redraw();
            }

            Keysym::Down if count > 0 => {
                self.application_grid_keyboard_navigation = true;
                self.application_grid_search_focused = false;
                self.application_grid_hovered = None;
                self.application_grid_selected =
                    (self.application_grid_selected + columns).min(count - 1);
                self.request_application_grid_redraw();
            }

            _ => {
                if let Some(text) = event.utf8.as_deref() {
                    let printable: String = text.chars().filter(|ch| !ch.is_control()).collect();

                    if !printable.is_empty()
                        && self.application_grid_query.len() + printable.len() <= 96
                    {
                        self.application_grid_query.push_str(&printable);
                        self.application_grid_selected = 0;
                        self.application_grid_hovered = None;
                        self.application_grid_keyboard_navigation = false;
                        self.application_grid_search_focused = true;
                        self.request_application_grid_redraw();
                    }
                }
            }
        }
    }

    fn repeat_key(
        &mut self,
        _: &wayland_client::Connection,
        _: &wayland_client::QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: smithay_client_toolkit::seat::keyboard::KeyEvent,
    ) {
        if self.session_lock.is_some() || !self.lock_surfaces.is_empty() {
            return;
        }
    }

    fn release_key(
        &mut self,
        _: &wayland_client::Connection,
        _: &wayland_client::QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: smithay_client_toolkit::seat::keyboard::KeyEvent,
    ) {
        if self.session_lock.is_some() || !self.lock_surfaces.is_empty() {
            return;
        }
    }

    fn update_modifiers(
        &mut self,
        _: &wayland_client::Connection,
        _: &wayland_client::QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: smithay_client_toolkit::seat::keyboard::Modifiers,
        _: smithay_client_toolkit::seat::keyboard::RawModifiers,
        _: u32,
    ) {
        self.keyboard_modifiers = modifiers;
    }
}

impl PointerHandler for VantaShell {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            if matches!(&event.kind, PointerEventKind::Press { .. }) {
                self.dismiss_alarm_if_awake();
            }

            // A click is valid only when its left-button press began on this surface.
            let left_release_matches_press = match &event.kind {
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => {
                    self.left_button_pressed_surface = Some(event.surface.clone());
                    false
                }
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } => self
                    .left_button_pressed_surface
                    .take()
                    .is_some_and(|surface| surface == event.surface),
                _ => false,
            };

            // Track Controls hover before filtering for click events.
            let is_panel_surface = self
                .panel_layer
                .as_ref()
                .is_some_and(|layer| &event.surface == layer.wl_surface());

            if is_panel_surface {
                match &event.kind {
                    PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. }
                        if !self.panel_revealed =>
                    {
                        self.panel_revealed = true;
                        if let Some(layer) = self.panel_layer.as_ref() {
                            layer.set_size(0, BAR_H);
                            layer.commit();
                        }
                    }
                    PointerEventKind::Leave { .. } => {
                        self.controls_hovered = false;
                    }
                    _ => {}
                }

                let hovered = match &event.kind {
                    PointerEventKind::Leave { .. } => false,
                    PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                        render::panel::quick_settings_hit_test(
                            self.panel_width,
                            self.panel_height,
                            event.position.0,
                            event.position.1,
                        )
                    }
                    _ => self.controls_hovered,
                };

                if hovered != self.controls_hovered {
                    self.controls_hovered = hovered;
                    self.draw_panel();
                }
            }

            let is_dock_surface = self
                .dock_layer
                .as_ref()
                .is_some_and(|layer| &event.surface == layer.wl_surface());

            if is_dock_surface && matches!(&event.kind, PointerEventKind::Enter { .. }) {
                if let Err(error) = self.ipc_client.request(Action::ListMinimizedWindows) {
                    eprintln!("vanta-shell: minimized-window refresh failed: {error}");
                }
            }

            let is_quick_settings_surface = self
                .quick_settings_layer
                .as_ref()
                .is_some_and(|layer| &event.surface == layer.wl_surface());

            let is_calendar_surface = self
                .calendar_layer
                .as_ref()
                .is_some_and(|layer| &event.surface == layer.wl_surface());

            let is_grid_surface = self
                .application_grid_layer
                .as_ref()
                .is_some_and(|layer| &event.surface == layer.wl_surface());

            let (x, y) = event.position;

            if is_quick_settings_surface {
                let next_action_hovered = match &event.kind {
                    PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                        render::quick_settings::hit_test(
                            self.quick_settings_width,
                            self.quick_settings_height,
                            x,
                            y,
                            self.quick_settings_expanded,
                            &self.control_state,
                            self.power_snapshot.as_ref(),
                            self.power_confirmation,
                        )
                    }
                    PointerEventKind::Leave { .. } => None,
                    _ => self.quick_settings_action_hovered.clone(),
                };

                if next_action_hovered != self.quick_settings_action_hovered {
                    self.quick_settings_action_hovered = next_action_hovered.clone();
                    self.request_quick_settings_redraw();
                }

                let next_action_pressed = match &event.kind {
                    PointerEventKind::Press {
                        button: BTN_LEFT, ..
                    } => {
                        self.quick_settings_pointer_down = true;
                        render::quick_settings::hit_test(
                            self.quick_settings_width,
                            self.quick_settings_height,
                            x,
                            y,
                            self.quick_settings_expanded,
                            &self.control_state,
                            self.power_snapshot.as_ref(),
                            self.power_confirmation,
                        )
                    }
                    PointerEventKind::Motion { .. } if self.quick_settings_pointer_down => {
                        next_action_hovered.clone()
                    }
                    PointerEventKind::Leave { .. } => None,
                    _ => self.quick_settings_action_pressed.clone(),
                };

                if next_action_pressed != self.quick_settings_action_pressed {
                    self.quick_settings_action_pressed = next_action_pressed;
                    self.request_quick_settings_redraw();
                }

                match &event.kind {
                    PointerEventKind::Press {
                        button: BTN_LEFT, ..
                    } => match self.quick_settings_action_pressed.clone() {
                        Some(
                            render::quick_settings::ControlAction::SetVolumePercent(_)
                            | render::quick_settings::ControlAction::SetSystemVolumePercent(_),
                        ) => {
                            self.volume_slider_dragging = true;
                            self.last_volume_slider_percent = None;
                            self.update_volume_slider(x);
                        }
                        Some(render::quick_settings::ControlAction::SetOutputVolumePercent(_)) => {
                            self.output_volume_slider_dragging = true;
                            self.last_output_volume_slider_percent = None;
                            self.update_output_volume_slider(x);
                        }
                        Some(render::quick_settings::ControlAction::SetSinkVolumePercent {
                            sink_name,
                            ..
                        }) => {
                            self.sink_volume_slider_dragging = Some(sink_name);
                            self.last_sink_volume_slider_percent = None;
                            self.update_sink_volume_slider(x);
                        }
                        Some(render::quick_settings::ControlAction::SetSourceVolumePercent {
                            source_name,
                            ..
                        }) => {
                            self.source_volume_slider_dragging = Some(source_name);
                            self.last_source_volume_slider_percent = None;
                            self.update_source_volume_slider(x);
                        }
                        Some(
                            render::quick_settings::ControlAction::SetNotificationVolumePercent(_),
                        ) => {
                            self.notification_volume_slider_dragging = true;
                            self.update_notification_volume_slider(x);
                        }
                        Some(render::quick_settings::ControlAction::SetNotificationDurationMs(
                            _,
                        )) => {
                            self.notification_duration_slider_dragging = true;
                            self.update_notification_duration_slider(x);
                        }
                        Some(render::quick_settings::ControlAction::SetBrightnessPercent(_)) => {
                            self.brightness_slider_dragging = true;
                            self.last_brightness_slider_percent = None;
                            self.update_brightness_slider(x);
                        }
                        Some(render::quick_settings::ControlAction::SetNightLightTemperature(
                            _,
                        )) => {
                            self.night_light_slider_dragging = true;
                            self.last_night_light_temperature_kelvin = None;
                            self.update_night_light_slider(x);
                        }
                        _ => {}
                    },
                    PointerEventKind::Motion { .. } if self.volume_slider_dragging => {
                        self.update_volume_slider(x);
                    }
                    PointerEventKind::Motion { .. } if self.output_volume_slider_dragging => {
                        self.update_output_volume_slider(x);
                    }
                    PointerEventKind::Motion { .. }
                        if self.sink_volume_slider_dragging.is_some() =>
                    {
                        self.update_sink_volume_slider(x);
                    }
                    PointerEventKind::Motion { .. }
                        if self.source_volume_slider_dragging.is_some() =>
                    {
                        self.update_source_volume_slider(x);
                    }
                    PointerEventKind::Motion { .. } if self.notification_volume_slider_dragging => {
                        self.update_notification_volume_slider(x);
                    }
                    PointerEventKind::Motion { .. }
                        if self.notification_duration_slider_dragging =>
                    {
                        self.update_notification_duration_slider(x);
                    }
                    PointerEventKind::Motion { .. } if self.brightness_slider_dragging => {
                        self.update_brightness_slider(x);
                    }
                    PointerEventKind::Motion { .. } if self.night_light_slider_dragging => {
                        self.update_night_light_slider(x);
                    }
                    _ => {}
                }
            }

            if matches!(
                &event.kind,
                PointerEventKind::Release {
                    button: BTN_LEFT,
                    ..
                }
            ) {
                if self.quick_settings_pointer_down || self.quick_settings_action_pressed.is_some()
                {
                    self.quick_settings_pointer_down = false;
                    self.quick_settings_action_pressed = None;
                    self.request_quick_settings_redraw();
                }

                if self.output_volume_slider_dragging {
                    if let Some(percent) = self.last_output_volume_slider_percent {
                        let action =
                            render::quick_settings::ControlAction::SetOutputVolumePercent(percent);
                        if let Err(error) = self.control_worker.perform(action) {
                            eprintln!("vanta-shell: cannot queue output-volume update: {error}");
                        }
                    }
                }

                if self.brightness_slider_dragging {
                    if let Some(percent) = self.last_brightness_slider_percent {
                        let action =
                            render::quick_settings::ControlAction::SetBrightnessPercent(percent);
                        if let Err(error) = self.control_worker.perform(action) {
                            eprintln!("vanta-shell: cannot queue brightness update: {error}");
                        }
                    }
                }

                if self.night_light_slider_dragging {
                    if self.night_light_supported {
                        if let Some(temperature_kelvin) = self.last_night_light_temperature_kelvin {
                            if let Err(error) = self.ipc_client.request(Action::SetNightLight {
                                enabled: self.night_light_enabled,
                                temperature_kelvin,
                            }) {
                                eprintln!(
                                    "vanta-shell: cannot set Night Light temperature: {error}"
                                );
                            }
                        }
                    }
                }

                self.night_light_slider_dragging = false;
                self.volume_slider_dragging = false;
                self.last_volume_slider_percent = None;
                self.output_volume_slider_dragging = false;
                self.last_output_volume_slider_percent = None;
                self.sink_volume_slider_dragging = None;
                self.last_sink_volume_slider_percent = None;
                self.source_volume_slider_dragging = None;
                self.last_source_volume_slider_percent = None;
                self.notification_volume_slider_dragging = false;
                self.notification_duration_slider_dragging = false;
                self.save_notification_preferences();
                self.brightness_slider_dragging = false;
                self.last_brightness_slider_percent = None;
            }

            // The weather timeline supports touchpad horizontal scrolling and
            // vertical mouse-wheel scrolling as a fallback.
            if is_calendar_surface
                && self.calendar_tab == render::calendar::CalendarTab::Weather
                && !self.weather_search_open
            {
                if let PointerEventKind::Axis {
                    horizontal,
                    vertical,
                    ..
                } = &event.kind
                {
                    if render::calendar::weather_timeline_contains(x, y) {
                        let delta = if horizontal.absolute.abs() > 0.01 {
                            horizontal.absolute
                        } else if vertical.absolute.abs() > 0.01 {
                            vertical.absolute
                        } else if horizontal.value120 != 0 {
                            horizontal.value120 as f64 / 120.0 * 48.0
                        } else {
                            vertical.value120 as f64 / 120.0 * 48.0
                        };

                        if delta.abs() > 0.01 {
                            let max_scroll = self
                                .weather_snapshot
                                .as_ref()
                                .map(|snapshot| {
                                    let remaining = snapshot
                                        .hours
                                        .len()
                                        .saturating_sub(snapshot.current_hour_index());
                                    (remaining as f64 * 94.0 - 384.0).max(0.0)
                                })
                                .unwrap_or(0.0);
                            let next = (self.weather_scroll_offset + delta).clamp(0.0, max_scroll);

                            if (next - self.weather_scroll_offset).abs() > 0.01 {
                                self.weather_scroll_offset = next;
                                self.request_calendar_redraw();
                            }
                        }
                    }
                }
            }

            // Application grid hover tracking.
            if is_grid_surface {
                let pointer_event = matches!(
                    &event.kind,
                    PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. }
                );
                let next_hovered = match &event.kind {
                    PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                        let application_count = if self.application_grid_query.trim().is_empty() {
                            self.applications.len()
                        } else {
                            self.filtered_applications().len()
                        };

                        render::app_grid::application_at(
                            self.application_grid_width,
                            self.application_grid_height,
                            application_count,
                            x,
                            y,
                        )
                    }
                    PointerEventKind::Leave { .. } => None,
                    _ => self.application_grid_hovered,
                };

                let mode_changed = pointer_event && self.application_grid_keyboard_navigation;
                if pointer_event {
                    self.application_grid_keyboard_navigation = false;
                }
                if next_hovered != self.application_grid_hovered || mode_changed {
                    self.application_grid_hovered = next_hovered;
                    self.request_application_grid_redraw();
                }
            }

            let PointerEventKind::Release {
                button: BTN_LEFT, ..
            } = event.kind
            else {
                continue;
            };

            if !left_release_matches_press {
                continue;
            }

            // Calendar overlay: month navigation and day selection.
            if is_calendar_surface {
                if self.alarm_editor_open {
                    match render::calendar::alarm_editor_action_hit_test(x, y) {
                        Some(render::calendar::AlarmEditorAction::FocusTime) => {
                            self.alarm_editor_label_focused = false;
                            self.world_clock_picker_caret_visible = true;
                            self.world_clock_picker_caret_last_toggle = Instant::now();
                        }
                        Some(render::calendar::AlarmEditorAction::FocusLabel) => {
                            self.alarm_editor_label_focused = true;
                            self.world_clock_picker_caret_visible = true;
                            self.world_clock_picker_caret_last_toggle = Instant::now();
                        }
                        Some(render::calendar::AlarmEditorAction::ToggleDay(index)) => {
                            self.alarm_editor_days ^= 1 << index;
                            self.alarm_editor_error.clear();
                        }
                        Some(render::calendar::AlarmEditorAction::Save) => {
                            self.save_alarm_editor();
                        }
                        Some(render::calendar::AlarmEditorAction::Cancel) => {
                            self.alarm_editor_open = false;
                            self.alarm_editor_error.clear();
                            self.request_calendar_redraw();
                        }
                        None => {}
                    }
                    self.request_calendar_redraw();
                    continue;
                }

                if let Some(tab) = render::calendar::tab_hit_test(x, y) {
                    eprintln!("VANTA_CALENDAR_TAB: selected={tab:?} x={x:.1} y={y:.1}");
                    self.calendar_tab = tab;
                    self.request_calendar_redraw();
                    continue;
                }
                if self.calendar_tab == render::calendar::CalendarTab::Alarm {
                    if let Some(action) = render::calendar::alarm_action_hit_test(
                        x,
                        y,
                        self.alarm_preferences.alarms.len(),
                    ) {
                        match action {
                            render::calendar::AlarmAction::Add => self.open_alarm_editor(),
                            render::calendar::AlarmAction::Toggle(index) => {
                                if self.alarm_preferences.toggle(index) {
                                    self.sync_alarm_preferences();
                                }
                            }
                            render::calendar::AlarmAction::Remove(index) => {
                                if self.alarm_preferences.remove(index) {
                                    self.sync_alarm_preferences();
                                }
                            }
                        }
                        self.request_calendar_redraw();
                        continue;
                    }
                }

                if self.calendar_tab == render::calendar::CalendarTab::WorldClock {
                    let available_count = self.world_clock_search_results.len();
                    if let Some(action) = render::calendar::world_clock_action_hit_test(
                        x,
                        y,
                        self.world_clock_preferences.cities.len(),
                        available_count,
                        self.world_clock_picker_selected,
                        self.world_clock_picker_open,
                    ) {
                        match action {
                            render::calendar::WorldClockAction::TogglePicker => {
                                self.world_clock_picker_open = !self.world_clock_picker_open;
                                self.world_clock_picker_query.clear();
                                self.world_clock_picker_cursor = 0;
                                self.world_clock_picker_all_selected = false;
                                self.world_clock_picker_selected = 0;
                                self.world_clock_search_results.clear();
                                self.world_clock_search_status.clear();
                                if self.world_clock_picker_open {
                                    self.world_clock_search_status =
                                        "Start typing a city or country...".to_owned();
                                }
                            }
                            render::calendar::WorldClockAction::Add(row) => {
                                if let Some(result) =
                                    self.world_clock_search_results.get(row).cloned()
                                {
                                    if self
                                        .world_clock_preferences
                                        .add_city(&result.display_name(), &result.timezone)
                                    {
                                        if let Err(error) = self.world_clock_preferences.save() {
                                            eprintln!(
                                                "vanta-shell: failed to save World Clock cities: {error}"
                                            );
                                        }
                                        let _ = self
                                            .world_clock_update_sender
                                            .send(self.world_clock_preferences.cities.clone());
                                        self.world_clock_picker_open = false;
                                        self.world_clock_picker_query.clear();
                                        self.world_clock_picker_cursor = 0;
                                        self.world_clock_picker_all_selected = false;
                                        self.world_clock_picker_selected = 0;
                                        self.world_clock_search_results.clear();
                                        self.world_clock_search_status.clear();
                                    }
                                }
                            }
                            render::calendar::WorldClockAction::Remove(index) => {
                                self.world_clock_preferences.remove_city(index);
                                if let Err(error) = self.world_clock_preferences.save() {
                                    eprintln!(
                                        "vanta-shell: failed to save World Clock cities: {error}"
                                    );
                                }
                                let _ = self
                                    .world_clock_update_sender
                                    .send(self.world_clock_preferences.cities.clone());
                            }
                        }
                        self.request_calendar_redraw();
                        continue;
                    }
                }

                if self.calendar_tab == render::calendar::CalendarTab::Weather {
                    if let Some(action) = render::calendar::weather_action_hit_test(
                        x,
                        y,
                        self.weather_search_results.len(),
                        self.weather_search_selected,
                        self.weather_search_open,
                    ) {
                        match action {
                            render::calendar::WeatherAction::TogglePicker => {
                                if self.weather_search_open {
                                    self.weather_search_open = false;
                                    self.weather_search_query.clear();
                                    self.weather_search_results.clear();
                                    self.weather_search_status.clear();
                                } else {
                                    self.weather_search_open = true;
                                    self.weather_search_query.clear();
                                    self.weather_search_cursor = 0;
                                    self.weather_search_all_selected = false;
                                    self.weather_search_selected = 0;
                                    self.weather_search_results.clear();
                                    self.weather_search_status =
                                        "Start typing a city or country...".to_owned();
                                }
                            }
                            render::calendar::WeatherAction::Select(index) => {
                                if let Some(result) =
                                    self.weather_search_results.get(index).cloned()
                                {
                                    let location = result.location;
                                    self.weather_scroll_offset = 0.0;
                                    self.weather_preferences.location = Some(location.clone());
                                    if let Err(error) = self.weather_preferences.save() {
                                        eprintln!(
                                            "vanta-shell: failed to save weather location: {error}"
                                        );
                                    }
                                    let _ = self
                                        .weather_command_sender
                                        .send(weather_worker::WeatherCommand::Select(location));
                                    self.weather_search_open = false;
                                    self.weather_search_query.clear();
                                    self.weather_search_results.clear();
                                    self.weather_search_status.clear();
                                }
                            }
                            render::calendar::WeatherAction::Refresh => {
                                let _ = self
                                    .weather_command_sender
                                    .send(weather_worker::WeatherCommand::Refresh);
                            }
                        }
                        self.request_calendar_redraw();
                        continue;
                    }
                }

                if self.calendar_tab == render::calendar::CalendarTab::Timer {
                    if let Some(action) =
                        render::calendar::timer_action_hit_test(x, y, self.timer_mode)
                    {
                        self.handle_timer_action(action);
                        self.request_calendar_redraw();
                    }
                    continue;
                }

                eprintln!(
                    "VANTA_CALENDAR_CLICK: x={x:.1} y={y:.1} month={} year={} hit={:?}",
                    self.calendar_month,
                    self.calendar_year,
                    render::calendar::month_hit_test(x, y)
                );

                if let Some(direction) = render::calendar::month_hit_test(x, y) {
                    let month = self.calendar_month as i32 + direction;
                    if month < 1 {
                        self.calendar_month = 12;
                        self.calendar_year -= 1;
                    } else if month > 12 {
                        self.calendar_month = 1;
                        self.calendar_year += 1;
                    } else {
                        self.calendar_month = month as u32;
                    }

                    self.calendar_selected_day =
                        self.calendar_selected_day
                            .min(render::calendar::days_in_month(
                                self.calendar_year,
                                self.calendar_month,
                            ));
                    self.request_calendar_redraw();
                } else if let Some(day) =
                    render::calendar::day_hit_test(x, y, self.calendar_year, self.calendar_month)
                {
                    self.calendar_selected_day = day;
                    self.request_calendar_redraw();
                }
                continue;
            }

            let panel_surface = self
                .panel_layer
                .as_ref()
                .is_some_and(|layer| &event.surface == layer.wl_surface());

            let date_label = render::calendar::date_label();
            let date_clicked = panel_surface
                && render::panel::date_hit_test(
                    self.panel_width,
                    self.panel_height,
                    &self.font_renderer,
                    &date_label,
                    self.workspace_count,
                    self.active_workspace,
                    self.power_snapshot.as_ref(),
                    x,
                    y,
                );

            // Dismiss on outside click, while preserving the underlying click.
            if self.calendar_visible {
                self.close_calendar();
                if date_clicked {
                    continue;
                }
            }

            // Application grid overlay.
            if self
                .application_grid_layer
                .as_ref()
                .is_some_and(|layer| &event.surface == layer.wl_surface())
            {
                if !render::app_grid::point_inside_panel(
                    self.application_grid_width,
                    self.application_grid_height,
                    x,
                    y,
                ) {
                    let panel = render::app_grid::panel_geometry(
                        self.application_grid_width,
                        self.application_grid_height,
                        0,
                    );
                    eprintln!(
                        "VANTA_GRID_DISMISS: pointer=({x:.1},{y:.1}) surface={}x{} panel={panel:?}",
                        self.application_grid_width, self.application_grid_height,
                    );
                    self.close_application_grid();
                } else {
                    let applications = self.filtered_applications();
                    let search_clicked = render::app_grid::panel_geometry(
                        self.application_grid_width,
                        self.application_grid_height,
                        applications.len(),
                    )
                    .is_some_and(|panel| {
                        x >= panel.search_x as f64
                            && x < (panel.search_x + panel.search_width) as f64
                            && y >= panel.search_y as f64
                            && y < (panel.search_y + 44) as f64
                    });

                    if search_clicked {
                        self.application_grid_search_focused = true;
                        self.application_grid_keyboard_navigation = false;
                        self.application_grid_hovered = None;
                        self.request_application_grid_redraw();
                        continue;
                    }

                    if let Some(index) = render::app_grid::application_at(
                        self.application_grid_width,
                        self.application_grid_height,
                        applications.len(),
                        x,
                        y,
                    ) {
                        if index < 16 {
                            self.application_grid_selected = index;
                            self.application_grid_search_focused = false;
                            self.application_grid_keyboard_navigation = false;
                            self.application_grid_hovered = Some(index);
                            self.launch_grid_application(index);
                        }
                    }
                }
                continue;
            }

            // Quick Settings controls.
            if self
                .quick_settings_layer
                .as_ref()
                .is_some_and(|layer| &event.surface == layer.wl_surface())
            {
                let action = render::quick_settings::hit_test(
                    self.quick_settings_width,
                    self.quick_settings_height,
                    x,
                    y,
                    self.quick_settings_expanded,
                    &self.control_state,
                    self.power_snapshot.as_ref(),
                    self.power_confirmation,
                );

                if matches!(
                    &action,
                    Some(
                        render::quick_settings::ControlAction::OpenWifiDetails
                            | render::quick_settings::ControlAction::OpenBluetoothDetails
                            | render::quick_settings::ControlAction::OpenEthernetDetails
                            | render::quick_settings::ControlAction::OpenBrightness
                            | render::quick_settings::ControlAction::OpenAppearance
                            | render::quick_settings::ControlAction::OpenNotifications
                            | render::quick_settings::ControlAction::SetNotificationMode(_)
                            | render::quick_settings::ControlAction::SetAppearanceStyle(_)
                            | render::quick_settings::ControlAction::SetAppearanceAccent(_)
                            | render::quick_settings::ControlAction::SetGlassIntensityPercent(_)
                            | render::quick_settings::ControlAction::OpenKeyboardBacklight
                            | render::quick_settings::ControlAction::OpenPower
                            | render::quick_settings::ControlAction::BackToControls
                            | render::quick_settings::ControlAction::ToggleWifi
                            | render::quick_settings::ControlAction::ToggleBluetooth
                            | render::quick_settings::ControlAction::ToggleAirplaneMode
                            | render::quick_settings::ControlAction::ToggleMute
                            | render::quick_settings::ControlAction::SetKeyboardBacklight(_)
                    )
                ) {
                    self.quick_settings_click_started = Some(Instant::now());
                }

                self.handle_quick_settings_action(action);
                continue;
            }

            // Panel Controls button.
            if panel_surface {
                if date_clicked {
                    self.open_calendar(qh);
                    continue;
                }

                if render::panel::workspace_hit_test(
                    self.panel_width,
                    self.panel_height,
                    &self.font_renderer,
                    self.workspace_count,
                    self.active_workspace,
                    x,
                    y,
                ) {
                    if self.quick_settings_visible {
                        self.close_quick_settings();
                    }

                    if let Err(error) = self.ipc_client.request(Action::ToggleOverview) {
                        eprintln!("vanta-shell: could not toggle Overview: {error}");
                    }
                    continue;
                }

                if render::panel::quick_settings_hit_test(self.panel_width, self.panel_height, x, y)
                {
                    if self.quick_settings_visible {
                        self.close_quick_settings();
                    } else {
                        self.open_quick_settings(qh);
                    }
                }
                continue;
            }

            // Dock and minimized-window cards share one full-width bottom surface.
            let Some(layer) = self.dock_layer.as_ref() else {
                continue;
            };

            if &event.surface != layer.wl_surface() {
                continue;
            }

            // Activate an existing application window, or launch the app if none exists.
            let pinned_applications = self.pinned_applications();
            if let Some(index) =
                render::dock::dock_application_at(x, y, &pinned_applications, self.dock_width)
            {
                if let Some(application) = pinned_applications.get(index) {
                    let application_id = application.id.clone();

                    match self.ipc_client.request(Action::GetOverviewData) {
                        Ok(request_id) => {
                            self.dock_activation_request =
                                Some((request_id, application_id, DockActivationStage::Inspect));
                        }
                        Err(error) => {
                            eprintln!(
                                "vanta-shell: cannot inspect windows for dock application                                  {application_id}: {error}"
                            );
                            self.launch_dock_application(&application_id);
                        }
                    }
                }

                continue;
            }

            // Application-grid launcher icon.
            if render::dock::application_grid_icon_at(x, y, &pinned_applications, self.dock_width) {
                if self.application_grid_layer.is_some() {
                    self.close_application_grid();
                } else {
                    self.open_application_grid(qh);
                }
                continue;
            }

            // Only process clicks below this point.
            if let Some(id) = render::dock::minimized_window_at(
                self.dock_width,
                self.dock_height,
                &self.minimized_windows,
                &self.applications,
                x,
                y,
            ) {
                if let Err(error) = self.ipc_client.request(Action::RestoreWindow { id }) {
                    eprintln!("vanta-shell: restore request failed: {error}");
                } else if let Err(error) = self.ipc_client.request(Action::ListMinimizedWindows) {
                    eprintln!("vanta-shell: minimized-window refresh failed: {error}");
                }

                continue;
            }

            if let Some(index) = render::dock::workspace_at(
                self.dock_width,
                self.dock_height,
                self.workspace_count,
                &self.applications,
                x,
                y,
            ) {
                if index != self.active_workspace {
                    if let Err(error) = self.ipc_client.request(Action::SwitchWorkspace { index }) {
                        eprintln!("vanta-shell: workspace switch request failed: {error}");
                    }
                }
            }
        }
    }
}

impl LayerShellHandler for VantaShell {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if self
            .panel_layer
            .as_ref()
            .is_some_and(|current| current == layer)
        {
            self.panel_layer = None;
            self.exit = true;
        } else if self
            .dock_layer
            .as_ref()
            .is_some_and(|current| current == layer)
        {
            self.dock_layer = None;
            eprintln!("vanta-shell: dock surface closed");
        } else if self
            .notification_layer
            .as_ref()
            .is_some_and(|current| current == layer)
        {
            self.notification_layer = None;
            eprintln!("vanta-shell: notification surface closed");
        } else if self
            .calendar_layer
            .as_ref()
            .is_some_and(|current| current == layer)
        {
            self.close_calendar();
            eprintln!("vanta-shell: calendar surface closed");
        } else if self
            .quick_settings_layer
            .as_ref()
            .is_some_and(|current| current == layer)
        {
            self.close_quick_settings();
            eprintln!("vanta-shell: quick settings surface closed");
        } else if self
            .application_grid_layer
            .as_ref()
            .is_some_and(|current| current == layer)
        {
            self.close_application_grid();
            eprintln!("vanta-shell: application grid surface closed");
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        let (suggested_width, suggested_height) = configure.new_size;

        eprintln!(
            "VANTA_QS: configure callback received: {}x{}",
            suggested_width, suggested_height
        );

        if self
            .panel_layer
            .as_ref()
            .is_some_and(|current| current == layer)
        {
            let old_size = (self.panel_width, self.panel_height);

            if let Some(width) = NonZeroU32::new(suggested_width) {
                self.panel_width = width.get();
            }
            if let Some(height) = NonZeroU32::new(suggested_height) {
                self.panel_height = height.get();
            }

            let size_changed = old_size != (self.panel_width, self.panel_height);
            let should_draw = self.panel_first_configure || size_changed;

            eprintln!(
                "vanta-shell: panel configure {}x{}{}",
                self.panel_width,
                self.panel_height,
                if size_changed { " (resized)" } else { "" }
            );

            if should_draw {
                self.panel_first_configure = false;
                self.draw_panel();
            }
        } else if self
            .dock_layer
            .as_ref()
            .is_some_and(|current| current == layer)
        {
            let old_size = (self.dock_width, self.dock_height);

            if let Some(width) = NonZeroU32::new(suggested_width) {
                self.dock_width = width.get();
            }
            if let Some(height) = NonZeroU32::new(suggested_height) {
                self.dock_height = height.get();
            }

            let size_changed = old_size != (self.dock_width, self.dock_height);
            let should_draw = self.dock_first_configure || size_changed;

            if size_changed {
                let pool_size = self.dock_width as usize * self.dock_height as usize * 4;

                self.dock_pool =
                    SlotPool::new(pool_size, &self.shm).expect("resized dock shm pool");
            }

            eprintln!(
                "vanta-shell: dock configure {}x{}{}",
                self.dock_width,
                self.dock_height,
                if size_changed { " (resized)" } else { "" }
            );

            if should_draw {
                self.dock_first_configure = false;
                let _ = self.draw_dock(false);
            }
        } else if self
            .notification_layer
            .as_ref()
            .is_some_and(|current| current == layer)
        {
            let old_size = (self.notification_width, self.notification_height);

            if let Some(width) = NonZeroU32::new(suggested_width) {
                self.notification_width = width.get();
            }
            if let Some(height) = NonZeroU32::new(suggested_height) {
                self.notification_height = height.get();
            }

            let size_changed = old_size != (self.notification_width, self.notification_height);

            if size_changed {
                let pool_size =
                    self.notification_width as usize * self.notification_height as usize * 4;
                self.notification_pool
                    .resize(pool_size)
                    .expect("resize notification shm pool");
            }

            if self.notification_first_configure || size_changed {
                self.notification_first_configure = false;
                self.draw_notification_banner();
            }
        } else if self
            .calendar_layer
            .as_ref()
            .is_some_and(|current| current == layer)
        {
            let old_size = (self.calendar_width, self.calendar_height);
            self.calendar_width = NonZeroU32::new(suggested_width)
                .map(NonZeroU32::get)
                .unwrap_or(old_size.0);
            self.calendar_height = NonZeroU32::new(suggested_height)
                .map(NonZeroU32::get)
                .unwrap_or(old_size.1);
            let size_changed = old_size != (self.calendar_width, self.calendar_height);
            if size_changed {
                if let Some(pool) = self.calendar_pool.as_mut() {
                    pool.resize(self.calendar_width as usize * self.calendar_height as usize * 4)
                        .expect("resize calendar shm pool");
                }
            }
            if self.calendar_first_configure || size_changed {
                self.calendar_first_configure = false;
                self.request_calendar_redraw();
            }
        } else if self
            .quick_settings_layer
            .as_ref()
            .is_some_and(|current| current == layer)
        {
            let requested_size = (self.quick_settings_width, self.quick_settings_height);

            // Layer-shell configure dimensions are compositor suggestions.
            // Accept non-zero dimensions immediately; retain requested values
            // for axes where the compositor suggests zero.
            // Keep the requested content width. Some compositors suggest
            // a wider width for right-anchored layer surfaces, which leaves
            // unused space beside the fixed-width Quick Settings tiles.
            let configured_size = (
                requested_size.0,
                NonZeroU32::new(suggested_height)
                    .map(NonZeroU32::get)
                    .unwrap_or(requested_size.1),
            );

            let old_size = (self.quick_settings_width, self.quick_settings_height);
            self.quick_settings_width = configured_size.0;
            self.quick_settings_height = configured_size.1;

            let size_changed = old_size != configured_size;

            if size_changed {
                let pool_size =
                    self.quick_settings_width as usize * self.quick_settings_height as usize * 4;

                if let Some(pool) = self.quick_settings_pool.as_mut() {
                    pool.resize(pool_size)
                        .expect("resize quick settings shm pool");
                }
            }

            if self.quick_settings_first_configure || size_changed {
                self.quick_settings_first_configure = false;
                self.request_quick_settings_redraw();
            }
        } else if self
            .application_grid_layer
            .as_ref()
            .is_some_and(|current| current == layer)
        {
            let old_size = (self.application_grid_width, self.application_grid_height);
            self.application_grid_width = NonZeroU32::new(suggested_width)
                .map(NonZeroU32::get)
                .unwrap_or(old_size.0);
            self.application_grid_height = NonZeroU32::new(suggested_height)
                .map(NonZeroU32::get)
                .unwrap_or(old_size.1);

            let size_changed =
                old_size != (self.application_grid_width, self.application_grid_height);
            if size_changed {
                let pool_size = self.application_grid_width as usize
                    * self.application_grid_height as usize
                    * 4;
                if let Some(pool) = self.application_grid_pool.as_mut() {
                    pool.resize(pool_size)
                        .expect("resize application grid shm pool");
                }
            }

            if self.application_grid_first_configure || size_changed {
                self.application_grid_first_configure = false;
                self.request_application_grid_redraw();
            }
        }
    }
}

impl SessionLockHandler for VantaShell {
    fn locked(&mut self, _: &Connection, qh: &QueueHandle<Self>, session_lock: SessionLock) {
        self.clear_lock_password();
        self.lock_status.clear();
        self.lock_keyboard_focused = false;
        self.lock_surfaces.clear();

        for output in self.output_state.outputs() {
            let surface = self.compositor.create_surface(qh);
            let lock_surface = session_lock.create_lock_surface(surface, &output, qh);

            let pool = match SlotPool::new(4 * 1024 * 1024, &self.shm) {
                Ok(pool) => pool,
                Err(error) => {
                    eprintln!("VANTA_SESSION_LOCK: failed to create buffer pool: {error}");
                    continue;
                }
            };

            self.lock_surfaces.push(LockSurfaceState {
                surface: lock_surface,
                pool,
                width: 0,
                height: 0,
            });
        }

        if self.lock_surfaces.is_empty() {
            eprintln!("VANTA_SESSION_LOCK: no lock surfaces could be created");
        }

        self.session_lock = Some(session_lock);
        self.draw_lock_surfaces();
        eprintln!(
            "VANTA_SESSION_LOCK: lock surfaces created: {}",
            self.lock_surfaces.len()
        );
    }

    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        self.clear_lock_password();
        self.lock_keyboard_focused = false;
        self.lock_status.clear();
        self.lock_surfaces.clear();
        self.session_lock = None;
        eprintln!("VANTA_SESSION_LOCK: session lock finished");
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        configured_surface: SessionLockSurface,
        configure: SessionLockSurfaceConfigure,
        _: u32,
    ) {
        let (width, height) = configure.new_size;

        if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
            eprintln!(
                "VANTA_SESSION_LOCK: rejected invalid surface size {}x{}",
                width, height
            );
            return;
        }

        let Some(index) = self
            .lock_surfaces
            .iter()
            .position(|state| state.surface.wl_surface() == configured_surface.wl_surface())
        else {
            eprintln!("VANTA_SESSION_LOCK: configure for unknown surface");
            return;
        };

        self.lock_surfaces[index].width = width;
        self.lock_surfaces[index].height = height;
        self.draw_lock_surfaces();

        eprintln!(
            "VANTA_SESSION_LOCK: rendered lock surface {}x{}",
            width, height
        );
    }
}

impl ShmHandler for VantaShell {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_registry!(VantaShell);

impl ProvidesRegistryState for VantaShell {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![OutputState, SeatState];
}

smithay_client_toolkit::delegate_dispatch2!(VantaShell);
