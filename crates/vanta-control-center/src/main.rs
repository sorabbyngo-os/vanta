use std::{
    cell::{Cell, RefCell},
    ffi::{c_char, c_void, CString},
    rc::Rc,
    sync::mpsc,
    time::Duration,
};

use gtk::prelude::*;
use vanta_controls::protocol::{ControlRequest, ControlSnapshot};
use vanta_controls_client::{ClientEvent, ControlsClient};

#[link(name = "gtk4-layer-shell")]
unsafe extern "C" {
    fn gtk_layer_init_for_window(window: *mut c_void);
    fn gtk_layer_set_namespace(window: *mut c_void, namespace: *const c_char);
    fn gtk_layer_set_layer(window: *mut c_void, layer: i32);
    fn gtk_layer_set_anchor(window: *mut c_void, edge: i32, anchor: i32);
    fn gtk_layer_set_exclusive_zone(window: *mut c_void, zone: i32);
    fn gtk_layer_set_keyboard_mode(window: *mut c_void, mode: i32);
}

fn configure_layer_surface<W: IsA<gtk::Window>>(window: &W) {
    let namespace = CString::new("vanta-control-center").unwrap();
    let window = window.upcast_ref::<gtk::Window>();
    let window_ptr = window.as_ptr().cast::<c_void>();

    unsafe {
        gtk_layer_init_for_window(window_ptr);
        gtk_layer_set_namespace(window_ptr, namespace.as_ptr());
        gtk_layer_set_layer(window_ptr, 2);
        gtk_layer_set_anchor(window_ptr, 1, 1);
        gtk_layer_set_anchor(window_ptr, 2, 1);
        gtk_layer_set_exclusive_zone(window_ptr, 0);
        gtk_layer_set_keyboard_mode(window_ptr, 2);
    }
}

struct ControlsUi {
    wifi: gtk::ToggleButton,
    bluetooth: gtk::ToggleButton,
    master_volume: gtk::Scale,
    output_volume: gtk::Scale,
    mute: gtk::Button,
    brightness: gtk::Scale,
    brightness_row: gtk::Box,
    keyboard_backlight: gtk::Scale,
    keyboard_row: gtk::Box,
    output_label: gtk::Label,
    connectivity_label: gtk::Label,
    audio_label: gtk::Label,
    status: gtk::Label,
    snapshot: RefCell<Option<ControlSnapshot>>,
    updating: Cell<bool>,
}

fn section(title: &str) -> (gtk::Frame, gtk::Box) {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    content.set_margin_top(10);
    content.set_margin_bottom(10);
    content.set_margin_start(12);
    content.set_margin_end(12);

    let frame = gtk::Frame::builder().label(title).child(&content).build();
    (frame, content)
}

fn scale_row(title: &str) -> (gtk::Box, gtk::Scale, gtk::Label) {
    let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);

    let label = gtk::Label::new(Some(title));
    label.set_halign(gtk::Align::Start);
    label.set_hexpand(true);

    let value = gtk::Label::new(Some("—"));
    value.add_css_class("dim-label");

    header.append(&label);
    header.append(&value);

    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
    scale.set_draw_value(false);
    scale.set_hexpand(true);

    row.append(&header);
    row.append(&scale);

    (row, scale, value)
}

