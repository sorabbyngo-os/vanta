use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, CheckButton, DrawingArea, Frame, Label, Orientation, ScrolledWindow,
    Separator, Spinner,
};
use vanta_system::{
    network::{NetworkDeviceType, NetworkSnapshot, WifiAccessPoint},
    SystemBus,
};

enum NetworkCommand {
    SetNetworking(bool),
    SetWifi(bool),
    Scan(String),
}

struct NetworkPageData {
    networking_enabled: bool,
    wifi_enabled: bool,
    wifi_hardware_enabled: Option<bool>,
    wifi_device_path: Option<String>,
    devices: String,
    access_points: Vec<WifiAccessPoint>,
    status: String,
}

fn security_text(ap: &WifiAccessPoint) -> &'static str {
    if ap.flags == 0 && ap.wpa_flags == 0 && ap.rsn_flags == 0 {
        "Open"
    } else {
        "Secured"
    }
}

fn describe_devices(snapshot: &NetworkSnapshot) -> String {
    if snapshot.devices.is_empty() {
        return "No network devices detected.".to_string();
    }

    snapshot
        .devices
        .iter()
        .map(|device| {
            let kind = match device.device_type {
                NetworkDeviceType::Ethernet => "Ethernet",
                NetworkDeviceType::Wifi => "Wi-Fi",
                NetworkDeviceType::Bluetooth => "Bluetooth",
                NetworkDeviceType::Modem => "Mobile broadband",
                NetworkDeviceType::Bridge => "Bridge",
                NetworkDeviceType::Tunnel => "Tunnel",
                NetworkDeviceType::Veth => "Virtual Ethernet",
                NetworkDeviceType::WifiP2p => "Wi-Fi Direct",
                NetworkDeviceType::Loopback => "Loopback",
                NetworkDeviceType::Other(_) => "Other device",
            };

            let mut details = format!("{} ({})\nState: {:?}", device.interface, kind, device.state);

            if let Some(ip_interface) = &device.ip_interface {
                if ip_interface != &device.interface {
                    details.push_str(&format!("\nIP interface: {ip_interface}"));
                }
            }

            if let Some(wifi) = &device.wifi {
                if let Some(ssid) = &wifi.ssid {
                    details.push_str(&format!("\nConnected to: {ssid}"));
                }
                if let Some(signal) = wifi.signal_strength {
                    details.push_str(&format!("\nSignal: {signal}%"));
                }
                if let Some(frequency) = wifi.frequency_mhz {
                    details.push_str(&format!("\nFrequency: {frequency} MHz"));
                }
            }

            if let Some(connected) = device.link_connected {
                details.push_str(if connected {
                    "\nCable: Connected"
                } else {
                    "\nCable: Disconnected"
                });
            }

            if let Some(driver) = &device.driver {
                details.push_str(&format!("\nDriver: {driver}"));
            }

            details
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn read_page_data(bus: &SystemBus) -> Result<NetworkPageData, String> {
    let snapshot = bus.network_snapshot()?;
    let mut access_points = Vec::new();
    let mut scan_status = None;
    let mut wifi_device_path = None;

    for device in &snapshot.devices {
        if device.device_type == NetworkDeviceType::Wifi {
            if wifi_device_path.is_none() {
                wifi_device_path = Some(device.object_path.clone());
            }
            match bus.wifi_access_points(&device.object_path) {
                Ok(mut points) => access_points.append(&mut points),
                Err(error) => scan_status = Some(format!("Could not read Wi-Fi networks: {error}")),
            }
        }
    }

    access_points.sort_by(|a, b| {
        b.signal_strength
            .unwrap_or(0)
            .cmp(&a.signal_strength.unwrap_or(0))
    });

    let status = if !snapshot.networking_enabled {
        "Networking is disabled.".to_string()
    } else if snapshot.wifi_hardware_enabled == Some(false) {
        "Wi-Fi is blocked by the hardware switch or radio state.".to_string()
    } else {
        scan_status.unwrap_or_else(|| {
            format!(
                "NetworkManager: {:?} · Connectivity: {:?}",
                snapshot.manager_state, snapshot.connectivity
            )
        })
    };

    Ok(NetworkPageData {
        networking_enabled: snapshot.networking_enabled,
        wifi_enabled: snapshot.wifi_enabled,
        wifi_hardware_enabled: snapshot.wifi_hardware_enabled,
        wifi_device_path,
        devices: describe_devices(&snapshot),
        access_points,
        status,
    })
}

fn start_network_worker() -> (
    Receiver<Result<NetworkPageData, String>>,
    Sender<NetworkCommand>,
) {
    let (data_sender, data_receiver) = mpsc::channel();
    let (command_sender, command_receiver) = mpsc::channel();

    thread::Builder::new()
        .name("vanta-network-monitor".to_string())
        .spawn(move || {
            let bus = match SystemBus::connect() {
                Ok(bus) => bus,
                Err(error) => {
                    let _ = data_sender.send(Err(format!(
                        "NetworkManager connection unavailable: {error}"
                    )));
                    return;
                }
            };

            let mut command_error: Option<String> = None;

            loop {
                match command_receiver.recv_timeout(Duration::from_secs(4)) {
                    Ok(NetworkCommand::SetNetworking(enabled)) => {
                        command_error = bus
                            .set_networking_enabled(enabled)
                            .err()
                            .map(|error| format!("Could not change networking state: {error}"));
                    }
                    Ok(NetworkCommand::SetWifi(enabled)) => {
                        command_error = bus
                            .set_wifi_enabled(enabled)
                            .err()
                            .map(|error| format!("Could not change Wi-Fi state: {error}"));
                    }
                    Ok(NetworkCommand::Scan(path)) => {
                        command_error = bus
                            .request_wifi_scan(&path)
                            .err()
                            .map(|error| format!("Wi-Fi scan request failed: {error}"));
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }

                let mut result = read_page_data(&bus);
                if let Ok(data) = &mut result {
                    if let Some(error) = command_error.take() {
                        data.status = format!("{}\n{error}", data.status);
                    }
                }

                let _ = data_sender.send(result);
            }
        })
        .expect("Could not start Vanta network monitor");

    (data_receiver, command_sender)
}

fn make_rows_card(title: &str) -> (Frame, GtkBox, GtkBox) {
    let content = GtkBox::new(Orientation::Vertical, 8);

    let heading = Label::new(Some(title));
    heading.set_xalign(0.0);
    heading.add_css_class("card-title");
    content.append(&heading);

    let rows = GtkBox::new(Orientation::Vertical, 0);
    content.append(&rows);

    let frame = Frame::new(None);
    frame.set_child(Some(&content));
    frame.add_css_class("settings-card");

    (frame, content, rows)
}

fn append_text_rows(container: &GtkBox, text: &str, empty_message: &str) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }

    let entries: Vec<&str> = text
        .split("\n\n")
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .collect();

    if entries.is_empty() {
        let label = Label::new(Some(empty_message));
        label.set_xalign(0.0);
        label.set_wrap(true);
        label.add_css_class("card-description");
        label.set_margin_top(8);
        label.set_margin_bottom(8);
        container.append(&label);
        return;
    }

    for (index, entry) in entries.iter().enumerate() {
        if index > 0 {
            container.append(&Separator::new(Orientation::Horizontal));
        }

        let (title, details) = entry.split_once('\n').unwrap_or((entry, ""));
        let row = GtkBox::new(Orientation::Vertical, 3);
        row.set_margin_top(8);
        row.set_margin_bottom(8);

        let heading = Label::new(Some(title));
        heading.set_xalign(0.0);
        heading.set_wrap(true);
        heading.add_css_class("card-title");

        row.append(&heading);

        if !details.is_empty() {
            let detail = Label::new(Some(details));
            detail.set_xalign(0.0);
            detail.set_wrap(true);
            detail.add_css_class("card-description");
            row.append(&detail);
        }

        container.append(&row);
    }
}

fn make_wifi_signal_indicator(signal_strength: Option<u8>) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_content_width(20);
    area.set_content_height(20);
    area.set_valign(gtk4::Align::Center);

    let strength = signal_strength.unwrap_or(0).min(100);
    let phase = Rc::new(Cell::new(0.0_f64));
    let draw_phase = Rc::clone(&phase);

    area.set_draw_func(move |_, context, _, _| {
        let level: usize = match strength {
            0..=14 => 0,
            15..=34 => 1,
            35..=59 => 2,
            60..=84 => 3,
            _ => 4,
        };

        let pulse = 0.92 + draw_phase.get().sin() * 0.05;
        let center_x = 10.0;
        let center_y = 15.0;

        for (index, radius) in [2.5, 4.5, 6.5, 8.5].iter().enumerate() {
            if index < level {
                context.set_source_rgba(0.35, 0.76, 1.0, pulse);
            } else {
                context.set_source_rgba(0.55, 0.59, 0.64, 0.25);
            }

            context.set_line_width(1.5);
            context.arc(
                center_x,
                center_y,
                *radius,
                std::f64::consts::PI * 1.15,
                std::f64::consts::PI * 1.85,
            );
            let _ = context.stroke();
        }

        context.set_source_rgba(0.35, 0.76, 1.0, if level > 0 { pulse } else { 0.55 });
        context.arc(center_x, center_y, 1.4, 0.0, 2.0 * std::f64::consts::PI);
        let _ = context.fill();
    });

    let weak_area = area.downgrade();
    gtk4::glib::timeout_add_local(Duration::from_millis(90), move || {
        let Some(area) = weak_area.upgrade() else {
            return gtk4::glib::ControlFlow::Break;
        };

        phase.set((phase.get() + 0.16) % (2.0 * std::f64::consts::PI));
        area.queue_draw();
        gtk4::glib::ControlFlow::Continue
    });

    area
}

fn make_wifi_lock_indicator() -> DrawingArea {
    let area = DrawingArea::new();
    area.set_content_width(12);
    area.set_content_height(16);
    area.set_valign(gtk4::Align::Center);

    area.set_draw_func(|_, context, _, _| {
        context.set_source_rgba(0.65, 0.70, 0.77, 0.9);
        context.set_line_width(1.5);

        context.move_to(3.5, 7.5);
        context.line_to(3.5, 5.5);
        context.curve_to(3.5, 1.5, 8.5, 1.5, 8.5, 5.5);
        context.line_to(8.5, 7.5);
        let _ = context.stroke();

        context.rectangle(2.0, 7.0, 8.0, 7.0);
        let _ = context.fill();
    });

    area
}

fn append_wifi_rows(container: &GtkBox, access_points: &[WifiAccessPoint], empty_message: &str) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }

    if access_points.is_empty() {
        let label = Label::new(Some(empty_message));
        label.set_xalign(0.0);
        label.set_wrap(true);
        label.add_css_class("card-description");
        label.set_margin_top(8);
        label.set_margin_bottom(8);
        container.append(&label);
        return;
    }

    for (index, ap) in access_points.iter().enumerate() {
        if index > 0 {
            container.append(&Separator::new(Orientation::Horizontal));
        }

        let name = ap
            .ssid
            .as_deref()
            .filter(|ssid| !ssid.is_empty())
            .unwrap_or("Hidden network");

        let signal = ap
            .signal_strength
            .map(|value| format!("{value}% signal"))
            .unwrap_or_else(|| "Signal unknown".to_string());

        let frequency = ap
            .frequency_mhz
            .map(|value| format!(" · {value} MHz"))
            .unwrap_or_default();

        let row = GtkBox::new(Orientation::Horizontal, 10);
        row.set_margin_top(8);
        row.set_margin_bottom(8);
        row.set_margin_start(4);
        row.set_margin_end(4);
        row.append(&make_wifi_signal_indicator(ap.signal_strength));
        if security_text(ap) == "Secured" {
            row.append(&make_wifi_lock_indicator());
        }

        let text = GtkBox::new(Orientation::Vertical, 3);
        text.set_hexpand(true);

        let heading = Label::new(Some(name));
        heading.set_xalign(0.0);
        heading.set_wrap(true);
        heading.add_css_class("card-title");

        let details = Label::new(Some(&format!(
            "{} · {}{}",
            security_text(ap),
            signal,
            frequency
        )));
        details.set_xalign(0.0);
        details.set_wrap(true);
        details.add_css_class("card-description");

        text.append(&heading);
        text.append(&details);
        row.append(&text);
        container.append(&row);
    }
}

