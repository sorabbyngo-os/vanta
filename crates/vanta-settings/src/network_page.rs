use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, DrawingArea, Entry, Label, Orientation, PasswordEntry, ResponseType,
    ScrolledWindow, Separator, Spinner, Switch,
};
use vanta_system::{
    network::{NetworkDeviceType, SavedWifiNetwork, WifiAccessPoint},
    SystemBus,
};

enum NetworkCommand {
    SetWifi(bool),
    SetAirplaneMode(bool),
    StartHotspot {
        device_path: String,
        ssid: String,
        password: String,
    },
    StopHotspot,
    ConfigureHotspot {
        device_path: String,
        ssid: String,
        password: String,
    },
    Scan(String),
    ConnectHidden {
        device_path: String,
        ssid: String,
        password: String,
    },
    LoadSavedNetworks,
    ConnectSaved {
        profile_path: String,
        device_path: String,
    },
    ForgetSaved {
        profile_path: String,
    },
}

struct SavedRadioStates {
    wifi_enabled: bool,
    wwan_enabled: bool,
    bluetooth_adapters: Vec<(String, bool)>,
    bluetooth_available: bool,
}

struct NetworkPageData {
    networking_enabled: bool,
    wifi_enabled: bool,
    airplane_mode_enabled: bool,
    hotspot_enabled: bool,
    hotspot_credentials: Option<(String, String)>,
    wifi_hardware_enabled: Option<bool>,
    wifi_device_path: Option<String>,
    access_points: Vec<WifiAccessPoint>,
    saved_networks: Vec<SavedWifiNetwork>,
    feedback: Option<String>,
}

fn security_text(ap: &WifiAccessPoint) -> &'static str {
    if ap.flags == 0 && ap.wpa_flags == 0 && ap.rsn_flags == 0 {
        "Open"
    } else {
        "Secured"
    }
}

