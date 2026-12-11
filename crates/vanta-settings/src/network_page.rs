use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Button, CheckButton, Frame, Label, Orientation};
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
    access_points: String,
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

fn describe_access_points(access_points: &[WifiAccessPoint]) -> String {
    if access_points.is_empty() {
        return "No nearby Wi-Fi networks are currently reported. Try scanning again.".to_string();
    }

    let mut points = access_points.to_vec();
    points.sort_by(|a, b| {
        b.signal_strength
            .unwrap_or(0)
            .cmp(&a.signal_strength.unwrap_or(0))
    });

    points
        .iter()
        .map(|ap| {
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

            format!("{name}\n{} · {}{}", security_text(ap), signal, frequency)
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
        access_points: describe_access_points(&access_points),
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

    let (device_card, device_value) = make_card(
        "Network devices",
        "Discovering Ethernet and Wi-Fi interfaces…",
    );
    page.append(&device_card);

    let (wifi_card, wifi_value) = make_card("Nearby Wi-Fi networks", "Waiting for the first scan…");

    let wifi_content = wifi_card
        .child()
        .and_downcast::<GtkBox>()
        .expect("Wi-Fi card content should be a box");

    let scan_button = Button::with_label("Scan for networks");
    scan_button.set_halign(gtk4::Align::Start);
    wifi_content.append(&scan_button);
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

    scan_button.connect_clicked({
        let sender = command_sender.clone();
        let device_path = Rc::clone(&wifi_device_path);
        move |_| {
            if let Some(path) = device_path.borrow().clone() {
                let _ = sender.send(NetworkCommand::Scan(path));
            }
        }
    });

    let networking_for_timer = networking_toggle.clone();
    let wifi_for_timer = wifi_toggle.clone();
    let status_for_timer = status_value.clone();
    let devices_for_timer = device_value.clone();
    let access_points_for_timer = wifi_value.clone();
    let updating_for_timer = Rc::clone(&updating_controls);
    let wifi_path_for_timer = Rc::clone(&wifi_device_path);

    gtk4::glib::timeout_add_local(Duration::from_millis(300), move || {
        let mut latest = None;

        while let Ok(data) = receiver.try_recv() {
            latest = Some(data);
        }

        if let Some(result) = latest {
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
                    scan_button.set_sensitive(wifi_path_for_timer.borrow().is_some());
                    devices_for_timer.set_text(&data.devices);
                    access_points_for_timer.set_text(&data.access_points);
                }
                Err(error) => {
                    status_for_timer.set_text(&error);
                    devices_for_timer.set_text("Network device information is unavailable.");
                    access_points_for_timer.set_text("Wi-Fi scanning is unavailable.");
                    networking_for_timer.set_sensitive(false);
                    wifi_for_timer.set_sensitive(false);
                }
            }
        }

        gtk4::glib::ControlFlow::Continue
    });

    page
}