fn make_card(title: &str, description: &str) -> (Frame, Label) {
    let content = GtkBox::new(Orientation::Vertical, 8);

    let heading = Label::new(Some(title));
    heading.set_xalign(0.0);
    heading.add_css_class("card-title");

    let value = Label::new(Some(description));
    value.set_xalign(0.0);
    value.set_wrap(true);
    value.set_selectable(true);
    value.add_css_class("card-description");

    content.append(&heading);
    content.append(&value);

    let frame = Frame::new(None);
    frame.set_child(Some(&content));
    frame.add_css_class("settings-card");

    (frame, value)
}

pub fn make_network_page() -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 10);
    page.set_margin_top(8);
    page.set_margin_bottom(24);
    page.set_margin_start(8);
    page.set_margin_end(24);

    let title = Label::new(Some("Network"));
    title.set_xalign(0.0);
    title.add_css_class("page-title");

    let description = Label::new(Some(
        "Manage network connectivity, inspect devices, and discover nearby Wi-Fi networks.",
    ));
    description.set_xalign(0.0);
    description.set_wrap(true);
    description.add_css_class("page-description");

    page.append(&title);
    page.append(&description);

    let (status_card, status_value) = make_card("Network status", "Connecting to NetworkManager…");

    let status_content = status_card
        .child()
        .and_downcast::<GtkBox>()
        .expect("Network status card content should be a box");

    let networking_toggle = CheckButton::with_label("Enable networking");
    let wifi_toggle = CheckButton::with_label("Enable Wi-Fi");
    status_content.append(&networking_toggle);
    status_content.append(&wifi_toggle);
    page.append(&status_card);

    let (device_card, _, device_rows) = make_rows_card("Network devices");
    append_text_rows(
        &device_rows,
        "",
        "Discovering Ethernet and Wi-Fi interfaces…",
    );
    page.append(&device_card);

    let (wifi_card, wifi_content, wifi_rows) = make_rows_card("Nearby Wi-Fi networks");

    let scan_button = Button::with_label("Scan for networks");
    scan_button.set_halign(gtk4::Align::Start);
    wifi_content.append(&scan_button);

    let scan_feedback = GtkBox::new(Orientation::Horizontal, 8);
    let scan_spinner = Spinner::new();
    scan_spinner.set_visible(false);
    let scan_status = Label::new(Some("Not scanning."));
    scan_status.set_xalign(0.0);
    scan_status.set_wrap(true);
    scan_status.add_css_class("card-description");
    scan_feedback.append(&scan_spinner);
    scan_feedback.append(&scan_status);
    wifi_content.append(&scan_feedback);

    let network_list = GtkBox::new(Orientation::Vertical, 0);
    network_list.set_margin_top(8);
    network_list.set_margin_bottom(8);
    network_list.set_margin_start(8);
    network_list.set_margin_end(8);
    append_wifi_rows(&network_list, &[], "Waiting for the first scan…");

    let network_scroll = ScrolledWindow::new();
    network_scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    network_scroll.set_min_content_height(240);
    network_scroll.set_max_content_height(420);
    network_scroll.set_child(Some(&network_list));

    network_scroll.add_css_class("settings-card");
    wifi_content.append(&network_scroll);

    page.append(&wifi_card);

    let (receiver, command_sender) = start_network_worker();

    let updating_controls = Rc::new(Cell::new(false));

    networking_toggle.connect_toggled({
        let sender = command_sender.clone();
        let updating = Rc::clone(&updating_controls);
        move |toggle| {
            if !updating.get() {
                let _ = sender.send(NetworkCommand::SetNetworking(toggle.is_active()));
            }
        }
    });

    wifi_toggle.connect_toggled({
        let sender = command_sender.clone();
        let updating = Rc::clone(&updating_controls);
        move |toggle| {
            if !updating.get() {
                let _ = sender.send(NetworkCommand::SetWifi(toggle.is_active()));
            }
        }
    });

    let wifi_device_path = Rc::new(RefCell::new(None::<String>));
    let scan_in_progress = Rc::new(Cell::new(false));

    scan_button.connect_clicked({
        let sender = command_sender.clone();
        let device_path = Rc::clone(&wifi_device_path);
        let scanning = Rc::clone(&scan_in_progress);
        let button = scan_button.clone();
        let spinner = scan_spinner.clone();
        let status = scan_status.clone();
        move |_| {
            if let Some(path) = device_path.borrow().clone() {
                scanning.set(true);
                button.set_sensitive(false);
                status.set_text("Scanning for networks…");
                spinner.set_visible(true);
                spinner.start();

                if sender.send(NetworkCommand::Scan(path)).is_err() {
                    scanning.set(false);
                    spinner.stop();
                    spinner.set_visible(false);
                    status.set_text(
                        "Could not start the scan because the network worker is unavailable.",
                    );
                    button.set_sensitive(true);
                }
            } else {
                status.set_text("No Wi-Fi adapter is available to scan.");
            }
        }
    });

    let networking_for_timer = networking_toggle.clone();
    let wifi_for_timer = wifi_toggle.clone();
    let status_for_timer = status_value.clone();
    let devices_for_timer = device_rows.clone();
    let access_points_for_timer = network_list.clone();
    let updating_for_timer = Rc::clone(&updating_controls);
    let wifi_path_for_timer = Rc::clone(&wifi_device_path);
    let scanning_for_timer = Rc::clone(&scan_in_progress);
    let scan_button_for_timer = scan_button.clone();
    let scan_spinner_for_timer = scan_spinner.clone();
    let scan_status_for_timer = scan_status.clone();

    gtk4::glib::timeout_add_local(Duration::from_millis(300), move || {
        let mut latest = None;

        while let Ok(data) = receiver.try_recv() {
            latest = Some(data);
        }

        if let Some(result) = latest {
            let scan_finished = scanning_for_timer.replace(false);
            if scan_finished {
                scan_spinner_for_timer.stop();
                scan_spinner_for_timer.set_visible(false);
            }

            match result {
                Ok(data) => {
                    updating_for_timer.set(true);
                    networking_for_timer.set_active(data.networking_enabled);
                    wifi_for_timer.set_active(data.wifi_enabled);
                    updating_for_timer.set(false);

                    networking_for_timer.set_sensitive(true);
                    wifi_for_timer.set_sensitive(
                        data.networking_enabled && data.wifi_hardware_enabled != Some(false),
                    );

                    status_for_timer.set_text(&data.status);
                    *wifi_path_for_timer.borrow_mut() = data.wifi_device_path;
                    scan_button_for_timer.set_sensitive(
                        wifi_path_for_timer.borrow().is_some()
                            && data.networking_enabled
                            && data.wifi_enabled
                            && data.wifi_hardware_enabled != Some(false),
                    );

                    if scan_finished {
                        if data.status.contains("Wi-Fi scan request failed:") {
                            scan_status_for_timer
                                .set_text(&format!("Scan failed: {}", data.status));
                        } else if data.access_points.is_empty() {
                            scan_status_for_timer
                                .set_text("Scan complete: no nearby Wi-Fi networks found.");
                        } else {
                            let count = data.access_points.len();
                            scan_status_for_timer.set_text(&format!(
                                "Scan complete: found {count} Wi-Fi network(s)."
                            ));
                        }
                    }

                    append_text_rows(
                        &devices_for_timer,
                        &data.devices,
                        "No network devices detected.",
                    );
                    append_wifi_rows(
                        &access_points_for_timer,
                        &data.access_points,
                        "No nearby Wi-Fi networks are currently reported. Try scanning again.",
                    );
                }
                Err(error) => {
                    status_for_timer.set_text(&error);
                    if scan_finished {
                        scan_status_for_timer.set_text(&format!("Scan failed: {error}"));
                    }
                    scan_button_for_timer.set_sensitive(wifi_path_for_timer.borrow().is_some());
                    append_text_rows(
                        &devices_for_timer,
                        "",
                        "Network device information is unavailable.",
                    );
                    append_wifi_rows(
                        &access_points_for_timer,
                        &[],
                        "Wi-Fi scanning is unavailable.",
                    );
                    networking_for_timer.set_sensitive(false);
                    wifi_for_timer.set_sensitive(false);
                }
            }
        }

        gtk4::glib::ControlFlow::Continue
    });

    page
}
