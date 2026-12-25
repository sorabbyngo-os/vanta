use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Label, Orientation, Switch};
use vanta_system::SystemBus;

enum Command {
    SetPowered(String, bool),
}

struct PageData {
    path: Option<String>,
    powered: bool,
    adapters: String,
    devices: String,
    error: Option<String>,
}

fn read_data(bus: &SystemBus, error: Option<String>) -> Result<PageData, String> {
    let snapshot = bus.bluetooth_snapshot()?;
    let primary = snapshot.adapters.first();

    let adapters = if snapshot.adapters.is_empty() {
        "No Bluetooth adapters detected.".to_string()
    } else {
        snapshot
            .adapters
            .iter()
            .enumerate()
            .map(|(i, a)| {
                format!(
                    "{}{}\nAddress: {}\nPower: {}\nDiscoverable: {}\nPairable: {}",
                    if i == 0 {
                        "Primary adapter · "
                    } else {
                        "Adapter · "
                    },
                    a.alias
                        .as_deref()
                        .or(a.name.as_deref())
                        .unwrap_or("Bluetooth adapter"),
                    a.address,
                    if a.powered { "On" } else { "Off" },
                    a.discoverable
                        .map_or("Unknown", |v| if v { "Yes" } else { "No" }),
                    a.pairable
                        .map_or("Unknown", |v| if v { "Yes" } else { "No" }),
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    };

    let paired = snapshot
        .devices
        .iter()
        .filter(|d| d.paired)
        .map(|d| {
            format!(
                "{}\n{} · {}",
                d.alias
                    .as_deref()
                    .or(d.name.as_deref())
                    .unwrap_or("Unknown device"),
                d.address,
                if d.connected { "Connected" } else { "Paired" },
            )
        })
        .collect::<Vec<_>>();

    Ok(PageData {
        path: primary.map(|a| a.object_path.clone()),
        powered: primary.is_some_and(|a| a.powered),
        adapters,
        devices: if paired.is_empty() {
            "No paired Bluetooth devices.".into()
        } else {
            paired.join("\n\n")
        },
        error,
    })
}

fn start_worker() -> (Receiver<Result<PageData, String>>, Sender<Command>) {
    let (tx, rx) = mpsc::channel();
    let (commands, command_rx) = mpsc::channel();

    thread::Builder::new()
        .name("vanta-bluetooth-monitor".into())
        .spawn(move || {
            let bus = match SystemBus::connect() {
                Ok(bus) => bus,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return;
                }
            };

            let mut error = None;
            loop {
                match command_rx.recv_timeout(Duration::from_secs(4)) {
                    Ok(Command::SetPowered(path, enabled)) => {
                        error = bus
                            .set_bluetooth_adapter_power(&path, enabled)
                            .err()
                            .map(|e| format!("Could not change Bluetooth power: {e}"));
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }

                let _ = tx.send(read_data(&bus, error.take()));
            }
        })
        .expect("Could not start Bluetooth monitor");

    (rx, commands)
}

fn section(title: &str, initial: &str) -> (GtkBox, Label) {
    let card = GtkBox::new(Orientation::Vertical, 8);
    card.set_hexpand(true);

    let heading = Label::new(Some(title));
    heading.set_xalign(0.0);
    heading.add_css_class("card-title");

    let value = Label::new(Some(initial));
    value.set_xalign(0.0);
    value.set_wrap(true);
    value.set_selectable(true);
    value.set_hexpand(true);
    value.add_css_class("card-description");

    card.append(&heading);
    card.append(&value);
    (card, value)
}

pub fn make_bluetooth_page() -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 10);
    page.set_hexpand(true);
    page.set_margin_top(8);
    page.set_margin_bottom(24);
    page.set_margin_start(8);
    page.set_margin_end(24);

    let title = Label::new(Some("Bluetooth"));
    title.set_xalign(0.0);
    title.add_css_class("page-title");

    let description = Label::new(Some("Manage Bluetooth adapter power and paired devices."));
    description.set_xalign(0.0);
    description.set_wrap(true);
    description.add_css_class("page-description");

    page.append(&title);
    page.append(&description);

    let (adapter_card, adapter_value) =
        section("Bluetooth adapter", "Loading adapter information…");

    let power_row = GtkBox::new(Orientation::Horizontal, 12);
    let power_label = Label::new(Some("Bluetooth power"));
    power_label.set_xalign(0.0);
    power_label.set_hexpand(true);

    let power_switch = Switch::new();
    power_switch.set_valign(gtk4::Align::Center);
    power_row.append(&power_label);
    power_row.append(&power_switch);
    adapter_card.append(&power_row);
    page.append(&adapter_card);

    let (device_card, device_value) = section("Paired devices", "Loading paired devices…");
    page.append(&device_card);

    let (status_card, status_value) = section("Status", "Connecting to BlueZ…");
    page.append(&status_card);

    let (receiver, sender) = start_worker();
    let path = Rc::new(RefCell::new(None::<String>));
    let updating = Rc::new(Cell::new(false));

    power_switch.connect_active_notify({
        let sender = sender.clone();
        let path = Rc::clone(&path);
        let updating = Rc::clone(&updating);
        move |widget| {
            if updating.get() {
                return;
            }
            if let Some(path) = path.borrow().clone() {
                let _ = sender.send(Command::SetPowered(path, widget.is_active()));
            }
        }
    });

    let switch = power_switch.clone();
    let timer_path = Rc::clone(&path);
    let timer_updating = Rc::clone(&updating);

    gtk4::glib::timeout_add_local(Duration::from_millis(300), move || {
        let mut latest = None;
        while let Ok(data) = receiver.try_recv() {
            latest = Some(data);
        }

        if let Some(result) = latest {
            match result {
                Ok(data) => {
                    *timer_path.borrow_mut() = data.path.clone();
                    timer_updating.set(true);
                    switch.set_active(data.powered);
                    switch.set_sensitive(data.path.is_some());
                    timer_updating.set(false);

                    adapter_value.set_text(&data.adapters);
                    device_value.set_text(&data.devices);
                    status_value.set_text(
                        data.error
                            .as_deref()
                            .unwrap_or("BlueZ connected. Status refreshes automatically."),
                    );
                }
                Err(error) => {
                    *timer_path.borrow_mut() = None;
                    switch.set_sensitive(false);
                    adapter_value.set_text("Adapter information unavailable.");
                    device_value.set_text("Paired-device information unavailable.");
                    status_value.set_text(&format!("Bluetooth service unavailable: {error}"));
                }
            }
        }

        gtk4::glib::ControlFlow::Continue
    });

    page
}