fn build_control_center(application: &gtk::Application) {
    let (event_sender, event_receiver) = mpsc::channel();
    let client = Rc::new(
        ControlsClient::new(
            format!("vanta-control-center-{}", std::process::id()),
            event_sender,
        )
        .expect("failed to start Vanta controls client"),
    );

    let _ = client.set_visible(true);
    let _ = client.refresh_connectivity();

    let window = gtk::ApplicationWindow::builder()
        .application(application)
        .title("Vanta Control Center")
        .default_width(376)
        .default_height(480)
        .resizable(false)
        .build();

    configure_layer_surface(&window);

    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(18)
        .margin_bottom(16)
        .margin_start(18)
        .margin_end(18)
        .build();

    let heading = gtk::Label::new(Some("Control Center"));
    heading.set_halign(gtk::Align::Start);
    heading.add_css_class("title-2");
    root.append(&heading);

    let connectivity_label = gtk::Label::new(Some("Waiting for system state…"));
    connectivity_label.set_halign(gtk::Align::Start);
    connectivity_label.add_css_class("dim-label");
    root.append(&connectivity_label);

    let (network_frame, network_box) = section("Connectivity");
    let wifi = gtk::ToggleButton::with_label("Wi-Fi");
    let bluetooth = gtk::ToggleButton::with_label("Bluetooth");
    wifi.set_hexpand(true);
    bluetooth.set_hexpand(true);

    let network_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    network_buttons.append(&wifi);
    network_buttons.append(&bluetooth);
    network_box.append(&network_buttons);
    root.append(&network_frame);

    let (audio_frame, audio_box) = section("Sound");
    let (master_row, master_volume, master_value) = scale_row("Master volume");
    let (output_row, output_volume, output_value) = scale_row("Output volume");
    let mute = gtk::Button::with_label("Mute output");
    let output_label = gtk::Label::new(Some("Output: waiting for service…"));
    output_label.set_halign(gtk::Align::Start);
    output_label.add_css_class("dim-label");

    audio_box.append(&master_row);
    audio_box.append(&output_row);
    audio_box.append(&mute);
    audio_box.append(&output_label);
    root.append(&audio_frame);

    let (display_frame, display_box) = section("Display and keyboard");
    let (brightness_row, brightness, brightness_value) = scale_row("Brightness");
    let (keyboard_row, keyboard_backlight, keyboard_value) = scale_row("Keyboard backlight");

    display_box.append(&brightness_row);
    display_box.append(&keyboard_row);
    root.append(&display_frame);

    let status = gtk::Label::new(Some("Connecting to Vanta controls service…"));
    status.set_halign(gtk::Align::Start);
    status.add_css_class("dim-label");
    status.add_css_class("caption");
    root.append(&status);

    let footer = gtk::Label::new(Some("Sorabbyngo OS · Vanta"));
    footer.set_halign(gtk::Align::Start);
    footer.add_css_class("dim-label");
    footer.add_css_class("caption");
    root.append(&footer);

    let ui = Rc::new(ControlsUi {
        wifi,
        bluetooth,
        master_volume,
        output_volume,
        mute,
        brightness,
        brightness_row,
        keyboard_backlight,
        keyboard_row,
        output_label,
        connectivity_label,
        audio_label: master_value,
        status,
        snapshot: RefCell::new(None),
        updating: Cell::new(false),
    });

    // Keep the value labels adjacent to their respective scales.
    let _ = (output_value, brightness_value, keyboard_value);

    {
        let client = Rc::clone(&client);
        let ui = Rc::clone(&ui);
        let widget = ui.wifi.clone();
        widget.connect_toggled(move |button| {
            if !ui.updating.get() {
                let _ = client.request(ControlRequest::SetWifiEnabled {
                    enabled: button.is_active(),
                });
            }
        });
    }

    {
        let client = Rc::clone(&client);
        let ui = Rc::clone(&ui);
        let widget = ui.bluetooth.clone();
        widget.connect_toggled(move |button| {
            if !ui.updating.get() {
                let _ = client.request(ControlRequest::SetBluetoothEnabled {
                    enabled: button.is_active(),
                });
            }
        });
    }

    {
        let client = Rc::clone(&client);
        let ui = Rc::clone(&ui);
        let widget = ui.master_volume.clone();
        widget.connect_value_changed(move |scale| {
            if !ui.updating.get() {
                let percent = scale.value().round().clamp(0.0, 100.0) as u32;
                let _ = client.request(ControlRequest::SetMasterVolumePercent { percent });
            }
        });
    }

    {
        let client = Rc::clone(&client);
        let ui = Rc::clone(&ui);
        let widget = ui.output_volume.clone();
        widget.connect_value_changed(move |scale| {
            if !ui.updating.get() {
                let percent = scale.value().round().clamp(0.0, 100.0) as u32;
                let _ = client.request(ControlRequest::SetOutputVolumePercent { percent });
            }
        });
    }

    {
        let client = Rc::clone(&client);
        let ui = Rc::clone(&ui);
        let widget = ui.brightness.clone();
        widget.connect_value_changed(move |scale| {
            if !ui.updating.get() {
                let percent = scale.value().round().clamp(0.0, 100.0) as u32;
                let _ = client.request(ControlRequest::SetBrightnessPercent { percent });
            }
        });
    }

    {
        let client = Rc::clone(&client);
        let ui = Rc::clone(&ui);
        let widget = ui.keyboard_backlight.clone();
        widget.connect_value_changed(move |scale| {
            if !ui.updating.get() {
                let level = scale.value().round().max(0.0) as u32;
                let _ = client.request(ControlRequest::SetKeyboardBacklight { level });
            }
        });
    }

    {
        let client = Rc::clone(&client);
        let ui = Rc::clone(&ui);
        let widget = ui.mute.clone();
        widget.connect_clicked(move |_| {
            if let Some(snapshot) = ui.snapshot.borrow().as_ref() {
                let muted = snapshot
                    .audio
                    .output
                    .as_ref()
                    .is_some_and(|output| output.muted);
                let _ = client.request(ControlRequest::SetOutputMuted { muted: !muted });
            }
        });
    }

    let receiver = Rc::new(RefCell::new(event_receiver));
    let timer_ui = Rc::clone(&ui);
    let timer_client = Rc::clone(&client);

    gtk::glib::timeout_add_local(Duration::from_millis(50), move || {
        loop {
            let event = timer_ui.snapshot.borrow().as_ref().map(|_| ());
            let _ = event;

            let next = receiver.borrow_mut().try_recv();
            let event = match next {
                Ok(event) => event,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    timer_ui
                        .status
                        .set_text("Controls event channel disconnected");
                    break;
                }
            };

            match event {
                ClientEvent::Error(message) => {
                    timer_ui.status.set_text(&message);
                }
                ClientEvent::Snapshot(snapshot) => {
                    timer_ui.updating.set(true);

                    let controls = &snapshot.controls;
                    timer_ui.wifi.set_active(controls.wifi_enabled);
                    timer_ui.bluetooth.set_active(controls.bluetooth_powered);

                    let wifi_state = if controls.wifi_connected {
                        "Connected"
                    } else if controls.wifi_enabled {
                        "Enabled · not connected"
                    } else {
                        "Off"
                    };
                    let bluetooth_state = if controls.bluetooth_powered {
                        "On"
                    } else {
                        "Off"
                    };
                    timer_ui.connectivity_label.set_text(&format!(
                        "Wi-Fi: {wifi_state}    Bluetooth: {bluetooth_state}"
                    ));

                    timer_ui
                        .master_volume
                        .set_value(snapshot.audio.master_percent.min(100) as f64);
                    timer_ui
                        .audio_label
                        .set_text(&format!("{}%", snapshot.audio.master_percent.min(100)));

                    if let Some(output) = snapshot.audio.output.as_ref() {
                        timer_ui.output_volume.set_sensitive(true);
                        timer_ui
                            .output_volume
                            .set_value(output.volume_percent.min(100) as f64);
                        timer_ui.mute.set_sensitive(true);
                        timer_ui.mute.set_label(if output.muted {
                            "Unmute output"
                        } else {
                            "Mute output"
                        });
                        timer_ui.output_label.set_text(&format!(
                            "Output: {}{} · {} active streams",
                            output.description,
                            if output.is_bluetooth {
                                " · Bluetooth"
                            } else {
                                ""
                            },
                            snapshot.audio.active_streams
                        ));
                    } else {
                        timer_ui.output_volume.set_sensitive(false);
                        timer_ui.mute.set_sensitive(false);
                        timer_ui.output_label.set_text("Output: unavailable");
                    }

                    if let Some(percent) = controls.brightness_percent {
                        timer_ui.brightness_row.set_visible(true);
                        timer_ui.brightness.set_value(percent.min(100) as f64);
                    } else {
                        timer_ui.brightness_row.set_visible(false);
                    }

                    if let Some(backlight) = controls.keyboard_backlight.as_ref() {
                        timer_ui.keyboard_row.set_visible(true);
                        timer_ui
                            .keyboard_backlight
                            .set_range(0.0, backlight.maximum.max(1) as f64);
                        timer_ui
                            .keyboard_backlight
                            .set_value(backlight.current.min(backlight.maximum) as f64);
                    } else {
                        timer_ui.keyboard_row.set_visible(false);
                    }

                    *timer_ui.snapshot.borrow_mut() = Some(snapshot);
                    timer_ui.status.set_text("Connected · live system state");
                    timer_ui.updating.set(false);
                }
            }
        }

        // Retain the client for as long as the GTK event bridge is active.
        let _keep_client_alive = &timer_client;
        gtk::glib::ControlFlow::Continue
    });

    {
        let client = Rc::clone(&client);
        window.connect_close_request(move |_| {
            let _ = client.set_visible(false);
            gtk::glib::Propagation::Proceed
        });
    }

    window.set_child(Some(&root));
    window.present();
}

fn main() {
    let application = gtk::Application::builder()
        .application_id("os.sorabbyngo.vanta.controlcenter")
        .build();

    application.connect_activate(build_control_center);
    application.run();
}
