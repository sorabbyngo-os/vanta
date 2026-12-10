use std::{
    cell::Cell,
    rc::Rc,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use gtk4::prelude::*;
use gtk4::{Box as GtkBox, DropDown, Frame, Label, Orientation, StringList};
use vanta_system::{
    power::{BatteryState, PowerActionCapability, PowerSnapshot},
    SystemBus,
};

enum PowerCommand {
    SetProfile(String),
}

struct PowerPageData {
    summary: String,
    battery: String,
    profile_names: Vec<String>,
    profile_details: String,
    active_profile: String,
    degradation: String,
    profile_error: Option<String>,
}

fn battery_state_text(state: BatteryState) -> &'static str {
    match state {
        BatteryState::Charging => "Charging",
        BatteryState::Discharging => "Discharging",
        BatteryState::Empty => "Empty",
        BatteryState::FullyCharged => "Fully charged",
        BatteryState::PendingCharge => "Preparing to charge",
        BatteryState::PendingDischarge => "Preparing to discharge",
        BatteryState::Unknown => "Unknown",
    }
}

fn capability_text(capability: PowerActionCapability) -> &'static str {
    match capability {
        PowerActionCapability::Yes => "Available",
        PowerActionCapability::No => "Unavailable",
        PowerActionCapability::Challenge => "Authentication required",
        PowerActionCapability::NotApplicable => "Not applicable",
        PowerActionCapability::Unknown => "Unknown",
    }
}

fn format_duration(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;

    if hours > 0 {
        format!("{hours} hr {minutes} min")
    } else {
        format!("{minutes} min")
    }
}