fn read_page_data(bus: &SystemBus, airplane_mode_enabled: bool) -> Result<NetworkPageData, String> {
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

    let feedback = scan_status;

    Ok(NetworkPageData {
        networking_enabled: snapshot.networking_enabled,
        wifi_enabled: snapshot.wifi_enabled,
        airplane_mode_enabled,
        hotspot_enabled: false,
        hotspot_credentials: None,
        wifi_hardware_enabled: snapshot.wifi_hardware_enabled,
        wifi_device_path,
        access_points,
        saved_networks: Vec::new(),
        feedback,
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
            let mut saved_radio_states: Option<SavedRadioStates> = None;
            let mut saved_networks: Vec<SavedWifiNetwork> = Vec::new();
            let mut active_hotspot: Option<String> = None;
            let mut active_hotspot_credentials: Option<(String, String)> = None;

            loop {
                match command_receiver.recv_timeout(Duration::from_secs(4)) {
                    Ok(NetworkCommand::SetWifi(enabled)) => {
                        if enabled {
                            command_error = bus
                                .set_wifi_enabled(true)
                                .err()
                                .map(|error| format!("Could not enable Wi-Fi: {error}"));
                        } else {
                            let hotspot_path = match active_hotspot.clone() {
                                Some(path) => Ok(Some(path)),
                                None => bus.active_wifi_hotspot(),
                            };

                            match hotspot_path {
                                Err(error) => {
                                    command_error = Some(format!(
                                        "Could not verify hotspot state; Wi-Fi was left enabled: {error}"
                                    ));
                                }
                                Ok(Some(path)) => {
                                    match bus.stop_wifi_hotspot(&path) {
                                        Ok(()) => {
                                            active_hotspot = None;
                                            active_hotspot_credentials = None;
                                            command_error = bus
                                                .set_wifi_enabled(false)
                                                .err()
                                                .map(|error| format!(
                                                    "Hotspot stopped, but Wi-Fi could not be disabled: {error}"
                                                ));
                                        }
                                        Err(error) => {
                                            command_error = Some(format!(
                                                "Could not stop Wi-Fi hotspot; Wi-Fi was left enabled: {error}"
                                            ));
                                        }
                                    }
                                }
                                Ok(None) => {
                                    active_hotspot = None;
                                    active_hotspot_credentials = None;
                                    command_error = bus
                                        .set_wifi_enabled(false)
                                        .err()
                                        .map(|error| format!("Could not disable Wi-Fi: {error}"));
                                }
                            }
                        }
                    }
                    Ok(NetworkCommand::SetAirplaneMode(true)) => {
                        if saved_radio_states.is_some() {
                            command_error = Some("Airplane Mode is already active.".to_string());
                        } else {
                            let hotspot_path = match active_hotspot.clone() {
                                Some(path) => Ok(Some(path)),
                                None => bus.active_wifi_hotspot(),
                            };

                            let mut may_enable_airplane_mode = true;
                            match hotspot_path {
                                Err(error) => {
                                    may_enable_airplane_mode = false;
                                    command_error = Some(format!(
                                        "Could not verify hotspot state; Airplane Mode was not applied: {error}"
                                    ));
                                }
                                Ok(Some(path)) => match bus.stop_wifi_hotspot(&path) {
                                    Ok(()) => {
                                        active_hotspot = None;
                                        active_hotspot_credentials = None;
                                    },
                                    Err(error) => {
                                        may_enable_airplane_mode = false;
                                        command_error = Some(format!(
                                            "Could not stop Wi-Fi hotspot; Airplane Mode was not applied: {error}"
                                        ));
                                    }
                                },
                                Ok(None) => {
                                    active_hotspot = None;
                                    active_hotspot_credentials = None;
                                },
                            }

                            if may_enable_airplane_mode {
                                match (bus.network_snapshot(), bus.bluetooth_snapshot()) {
                                    (Ok(network), Ok(bluetooth)) => {
                                        let saved = SavedRadioStates {
                                            wifi_enabled: network.wifi_enabled,
                                            wwan_enabled: network.wwan_enabled,
                                            bluetooth_adapters: bluetooth.adapters
                                                .iter()
                                                .map(|adapter| (
                                                    adapter.object_path.clone(),
                                                    adapter.powered,
                                                ))
                                                .collect(),
                                            bluetooth_available: true,
                                        };

                                        let mut errors = Vec::new();

                                        if let Err(error) = bus.set_wifi_enabled(false) {
                                            errors.push(format!("Wi-Fi: {error}"));
                                        }
                                        if let Err(error) = bus.set_wwan_enabled(false) {
                                            errors.push(format!("Mobile broadband: {error}"));
                                        }
                                        for (path, powered) in &saved.bluetooth_adapters {
                                            if *powered {
                                                if let Err(error) =
                                                    bus.set_bluetooth_adapter_power(path, false)
                                                {
                                                    errors.push(format!("Bluetooth: {error}"));
                                                }
                                            }
                                        }

                                        if errors.is_empty() {
                                            saved_radio_states = Some(saved);
                                            command_error = None;
                                        } else {
                                            let mut rollback_errors = Vec::new();

                                            if let Err(error) = bus.set_wifi_enabled(saved.wifi_enabled) {
                                                rollback_errors.push(format!("Wi-Fi: {error}"));
                                            }
                                            if let Err(error) = bus.set_wwan_enabled(saved.wwan_enabled) {
                                                rollback_errors.push(format!("Mobile broadband: {error}"));
                                            }
                                            for (path, powered) in &saved.bluetooth_adapters {
                                                if let Err(error) =
                                                    bus.set_bluetooth_adapter_power(path, *powered)
                                                {
                                                    rollback_errors.push(format!("Bluetooth: {error}"));
                                                }
                                            }

                                            if rollback_errors.is_empty() {
                                                saved_radio_states = None;
                                                command_error = Some(format!(
                                                    "Airplane Mode could not be enabled; the original radio states were restored: {}",
                                                    errors.join("; ")
                                                ));
                                            } else {
                                                saved_radio_states = Some(saved);
                                                command_error = Some(format!(
                                                    "Airplane Mode was only partially applied, and restoring the original radio states also failed. Turn Airplane Mode off to retry restoration. Disable errors: {}. Restore errors: {}",
                                                    errors.join("; "),
                                                    rollback_errors.join("; ")
                                                ));
                                            }
                                        }
                                    }
                                    (Err(error), _) => {
                                        command_error = Some(format!(
                                            "Could not read network radio states; Airplane Mode was not applied: {error}"
                                        ));
                                    }
                                    (_, Err(error)) => {
                                        command_error = Some(format!(
                                            "Could not inspect Bluetooth; Airplane Mode was not applied: {error}"
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    Ok(NetworkCommand::SetAirplaneMode(false)) => {
                        if let Some(saved) = saved_radio_states.as_ref() {
                            let mut errors = Vec::new();

                            if let Err(error) = bus.set_wifi_enabled(saved.wifi_enabled) {
                                errors.push(format!("Wi-Fi: {error}"));
                            }
                            if let Err(error) = bus.set_wwan_enabled(saved.wwan_enabled) {
                                errors.push(format!("Mobile broadband: {error}"));
                            }
                            for (path, powered) in &saved.bluetooth_adapters {
                                if let Err(error) =
                                    bus.set_bluetooth_adapter_power(path, *powered)
                                {
                                    errors.push(format!("Bluetooth: {error}"));
                                }
                            }

                            if errors.is_empty() {
                                let bluetooth_available = saved.bluetooth_available;
                                saved_radio_states = None;
                                command_error = if bluetooth_available {
                                    None
                                } else {
                                    Some(
                                        "Wi-Fi and mobile broadband were restored, but Bluetooth was unavailable when Airplane Mode was enabled, so its previous state could not be restored.".to_string(),
                                    )
                                };
                            } else {
                                command_error = Some(format!(
                                    "Some radio states could not be restored; Airplane Mode remains active so you can retry: {}",
                                    errors.join("; ")
                                ));
                            }
                        } else {
                            command_error = Some(
                                "No saved radio states are available to restore. Toggle Airplane Mode off and on again to establish a saved state."
                                    .to_string(),
                            );
                        }
                    }
                    Ok(NetworkCommand::StartHotspot {
                        device_path,
                        ssid,
                        password,
                    }) => {
                        match bus.active_wifi_hotspot() {
                            Err(error) => {
                                command_error = Some(format!(
                                    "Could not verify existing hotspot state: {error}"
                                ));
                            }
                            Ok(Some(path)) => {
                                active_hotspot = Some(path);
                                command_error = Some(
                                    "A Wi-Fi hotspot is already active.".to_string()
                                );
                            }
                            Ok(None) => match bus.start_wifi_hotspot(&device_path, &ssid, &password) {
                                Ok(path) => {
                                    active_hotspot = Some(path);
                                    active_hotspot_credentials = Some((ssid, password));
                                    command_error = None;
                                }
                                Err(error) => {
                                    command_error = Some(format!(
                                        "Could not start Wi-Fi hotspot: {error}"
                                    ));
                                }
                            },
                        }
                    }
                    Ok(NetworkCommand::ConfigureHotspot {
                        device_path,
                        ssid,
                        password,
                    }) => {
                        let previous_credentials = active_hotspot_credentials.clone();
                        let hotspot_path = match active_hotspot.clone() {
                            Some(path) => Ok(Some(path)),
                            None => bus.active_wifi_hotspot(),
                        };

                        command_error = match hotspot_path {
                            Err(error) => Some(format!(
                                "Could not verify the active hotspot before reconfiguration: {error}"
                            )),
                            Ok(None) => Some(
                                "There is no active hotspot to reconfigure.".to_string()
                            ),
                            Ok(Some(path)) => match bus.stop_wifi_hotspot(&path) {
                                Err(error) => Some(format!(
                                    "Could not stop the existing hotspot; its settings were unchanged: {error}"
                                )),
                                Ok(()) => {
                                    active_hotspot = None;
                                    active_hotspot_credentials = None;

                                    match bus.start_wifi_hotspot(&device_path, &ssid, &password) {
                                        Ok(new_path) => {
                                            active_hotspot = Some(new_path);
                                            active_hotspot_credentials = Some((ssid, password));
                                            None
                                        }
                                        Err(start_error) => {
                                            match previous_credentials {
                                                Some((old_ssid, old_password)) => {
                                                    match bus.start_wifi_hotspot(
                                                        &device_path,
                                                        &old_ssid,
                                                        &old_password,
                                                    ) {
                                                        Ok(restored_path) => {
                                                            active_hotspot = Some(restored_path);
                                                            active_hotspot_credentials = Some((
                                                                old_ssid,
                                                                old_password,
                                                            ));
                                                            Some(format!(
                                                                "Could not apply the new hotspot settings: {start_error}. The previous hotspot was restored."
                                                            ))
                                                        }
                                                        Err(restore_error) => Some(format!(
                                                            "Could not apply the new hotspot settings: {start_error}. Restoring the previous hotspot also failed: {restore_error}"
                                                        )),
                                                    }
                                                }
                                                None => Some(format!(
                                                    "Could not apply the new hotspot settings: {start_error}. The previous hotspot credentials were unavailable, so it remains stopped."
                                                )),
                                            }
                                        }
                                    }
                                }
                            },
                        };
                    }
                    Ok(NetworkCommand::StopHotspot) => {
                        let hotspot_path = match active_hotspot.clone() {
                            Some(path) => Ok(Some(path)),
                            None => bus.active_wifi_hotspot(),
                        };

                        command_error = match hotspot_path {
                            Err(error) => Some(format!(
                                "Could not verify hotspot state: {error}"
                            )),
                            Ok(None) => {
                                active_hotspot = None;
                                active_hotspot_credentials = None;
                                None
                            }
                            Ok(Some(path)) => match bus.stop_wifi_hotspot(&path) {
                                Ok(()) => {
                                    active_hotspot = None;
                                    active_hotspot_credentials = None;
                                    None
                                }
                                Err(error) => {
                                    active_hotspot = Some(path);
                                    Some(format!("Could not stop Wi-Fi hotspot: {error}"))
                                }
                            },
                        };
                    }
                    Ok(NetworkCommand::Scan(path)) => {
                        command_error = bus
                            .request_wifi_scan(&path)
                            .err()
                            .map(|error| format!("Wi-Fi scan request failed: {error}"));
                    }
                    Ok(NetworkCommand::ConnectHidden {
                        device_path,
                        ssid,
                        password,
                    }) => {
                        command_error = bus
                            .connect_hidden_wifi(&device_path, &ssid, &password)
                            .err()
                            .map(|error| format!("Could not connect to hidden network: {error}"));
                    }
                    Ok(NetworkCommand::LoadSavedNetworks) => {
                        match bus.saved_wifi_networks() {
                            Ok(networks) => {
                                saved_networks = networks;
                                command_error = None;
                            }
                            Err(error) => {
                                command_error = Some(format!(
                                    "Could not load saved Wi-Fi networks: {error}"
                                ));
                            }
                        }
                    }
                    Ok(NetworkCommand::ConnectSaved {
                        profile_path,
                        device_path,
                    }) => {
                        command_error = bus
                            .activate_saved_wifi(&profile_path, &device_path)
                            .err()
                            .map(|error| format!("Could not connect to saved network: {error}"));
                    }
                    Ok(NetworkCommand::ForgetSaved { profile_path }) => {
                        match bus.forget_saved_wifi(&profile_path) {
                            Ok(()) => match bus.saved_wifi_networks() {
                                Ok(networks) => {
                                    saved_networks = networks;
                                    command_error = None;
                                }
                                Err(error) => {
                                    command_error = Some(format!(
                                        "Network forgotten, but the saved list could not be refreshed: {error}"
                                    ));
                                }
                            },
                            Err(error) => {
                                command_error = Some(format!(
                                    "Could not forget saved network: {error}"
                                ));
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }

                let mut result = read_page_data(&bus, saved_radio_states.is_some());
                if let Ok(data) = &mut result {
                    data.saved_networks = saved_networks.clone();
                    match bus.active_wifi_hotspot() {
                        Ok(Some(path)) => {
                            active_hotspot = Some(path);
                            data.hotspot_enabled = true;
                        }
                        Ok(None) => {
                            active_hotspot = None;
                            data.hotspot_enabled = false;
                        }
                        Err(_) => {
                            data.hotspot_enabled = active_hotspot.is_some();
                        }
                    }
                    data.hotspot_credentials = if active_hotspot.is_some() {
                        active_hotspot_credentials.clone()
                    } else {
                        None
                    };
                    if let Some(error) = command_error.take() {
                        data.feedback = Some(match data.feedback.take() {
                            Some(existing) => format!("{existing}\n{error}"),
                            None => error,
                        });
                    }
                }

                let _ = data_sender.send(result);
            }
        })
        .expect("Could not start Vanta network monitor");

    (data_receiver, command_sender)
}

fn make_wifi_signal_indicator(signal_strength: Option<u8>) -> gtk4::Image {
    let level = match signal_strength.unwrap_or(0).min(100) {
        0..=14 => "none",
        15..=34 => "weak",
        35..=59 => "ok",
        60..=84 => "good",
        _ => "excellent",
    };
    let image = gtk4::Image::from_icon_name(&format!("network-wireless-signal-{level}-symbolic"));
    image.set_pixel_size(20);
    image.set_valign(gtk4::Align::Center);
    image
}

fn make_wifi_lock_indicator() -> gtk4::Image {
    let image = gtk4::Image::from_icon_name("network-wireless-encrypted-symbolic");
    image.set_pixel_size(16);
    image.set_valign(gtk4::Align::Center);
    image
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

fn append_saved_wifi_rows(
    container: &GtkBox,
    networks: &[SavedWifiNetwork],
    device_path: Option<String>,
    sender: &Sender<NetworkCommand>,
    status: &Label,
) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }

    if networks.is_empty() {
        let empty = Label::new(Some("No saved Wi-Fi networks."));
        empty.set_xalign(0.0);
        empty.add_css_class("card-description");
        container.append(&empty);
        return;
    }

    for network in networks {
        let row = GtkBox::new(Orientation::Horizontal, 10);
        row.set_margin_top(6);
        row.set_margin_bottom(6);

        let details = GtkBox::new(Orientation::Vertical, 2);
        details.set_hexpand(true);

        let name = Label::new(Some(&network.ssid));
        name.set_xalign(0.0);
        name.set_wrap(true);
        name.add_css_class("card-title");

        let security = if network.secured {
            "Secured"
        } else {
            "Open network"
        };
        let description = Label::new(Some(security));
        description.set_xalign(0.0);
        description.add_css_class("card-description");

        details.append(&name);
        details.append(&description);
        row.append(&details);

        let connect = Button::with_label("Connect");
        connect.set_sensitive(device_path.is_some());
        let profile_path = network.object_path.clone();
        let target_device = device_path.clone();
        let connect_sender = sender.clone();
        let connect_status = status.clone();
        connect.connect_clicked(move |_| {
            let Some(device_path) = target_device.clone() else {
                connect_status.set_text("No Wi-Fi adapter is available.");
                return;
            };

            if connect_sender
                .send(NetworkCommand::ConnectSaved {
                    profile_path: profile_path.clone(),
                    device_path,
                })
                .is_ok()
            {
                connect_status.set_text("Connecting to saved Wi-Fi network…");
            } else {
                connect_status.set_text("Could not submit the connection request.");
            }
        });
        row.append(&connect);

        let forget = Button::with_label("Forget");
        let profile_path = network.object_path.clone();
        let forget_sender = sender.clone();
        let forget_status = status.clone();
        forget.connect_clicked(move |_| {
            if forget_sender
                .send(NetworkCommand::ForgetSaved {
                    profile_path: profile_path.clone(),
                })
                .is_ok()
            {
                forget_status.set_text("Removing saved Wi-Fi network…");
            } else {
                forget_status.set_text("Could not submit the forget request.");
            }
        });
        row.append(&forget);
        container.append(&row);
    }
}

pub fn make_network_page() -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 10);
    page.set_hexpand(true);
    page.set_halign(gtk4::Align::Fill);
    page.set_margin_top(8);
    page.set_margin_bottom(24);
    page.set_margin_start(8);
    page.set_margin_end(24);

    let title = Label::new(Some("Network"));
    title.set_xalign(0.0);
    title.add_css_class("page-title");

    page.append(&title);

    let controls = GtkBox::new(Orientation::Vertical, 8);
    controls.set_hexpand(true);

    let wifi_control = GtkBox::new(Orientation::Horizontal, 8);
    wifi_control.set_hexpand(true);
    let wifi_label = Label::new(Some("Wi-Fi"));
    wifi_label.set_xalign(0.0);
    wifi_label.set_hexpand(true);
    let wifi_toggle = Switch::new();
    wifi_toggle.set_valign(gtk4::Align::Center);
    wifi_control.append(&wifi_label);
    wifi_control.append(&wifi_toggle);
    controls.append(&wifi_control);

    let airplane_control = GtkBox::new(Orientation::Horizontal, 8);
    airplane_control.set_hexpand(true);
    let airplane_label = Label::new(Some("Airplane Mode"));
    airplane_label.set_xalign(0.0);
    airplane_label.set_hexpand(true);
    let airplane_toggle = Switch::new();
    airplane_toggle.set_valign(gtk4::Align::Center);
    airplane_control.append(&airplane_label);
    airplane_control.append(&airplane_toggle);
    controls.append(&airplane_control);

    let hotspot_control = GtkBox::new(Orientation::Horizontal, 8);
    hotspot_control.set_hexpand(true);
    let hotspot_label = Label::new(Some("Wi-Fi Hotspot"));
    hotspot_label.set_xalign(0.0);
    hotspot_label.set_hexpand(true);
    let hotspot_toggle = Switch::new();
    hotspot_toggle.set_valign(gtk4::Align::Center);
    hotspot_control.append(&hotspot_label);
    hotspot_control.append(&hotspot_toggle);
    controls.append(&hotspot_control);

    let configure_hotspot_button = Button::with_label("Configure Hotspot");
    configure_hotspot_button.set_halign(gtk4::Align::Start);
    controls.append(&configure_hotspot_button);

    let saved_networks_button = Button::with_label("Saved Networks");
    saved_networks_button.set_halign(gtk4::Align::Start);
    controls.append(&saved_networks_button);

    let hidden_network_button = Button::with_label("Connect to Hidden Network");
    hidden_network_button.set_halign(gtk4::Align::Start);
    controls.append(&hidden_network_button);
    page.append(&controls);

    let hotspot_details = GtkBox::new(Orientation::Vertical, 10);
    hotspot_details.set_hexpand(true);
    hotspot_details.set_margin_top(8);
    hotspot_details.set_margin_bottom(8);
    hotspot_details.set_visible(false);

    let hotspot_details_title = Label::new(Some("Connect to this hotspot"));
    hotspot_details_title.set_xalign(0.0);
    hotspot_details_title.add_css_class("section-title");
    hotspot_details.append(&hotspot_details_title);

    let hotspot_details_description = Label::new(Some(
        "Scan this QR code with your phone camera, or enter the network name and password manually.",
    ));
    hotspot_details_description.set_xalign(0.0);
    hotspot_details_description.set_wrap(true);
    hotspot_details.append(&hotspot_details_description);

    let hotspot_qr = DrawingArea::new();
    hotspot_qr.set_content_width(200);
    hotspot_qr.set_content_height(200);
    hotspot_qr.set_halign(gtk4::Align::Start);

    let hotspot_qr_data = Rc::new(RefCell::new(None::<(Vec<qrcode::Color>, usize)>));
    hotspot_qr.set_draw_func({
        let qr_data = Rc::clone(&hotspot_qr_data);
        move |_, context, width, height| {
            let _ = context.save();
            context.set_source_rgb(1.0, 1.0, 1.0);
            let _ = context.paint();

            if let Some((colors, module_count)) = qr_data.borrow().as_ref() {
                let quiet_zone = 4.0;
                let modules = *module_count as f64;
                let scale = (width.min(height) as f64) / (modules + quiet_zone * 2.0);
                let origin_x = (width as f64 - (modules + quiet_zone * 2.0) * scale) / 2.0;
                let origin_y = (height as f64 - (modules + quiet_zone * 2.0) * scale) / 2.0;

                context.set_source_rgb(0.0, 0.0, 0.0);
                for (index, color) in colors.iter().enumerate() {
                    if *color == qrcode::Color::Dark {
                        let x = (index % *module_count) as f64;
                        let y = (index / *module_count) as f64;
                        context.rectangle(
                            origin_x + (x + quiet_zone) * scale,
                            origin_y + (y + quiet_zone) * scale,
                            scale,
                            scale,
                        );
                    }
                }
                let _ = context.fill();
            }

            let _ = context.restore();
        }
    });
    hotspot_details.append(&hotspot_qr);

    let hotspot_name_label = Label::new(None);
    hotspot_name_label.set_xalign(0.0);
    hotspot_name_label.set_selectable(true);
    hotspot_name_label.set_wrap(true);
    hotspot_details.append(&hotspot_name_label);

    let hotspot_password_label = Label::new(None);
    hotspot_password_label.set_xalign(0.0);
    hotspot_password_label.set_selectable(true);
    hotspot_password_label.set_wrap(true);
    hotspot_details.append(&hotspot_password_label);

    page.append(&hotspot_details);

    let wifi_heading = Label::new(Some("Nearby Wi-Fi networks"));
    wifi_heading.set_xalign(0.0);
    wifi_heading.add_css_class("section-title");
    page.append(&wifi_heading);

    let scan_button = Button::with_label("Scan for networks");
    scan_button.set_halign(gtk4::Align::Start);
    page.append(&scan_button);

    let scan_feedback = GtkBox::new(Orientation::Horizontal, 8);
    scan_feedback.set_hexpand(true);
    let scan_spinner = Spinner::new();
    scan_spinner.set_visible(false);
    let scan_status = Label::new(Some("Not scanning."));
    scan_status.set_xalign(0.0);
    scan_status.set_hexpand(true);
    scan_status.set_wrap(true);
    scan_status.add_css_class("card-description");
    scan_feedback.append(&scan_spinner);
    scan_feedback.append(&scan_status);
    page.append(&scan_feedback);

    let network_list = GtkBox::new(Orientation::Vertical, 0);
    network_list.set_hexpand(true);
    network_list.set_halign(gtk4::Align::Fill);
    network_list.set_margin_top(8);
    network_list.set_margin_bottom(8);
    append_wifi_rows(&network_list, &[], "Waiting for the first scan…");
    page.append(&network_list);

    let (receiver, command_sender) = start_network_worker();

    let updating_controls = Rc::new(Cell::new(false));
    let wifi_device_path = Rc::new(RefCell::new(None::<String>));
    let hotspot_credentials = Rc::new(RefCell::new(None::<(String, String)>));

    wifi_toggle.connect_state_set({
        let sender = command_sender.clone();
        let updating = Rc::clone(&updating_controls);
        move |_, enabled| {
            if !updating.get() {
                let _ = sender.send(NetworkCommand::SetWifi(enabled));
            }
            gtk4::glib::Propagation::Stop
        }
    });

    airplane_toggle.connect_state_set({
        let sender = command_sender.clone();
        let updating = Rc::clone(&updating_controls);
        move |_, enabled| {
            if updating.get() {
                return gtk4::glib::Propagation::Stop;
            }

            if enabled {
                let dialog = gtk4::Dialog::new();
                dialog.set_title(Some("Enable Airplane Mode?"));
                dialog.set_modal(true);
                dialog.set_default_width(440);

                let content = dialog.content_area();
                content.set_spacing(10);
                content.set_margin_top(16);
                content.set_margin_bottom(16);
                content.set_margin_start(16);
                content.set_margin_end(16);

                let warning = Label::new(Some(
                    "Airplane Mode will turn off Wi-Fi, Bluetooth, and mobile broadband. \
                    Wireless connections will be unavailable until you turn Airplane Mode off. \
                    Do you want to continue?",
                ));
                warning.set_xalign(0.0);
                warning.set_wrap(true);
                content.append(&warning);

                dialog.add_button("Cancel", ResponseType::Cancel);
                dialog.add_button("Enable Airplane Mode", ResponseType::Accept);
                dialog.set_default_response(ResponseType::Cancel);

                let sender_for_response = sender.clone();
                dialog.connect_response(move |dialog, response| {
                    if response == ResponseType::Accept {
                        let _ = sender_for_response.send(NetworkCommand::SetAirplaneMode(true));
                    }
                    dialog.close();
                });

                dialog.present();
            } else {
                let _ = sender.send(NetworkCommand::SetAirplaneMode(false));
            }

            gtk4::glib::Propagation::Stop
        }
    });

    hotspot_toggle.connect_state_set({
        let sender = command_sender.clone();
        let device_path = Rc::clone(&wifi_device_path);
        let updating = Rc::clone(&updating_controls);
        let status = scan_status.clone();
        let toggle = hotspot_toggle.clone();

        move |_, enabled| {
            if updating.get() {
                return gtk4::glib::Propagation::Stop;
            }

            if !enabled {
                if sender.send(NetworkCommand::StopHotspot).is_err() {
                    status.set_text("Could not submit the hotspot stop request.");
                } else {
                    status.set_text("Stopping Wi-Fi hotspot…");
                }
                return gtk4::glib::Propagation::Stop;
            }

            let Some(device_path) = device_path.borrow().clone() else {
                toggle.set_state(false);
                status.set_text("No Wi-Fi adapter is available for a hotspot.");
                return gtk4::glib::Propagation::Stop;
            };

            let dialog = gtk4::Dialog::new();
            dialog.set_title(Some("Set Up Wi-Fi Hotspot"));
            dialog.set_modal(true);
            dialog.set_default_width(420);

            let content = dialog.content_area();
            content.set_spacing(10);
            content.set_margin_top(16);
            content.set_margin_bottom(16);
            content.set_margin_start(16);
            content.set_margin_end(16);

            let description = Label::new(Some(
                "Choose a network name and a WPA password of at least 8 characters.",
            ));
            description.set_xalign(0.0);
            description.set_wrap(true);
            content.append(&description);

            let ssid_entry = Entry::new();
            ssid_entry.set_placeholder_text(Some("Hotspot name (SSID)"));
            ssid_entry.set_max_length(32);
            ssid_entry.set_hexpand(true);
            content.append(&ssid_entry);

            let password_entry = PasswordEntry::new();
            password_entry.set_placeholder_text(Some("WPA password (8–63 characters)"));
            password_entry.set_show_peek_icon(true);
            password_entry.set_hexpand(true);
            content.append(&password_entry);

            dialog.add_button("Cancel", ResponseType::Cancel);
            dialog.add_button("Start Hotspot", ResponseType::Accept);
            dialog.set_default_response(ResponseType::Accept);

            let sender_for_response = sender.clone();
            let status_for_response = status.clone();
            let toggle_for_response = toggle.clone();

            dialog.connect_response(move |dialog, response| {
                if response == ResponseType::Accept {
                    let ssid = ssid_entry.text().trim().to_string();
                    let password = password_entry.text().to_string();

                    if ssid.is_empty() || ssid.len() > 32 {
                        status_for_response
                            .set_text("Enter a hotspot name between 1 and 32 bytes.");
                        return;
                    }

                    let valid_password = (8..=63).contains(&password.len())
                        || (password.len() == 64
                            && password.bytes().all(|byte| byte.is_ascii_hexdigit()));

                    if !valid_password {
                        status_for_response.set_text(
                            "Use a WPA password of 8–63 characters or 64 hexadecimal digits.",
                        );
                        return;
                    }

                    if sender_for_response
                        .send(NetworkCommand::StartHotspot {
                            device_path: device_path.clone(),
                            ssid,
                            password,
                        })
                        .is_err()
                    {
                        toggle_for_response.set_state(false);
                        status_for_response.set_text(
                            "Could not submit the hotspot request: network worker unavailable.",
                        );
                    } else {
                        status_for_response.set_text("Starting Wi-Fi hotspot…");
                    }
                } else {
                    toggle_for_response.set_state(false);
                }

                dialog.close();
            });

            dialog.present();
            gtk4::glib::Propagation::Stop
        }
    });

    configure_hotspot_button.connect_clicked({
        let sender = command_sender.clone();
        let device_path = Rc::clone(&wifi_device_path);
        let credentials = Rc::clone(&hotspot_credentials);
        let status = scan_status.clone();

        move |_| {
            let Some(device_path) = device_path.borrow().clone() else {
                status.set_text("No Wi-Fi adapter is available to configure a hotspot.");
                return;
            };

            let current = credentials.borrow().clone();
            let dialog = gtk4::Dialog::new();
            dialog.set_title(Some("Configure Wi-Fi Hotspot"));
            dialog.set_modal(true);
            dialog.set_default_width(420);

            let content = dialog.content_area();
            content.set_spacing(10);
            content.set_margin_top(16);
            content.set_margin_bottom(16);
            content.set_margin_start(16);
            content.set_margin_end(16);

            let description = Label::new(Some(
                "Change the hotspot name and password. Applying these settings will restart the hotspot.",
            ));
            description.set_xalign(0.0);
            description.set_wrap(true);
            content.append(&description);

            let ssid_entry = Entry::new();
            ssid_entry.set_placeholder_text(Some("Hotspot name (SSID)"));
            ssid_entry.set_max_length(32);
            ssid_entry.set_hexpand(true);
            if let Some((ssid, _)) = &current {
                ssid_entry.set_text(ssid);
            }
            content.append(&ssid_entry);

            let password_entry = PasswordEntry::new();
            password_entry.set_placeholder_text(Some("WPA password (8–63 characters)"));
            password_entry.set_show_peek_icon(true);
            password_entry.set_hexpand(true);
            if let Some((_, password)) = &current {
                password_entry.set_text(password);
            }
            content.append(&password_entry);

            dialog.add_button("Cancel", ResponseType::Cancel);
            dialog.add_button("Apply Changes", ResponseType::Accept);
            dialog.set_default_response(ResponseType::Accept);

            let sender_for_response = sender.clone();
            let status_for_response = status.clone();
            dialog.connect_response(move |dialog, response| {
                if response == ResponseType::Accept {
                    let ssid = ssid_entry.text().trim().to_string();
                    let password = password_entry.text().to_string();

                    if ssid.is_empty() || ssid.len() > 32 {
                        status_for_response
                            .set_text("Enter a hotspot name between 1 and 32 bytes.");
                        return;
                    }

                    let valid_password = (8..=63).contains(&password.len())
                        || (password.len() == 64
                            && password.bytes().all(|byte| byte.is_ascii_hexdigit()));
                    if !valid_password {
                        status_for_response.set_text(
                            "Use a WPA password of 8–63 characters or 64 hexadecimal digits.",
                        );
                        return;
                    }

                    if sender_for_response
                        .send(NetworkCommand::ConfigureHotspot {
                            device_path: device_path.clone(),
                            ssid,
                            password,
                        })
                        .is_err()
                    {
                        status_for_response.set_text(
                            "Could not submit hotspot changes: network worker unavailable.",
                        );
                    } else {
                        status_for_response.set_text("Updating Wi-Fi hotspot…");
                    }
                }
                dialog.close();
            });

            dialog.present();
        }
    });

    let scan_in_progress = Rc::new(Cell::new(false));

    let saved_dialog = Rc::new(RefCell::new(None::<(gtk4::Dialog, GtkBox)>));
    let saved_networks_key = Rc::new(RefCell::new(None::<Vec<(String, String, bool)>>));

    saved_networks_button.connect_clicked({
        let sender = command_sender.clone();
        let dialog_state = Rc::clone(&saved_dialog);
        let displayed_key = Rc::clone(&saved_networks_key);
        let status = scan_status.clone();

        move |_| {
            if let Some((dialog, _)) = dialog_state.borrow().as_ref() {
                if dialog.is_visible() {
                    dialog.present();
                    return;
                }
            }

            let dialog = gtk4::Dialog::new();
            dialog.set_title(Some("Saved Wi-Fi Networks"));
            dialog.set_modal(true);
            dialog.set_default_width(520);
            dialog.set_default_height(420);

            let content = dialog.content_area();
            content.set_spacing(10);
            content.set_margin_top(16);
            content.set_margin_bottom(16);
            content.set_margin_start(16);
            content.set_margin_end(16);

            let rows = GtkBox::new(Orientation::Vertical, 0);
            let loading = Label::new(Some("Loading saved networks…"));
            loading.set_xalign(0.0);
            loading.add_css_class("card-description");
            rows.append(&loading);

            let scroll = ScrolledWindow::new();
            scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
            scroll.set_min_content_height(260);
            scroll.set_child(Some(&rows));
            content.append(&scroll);

            dialog.add_button("Close", ResponseType::Close);
            dialog.connect_response(|dialog, _| dialog.close());

            *dialog_state.borrow_mut() = Some((dialog.clone(), rows));
            *displayed_key.borrow_mut() = None;

            if sender.send(NetworkCommand::LoadSavedNetworks).is_err() {
                status.set_text("Could not load saved networks: network worker unavailable.");
            }

            dialog.present();
        }
    });

    hidden_network_button.connect_clicked({
        let sender = command_sender.clone();
        let device_path = Rc::clone(&wifi_device_path);
        let status = scan_status.clone();

        move |_| {
            let Some(device_path) = device_path.borrow().clone() else {
                status.set_text("No Wi-Fi adapter is available.");
                return;
            };

            let dialog = gtk4::Dialog::new();
            dialog.set_title(Some("Connect to Hidden Network"));
            dialog.set_modal(true);
            dialog.set_default_width(420);

            let content = dialog.content_area();
            content.set_spacing(10);
            content.set_margin_top(16);
            content.set_margin_bottom(16);
            content.set_margin_start(16);
            content.set_margin_end(16);

            let description = Label::new(Some(
                "Enter the network name and its password, if required.",
            ));
            description.set_xalign(0.0);
            description.set_wrap(true);
            content.append(&description);

            let ssid_entry = Entry::new();
            ssid_entry.set_placeholder_text(Some("Network name (SSID)"));
            ssid_entry.set_hexpand(true);
            content.append(&ssid_entry);

            let password_entry = PasswordEntry::new();
            password_entry
                .set_placeholder_text(Some("Wi-Fi password (leave blank for open networks)"));
            password_entry.set_show_peek_icon(true);
            password_entry.set_hexpand(true);
            content.append(&password_entry);

            dialog.add_button("Cancel", ResponseType::Cancel);
            dialog.add_button("Connect", ResponseType::Accept);
            dialog.set_default_response(ResponseType::Accept);

            let sender_for_response = sender.clone();
            let status_for_response = status.clone();

            dialog.connect_response(move |dialog, response| {
                if response == ResponseType::Accept {
                    let ssid = ssid_entry.text().trim().to_string();
                    let password = password_entry.text().to_string();

                    if ssid.is_empty() {
                        status_for_response.set_text("Enter the hidden Wi-Fi network name.");
                        return;
                    }

                    if sender_for_response
                        .send(NetworkCommand::ConnectHidden {
                            device_path: device_path.clone(),
                            ssid,
                            password,
                        })
                        .is_err()
                    {
                        status_for_response.set_text(
                            "Could not submit the connection request: network worker unavailable.",
                        );
                    } else {
                        status_for_response.set_text("Connecting to hidden Wi-Fi network…");
                    }
                }

                dialog.close();
            });

            dialog.present();
        }
    });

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

    let wifi_for_timer = wifi_toggle.clone();
    let airplane_for_timer = airplane_toggle.clone();
    let hotspot_for_timer = hotspot_toggle.clone();
    let hotspot_credentials_for_timer = Rc::clone(&hotspot_credentials);
    let hotspot_details_for_timer = hotspot_details.clone();
    let hotspot_qr_for_timer = hotspot_qr.clone();
    let hotspot_qr_data_for_timer = Rc::clone(&hotspot_qr_data);
    let hotspot_name_for_timer = hotspot_name_label.clone();
    let hotspot_password_for_timer = hotspot_password_label.clone();
    let access_points_for_timer = network_list.clone();
    let updating_for_timer = Rc::clone(&updating_controls);
    let wifi_path_for_timer = Rc::clone(&wifi_device_path);
    let scanning_for_timer = Rc::clone(&scan_in_progress);
    let scan_button_for_timer = scan_button.clone();
    let scan_spinner_for_timer = scan_spinner.clone();
    let scan_status_for_timer = scan_status.clone();
    let saved_dialog_for_timer = Rc::clone(&saved_dialog);
    let saved_networks_key_for_timer = Rc::clone(&saved_networks_key);
    let sender_for_saved_rows = command_sender.clone();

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
                    let credentials_changed = hotspot_credentials_for_timer.borrow().as_ref()
                        != data.hotspot_credentials.as_ref();

                    *hotspot_credentials_for_timer.borrow_mut() = data.hotspot_credentials.clone();

                    if credentials_changed {
                        if let Some((ssid, password)) = data.hotspot_credentials.as_ref() {
                            let escape_wifi_value = |value: &str| {
                                let mut escaped = String::with_capacity(value.len());
                                for character in value.chars() {
                                    if matches!(character, '\\' | ';' | ',' | ':') {
                                        escaped.push('\\');
                                    }
                                    escaped.push(character);
                                }
                                escaped
                            };

                            let payload = format!(
                                "WIFI:T:WPA;S:{};P:{};;",
                                escape_wifi_value(ssid),
                                escape_wifi_value(password),
                            );

                            match qrcode::QrCode::new(payload.as_bytes()) {
                                Ok(code) => {
                                    *hotspot_qr_data_for_timer.borrow_mut() =
                                        Some((code.to_colors(), code.width()));
                                    hotspot_name_for_timer
                                        .set_text(&format!("Network name: {ssid}"));
                                    hotspot_password_for_timer
                                        .set_text(&format!("Password: {password}"));
                                    hotspot_qr_for_timer.queue_draw();
                                }
                                Err(error) => {
                                    *hotspot_qr_data_for_timer.borrow_mut() = None;
                                    scan_status_for_timer.set_text(&format!(
                                        "Could not generate hotspot QR code: {error}"
                                    ));
                                }
                            }
                        } else {
                            *hotspot_qr_data_for_timer.borrow_mut() = None;
                            hotspot_name_for_timer.set_text("");
                            hotspot_password_for_timer.set_text("");
                            hotspot_qr_for_timer.queue_draw();
                        }
                    }

                    hotspot_details_for_timer
                        .set_visible(data.hotspot_enabled && data.hotspot_credentials.is_some());

                    updating_for_timer.set(true);
                    wifi_for_timer.set_state(data.wifi_enabled);
                    airplane_for_timer.set_state(data.airplane_mode_enabled);
                    hotspot_for_timer.set_state(data.hotspot_enabled);
                    updating_for_timer.set(false);

                    wifi_for_timer.set_sensitive(
                        data.networking_enabled
                            && data.wifi_hardware_enabled != Some(false)
                            && !data.airplane_mode_enabled,
                    );
                    airplane_for_timer.set_sensitive(true);
                    hotspot_for_timer.set_sensitive(
                        data.hotspot_enabled
                            || (data.networking_enabled
                                && data.wifi_enabled
                                && data.wifi_hardware_enabled != Some(false)
                                && !data.airplane_mode_enabled),
                    );

                    *wifi_path_for_timer.borrow_mut() = data.wifi_device_path.clone();

                    if let Some((dialog, rows)) = saved_dialog_for_timer.borrow().as_ref() {
                        if dialog.is_visible() {
                            let key: Vec<(String, String, bool)> = data
                                .saved_networks
                                .iter()
                                .map(|network| {
                                    (
                                        network.object_path.clone(),
                                        network.ssid.clone(),
                                        network.secured,
                                    )
                                })
                                .collect();

                            if saved_networks_key_for_timer.borrow().as_ref() != Some(&key) {
                                append_saved_wifi_rows(
                                    rows,
                                    &data.saved_networks,
                                    data.wifi_device_path.clone(),
                                    &sender_for_saved_rows,
                                    &scan_status_for_timer,
                                );
                                *saved_networks_key_for_timer.borrow_mut() = Some(key);
                            }
                        }
                    }

                    scan_button_for_timer.set_sensitive(
                        wifi_path_for_timer.borrow().is_some()
                            && data.networking_enabled
                            && data.wifi_enabled
                            && data.wifi_hardware_enabled != Some(false),
                    );

                    if let Some(feedback) = &data.feedback {
                        scan_status_for_timer.set_text(feedback);
                    } else if scan_finished {
                        if data.access_points.is_empty() {
                            scan_status_for_timer
                                .set_text("Scan complete: no nearby Wi-Fi networks found.");
                        } else {
                            let count = data.access_points.len();
                            scan_status_for_timer.set_text(&format!(
                                "Scan complete: found {count} Wi-Fi network(s)."
                            ));
                        }
                    }

                    append_wifi_rows(
                        &access_points_for_timer,
                        &data.access_points,
                        "No nearby Wi-Fi networks are currently reported. Try scanning again.",
                    );
                }
                Err(error) => {
                    if scan_finished {
                        scan_status_for_timer.set_text(&format!("Scan failed: {error}"));
                    }
                    scan_button_for_timer.set_sensitive(wifi_path_for_timer.borrow().is_some());
                    append_wifi_rows(
                        &access_points_for_timer,
                        &[],
                        "Wi-Fi scanning is unavailable.",
                    );
                    wifi_for_timer.set_sensitive(false);
                    airplane_for_timer.set_sensitive(false);
                }
            }
        }

        gtk4::glib::ControlFlow::Continue
    });

    page
}