fn describe_batteries(snapshot: &PowerSnapshot) -> String {
    if snapshot.batteries.is_empty() {
        return "No present batteries detected.".to_string();
    }

    snapshot
        .batteries
        .iter()
        .enumerate()
        .map(|(index, battery)| {
            let mut text = format!(
                "Battery {}: {:.0}% · {}",
                index + 1,
                battery.percentage,
                battery_state_text(battery.state)
            );

            let remaining = match battery.state {
                BatteryState::Discharging => battery
                    .time_to_empty_seconds
                    .map(|value| format!(" · {} remaining", format_duration(value))),
                BatteryState::Charging | BatteryState::PendingCharge => battery
                    .time_to_full_seconds
                    .map(|value| format!(" · {} until full", format_duration(value))),
                _ => None,
            };

            if let Some(remaining) = remaining {
                text.push_str(&remaining);
            }

            if battery.energy_full_wh > 0.0 {
                text.push_str(&format!(
                    "\nEnergy: {:.1} / {:.1} Wh",
                    battery.energy_wh, battery.energy_full_wh
                ));
            }

            if battery.energy_rate_w > 0.0 {
                text.push_str(&format!("\nPower rate: {:.1} W", battery.energy_rate_w));
            }

            text
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn read_page_data(bus: &SystemBus) -> Result<PowerPageData, String> {
    let snapshot = bus.power_snapshot()?;
    let battery = describe_batteries(&snapshot);

    let capabilities = format!(
        "System actions\nSuspend: {}\nHibernate: {}\nPower off: {}\nReboot: {}",
        capability_text(snapshot.capabilities.suspend),
        capability_text(snapshot.capabilities.hibernate),
        capability_text(snapshot.capabilities.power_off),
        capability_text(snapshot.capabilities.reboot),
    );

    let profile_state = snapshot.profiles;

    let (profile_names, profile_details, active_profile, degradation) = match profile_state {
        Some(profiles) => {
            let profile_details = profiles
                .profiles
                .iter()
                .map(|profile| {
                    format!(
                        "{} · Driver: {}",
                        profile.name,
                        profile.driver.as_deref().unwrap_or("Unknown")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");

            let profile_names = profiles
                .profiles
                .into_iter()
                .map(|profile| profile.name)
                .collect();

            (
                profile_names,
                profile_details,
                profiles.active_profile,
                profiles.performance_degraded.unwrap_or_default(),
            )
        }
        None => (Vec::new(), String::new(), String::new(), String::new()),
    };

    let power_source = if snapshot.on_battery {
        "Running on battery power"
    } else {
        "Connected to external power"
    };

    let lid = if snapshot.lid_present {
        if snapshot.lid_closed {
            "Laptop lid is closed"
        } else {
            "Laptop lid is open"
        }
    } else {
        "No lid sensor detected"
    };

    Ok(PowerPageData {
        summary: format!("{power_source}\n{lid}\n\n{capabilities}"),
        battery,
        profile_names,
        profile_details,
        active_profile,
        degradation,
        profile_error: None,
    })
}

fn start_power_worker() -> (
    Receiver<Result<PowerPageData, String>>,
    Sender<PowerCommand>,
) {
    let (data_sender, data_receiver) = mpsc::channel();
    let (command_sender, command_receiver) = mpsc::channel();

    thread::Builder::new()
        .name("vanta-power-monitor".to_string())
        .spawn(move || {
            let bus = match SystemBus::connect() {
                Ok(bus) => bus,
                Err(error) => {
                    let _ = data_sender.send(Err(error));
                    return;
                }
            };

            let mut profile_error: Option<String> = None;

            loop {
                match command_receiver.recv_timeout(Duration::from_secs(5)) {
                    Ok(PowerCommand::SetProfile(profile)) => {
                        profile_error = bus
                            .set_power_profile(&profile)
                            .err()
                            .map(|error| format!("Could not change power profile: {error}"));
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }

                let mut data = read_page_data(&bus);
                if let Ok(snapshot) = &mut data {
                    snapshot.profile_error = profile_error.take();
                }
                let _ = data_sender.send(data);
            }
        })
        .expect("Could not start Vanta power monitor");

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

pub fn make_power_page() -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 10);
    page.set_margin_top(8);
    page.set_margin_bottom(24);
    page.set_margin_start(8);
    page.set_margin_end(24);

    let title = Label::new(Some("Power"));
    title.set_xalign(0.0);
    title.add_css_class("page-title");

    let description = Label::new(Some(
        "Monitor battery health and manage system power behaviour.",
    ));
    description.set_xalign(0.0);
    description.set_wrap(true);
    description.add_css_class("page-description");

    page.append(&title);
    page.append(&description);

    let (source_card, source_value) = make_card("Power source", "Loading power information…");
    page.append(&source_card);

    let (battery_card, battery_value) = make_card("Batteries", "Reading battery information…");
    page.append(&battery_card);

    let (profile_card, profile_status) =
        make_card("Power profile", "Loading available power profiles…");

    let profile_details = Label::new(Some("Loading profile drivers…"));
    profile_details.set_xalign(0.0);
    profile_details.set_wrap(true);
    profile_details.set_selectable(true);
    profile_details.add_css_class("card-description");

    let profile_content = profile_card
        .child()
        .and_downcast::<GtkBox>()
        .expect("Power profile card content should be a box");

    let profiles = StringList::new(&["Loading…"]);
    let profile_dropdown = DropDown::new(Some(profiles.clone()), None::<gtk4::Expression>);
    profile_dropdown.set_hexpand(true);
    profile_content.append(&profile_dropdown);
    profile_content.append(&profile_details);
    page.append(&profile_card);

    let (warning_card, warning_value) =
        make_card("Performance", "Checking system performance status…");
    page.append(&warning_card);

    let (receiver, command_sender) = start_power_worker();

    let dropdown_for_timer = profile_dropdown.clone();
    let status_for_timer = profile_status.clone();
    let details_for_timer = profile_details.clone();
    let source_for_timer = source_value.clone();
    let battery_for_timer = battery_value.clone();
    let warning_for_timer = warning_value.clone();

    let mut known_profiles: Vec<String> = Vec::new();
    let updating_dropdown = Rc::new(Cell::new(false));
    let updating_dropdown_for_timer = Rc::clone(&updating_dropdown);

    profile_dropdown.connect_selected_notify({
        let sender = command_sender.clone();
        let updating_dropdown = Rc::clone(&updating_dropdown);
        move |dropdown| {
            if updating_dropdown.get() {
                return;
            }

            if let Some(item) = dropdown
                .selected_item()
                .and_then(|item| item.downcast::<gtk4::StringObject>().ok())
            {
                let selected = item.string().to_string();
                if !selected.is_empty() && selected != "Loading…" {
                    let _ = sender.send(PowerCommand::SetProfile(selected));
                }
            }
        }
    });

    gtk4::glib::timeout_add_local(Duration::from_millis(300), move || {
        let mut latest = None;

        while let Ok(data) = receiver.try_recv() {
            latest = Some(data);
        }

        if let Some(result) = latest {
            match result {
                Ok(data) => {
                    source_for_timer.set_text(&data.summary);
                    battery_for_timer.set_text(&data.battery);
                    details_for_timer.set_text(if data.profile_details.is_empty() {
                        "No profile driver information available."
                    } else {
                        &data.profile_details
                    });

                    if data.profile_names != known_profiles {
                        known_profiles = data.profile_names.clone();

                        let strings: Vec<&str> =
                            known_profiles.iter().map(String::as_str).collect();
                        let model = StringList::new(&strings);
                        dropdown_for_timer.set_model(Some(&model));
                    }

                    if !data.active_profile.is_empty() {
                        if let Some(index) = known_profiles
                            .iter()
                            .position(|profile| profile == &data.active_profile)
                        {
                            updating_dropdown_for_timer.set(true);
                            dropdown_for_timer.set_selected(index as u32);
                            updating_dropdown_for_timer.set(false);
                        }
                    }

                    let profile_status = if data.active_profile.is_empty() {
                        "Power profile service is unavailable.".to_string()
                    } else {
                        format!("Active profile: {}", data.active_profile)
                    };

                    if let Some(error) = data.profile_error {
                        status_for_timer.set_text(&format!("{profile_status}\n{error}"));
                    } else {
                        status_for_timer.set_text(&profile_status);
                    }

                    if data.degradation.is_empty() {
                        warning_for_timer.set_text(
                            "No performance limitation reported by the power-profile service.",
                        );
                    } else {
                        warning_for_timer.set_text(&format!(
                            "Performance is degraded: {}",
                            data.degradation.replace('-', " ")
                        ));
                    }
                }
                Err(error) => {
                    source_for_timer.set_text(&error);
                    battery_for_timer.set_text("Battery information is unavailable.");
                    status_for_timer.set_text("Power profile information is unavailable.");
                    warning_for_timer.set_text("Performance status is unavailable.");
                }
            }
        }

        gtk4::glib::ControlFlow::Continue
    });

    page
}
