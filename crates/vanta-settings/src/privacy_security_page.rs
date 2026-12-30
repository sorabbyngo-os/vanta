use std::{cell::Cell, rc::Rc};

use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Label, Orientation, Stack};
use smithay_client_toolkit::reexports::calloop::channel;
use vanta_ipc::{Action, ActionResult, RequestStatus};

fn setting_label(text: &str, class: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class(class);
    label
}

fn setting_row(stack: &Stack, id: &str, title: &str, description: &str) -> Button {
    let button = Button::new();
    button.set_hexpand(true);
    button.set_halign(Align::Fill);
    button.add_css_class("flat");
    button.add_css_class("privacy-setting-button");

    let row = GtkBox::new(Orientation::Horizontal, 16);
    row.set_hexpand(true);
    row.set_valign(Align::Center);
    row.add_css_class("display-setting-row");

    let text = GtkBox::new(Orientation::Vertical, 4);
    text.set_hexpand(true);
    text.set_valign(Align::Center);
    text.append(&setting_label(title, "display-setting-name"));
    text.append(&setting_label(description, "card-description"));

    let indicator = setting_label("›", "display-setting-value");
    indicator.set_halign(Align::End);
    indicator.set_valign(Align::Center);

    row.append(&text);
    row.append(&indicator);
    button.set_child(Some(&row));

    let stack_for_click = stack.clone();
    let destination = id.to_string();
    button.connect_clicked(move |_| {
        eprintln!("[privacy-security] category clicked: {destination}");
        stack_for_click.set_visible_child_name(&destination);
        eprintln!(
            "[privacy-security] visible page: {:?}",
            stack_for_click.visible_child_name()
        );
    });

    button
}

fn setting_group(stack: &Stack, title: &str, rows: &[(&str, &str, &str, &str)]) -> GtkBox {
    let group = GtkBox::new(Orientation::Vertical, 0);
    group.set_hexpand(true);
    group.add_css_class("display-settings-group");
    group.append(&setting_label(title, "display-group-title"));

    for (index, (id, name, description, _)) in rows.iter().enumerate() {
        let button = setting_row(stack, id, name, description);
        if index + 1 != rows.len() {
            button.add_css_class("display-row-separated");
        }
        group.append(&button);
    }

    group
}

fn detail_page(stack: &Stack, title: &str, description: &str, availability: &str) -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 12);
    page.set_hexpand(true);
    page.set_vexpand(true);
    page.set_margin_top(4);
    page.set_margin_bottom(16);
    page.set_margin_start(16);
    page.set_margin_end(16);
    page.add_css_class("display-page");

    let back = Button::with_label("‹  Privacy & Security");
    back.set_halign(Align::Start);
    back.add_css_class("page-back-button");

    let stack_for_back = stack.clone();
    back.connect_clicked(move |_| {
        eprintln!("[privacy-security] Back clicked");
        stack_for_back.set_visible_child_name("privacy-overview");
        eprintln!(
            "[privacy-security] visible page: {:?}",
            stack_for_back.visible_child_name()
        );
    });
    page.append(&back);

    page.append(&setting_label(title, "display-title"));
    page.append(&setting_label(description, "display-subtitle"));

    let status = GtkBox::new(Orientation::Vertical, 8);
    status.set_hexpand(true);
    status.add_css_class("display-settings-group");
    status.append(&setting_label("Availability", "display-group-title"));
    status.append(&setting_label(availability, "card-description"));
    page.append(&status);

    page
}

fn screen_lock_page(stack: &Stack) -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 12);
    page.set_hexpand(true);
    page.set_vexpand(true);
    page.set_margin_top(4);
    page.set_margin_bottom(16);
    page.set_margin_start(16);
    page.set_margin_end(16);
    page.add_css_class("display-page");

    let back = Button::with_label("‹  Privacy & Security");
    back.set_halign(Align::Start);
    back.add_css_class("page-back-button");

    let stack_for_back = stack.clone();
    back.connect_clicked(move |_| {
        stack_for_back.set_visible_child_name("privacy-overview");
    });
    page.append(&back);

    page.append(&setting_label("Screen Lock", "display-title"));
    page.append(&setting_label(
        "Lock this session immediately. Vanta will activate its secure session-lock surface.",
        "display-subtitle",
    ));

    let group = GtkBox::new(Orientation::Vertical, 10);
    group.set_hexpand(true);
    group.add_css_class("display-settings-group");
    group.append(&setting_label("SESSION", "display-group-title"));

    let lock_button = Button::with_label("Lock Now");
    lock_button.set_halign(Align::Start);
    lock_button.add_css_class("suggested-action");

    let status = setting_label("The session is currently unlocked.", "card-description");

    group.append(&lock_button);
    group.append(&status);
    page.append(&group);

    let (sender, receiver) = channel::channel();
    match crate::ipc::IpcClient::new(sender) {
        Ok(client) => {
            let client = Rc::new(client);
            let pending = Rc::new(Cell::new(None::<u64>));

            let client_for_click = client.clone();
            let pending_for_click = pending.clone();
            let status_for_click = status.clone();
            let button_for_click = lock_button.clone();

            lock_button.connect_clicked(move |_| {
                if pending_for_click.get().is_some() {
                    return;
                }

                match client_for_click.request(Action::RequestSessionLock) {
                    Ok(request_id) => {
                        pending_for_click.set(Some(request_id));
                        button_for_click.set_sensitive(false);
                        status_for_click.set_text("Sending lock request…");
                    }
                    Err(error) => {
                        status_for_click.set_text(&format!("Unable to send lock request: {error}"));
                    }
                }
            });

            let pending_for_poll = pending.clone();
            let status_for_poll = status.clone();
            let button_for_poll = lock_button.clone();
            let _client_for_poll = client.clone();

            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
                while let Ok(event) = receiver.try_recv() {
                    if pending_for_poll.get() != Some(event.request_id) {
                        continue;
                    }

                    pending_for_poll.set(None);
                    button_for_poll.set_sensitive(true);

                    match event.result {
                        Ok(response)
                            if response.status == RequestStatus::Completed
                                && matches!(response.result, Some(ActionResult::Ok)) =>
                        {
                            status_for_poll.set_text("Lock request queued.");
                        }
                        Ok(response) => match response.result {
                            Some(ActionResult::Err { message }) => {
                                status_for_poll
                                    .set_text(&format!("Screen locking unavailable: {message}"));
                            }
                            result => {
                                status_for_poll.set_text(&format!(
                                    "Lock request was not accepted: {result:?}"
                                ));
                            }
                        },
                        Err(error) => {
                            status_for_poll.set_text(&format!("Lock request failed: {error}"));
                        }
                    }
                }

                gtk4::glib::ControlFlow::Continue
            });
        }
        Err(error) => {
            lock_button.set_sensitive(false);
            status.set_text(&format!(
                "Screen locking is unavailable: cannot start IPC worker: {error}"
            ));
        }
    }

    page
}

pub(crate) fn make_privacy_security_page() -> GtkBox {
    let stack = Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    let overview = GtkBox::new(Orientation::Vertical, 12);
    overview.set_hexpand(true);
    overview.set_vexpand(true);
    overview.set_margin_top(4);
    overview.set_margin_bottom(16);
    overview.set_margin_start(16);
    overview.set_margin_end(16);
    overview.add_css_class("display-page");

    let heading = GtkBox::new(Orientation::Vertical, 5);
    heading.append(&setting_label("Privacy & Security", "display-title"));
    heading.append(&setting_label(
        "Manage your privacy, connected devices and system protection.",
        "display-subtitle",
    ));
    overview.append(&heading);

    let system_rows = [
        (
            "screen-lock",
            "Screen Lock",
            "Configure automatic screen locking and lock-screen protection.",
            "The compositor supports session locking, but configurable automatic-lock preferences are not yet exposed here.",
        ),
        (
            "location-services",
            "Location Services",
            "Manage access to your location information.",
            "A location service and permission-control backend are not currently connected to Vanta Settings.",
        ),
        (
            "file-history",
            "File History & Wastebasket",
            "Manage file history and deleted files.",
            "File-history, retention and wastebasket controls are not currently connected to Vanta Settings.",
        ),
        (
            "diagnostics",
            "Diagnostics",
            "Review diagnostic information and reporting preferences.",
            "Diagnostic reporting preferences and controls are not currently available here.",
        ),
    ];

    let device_rows = [
        (
            "cameras",
            "Cameras",
            "Manage connected cameras and camera access.",
            "Camera discovery and permission controls are not currently connected to Vanta Settings.",
        ),
        (
            "thunderbolt",
            "Thunderbolt",
            "Manage Thunderbolt peripherals and device authorization.",
            "Thunderbolt device authorization controls are not currently connected to Vanta Settings.",
        ),
        (
            "device-security",
            "Device Security",
            "Review hardware security and device protection.",
            "Hardware security status and protection controls are not currently exposed here.",
        ),
    ];

    overview.append(&setting_group(&stack, "SYSTEM", &system_rows));
    overview.append(&setting_group(&stack, "DEVICES", &device_rows));
    stack.add_named(&overview, Some("privacy-overview"));

    for (id, title, description, availability) in system_rows.iter().chain(device_rows.iter()) {
        let detail = if *id == "screen-lock" {
            screen_lock_page(&stack)
        } else if *id == "location-services" {
            crate::location_services_page::make_location_services_page(&stack)
        } else {
            detail_page(&stack, title, description, availability)
        };
        stack.add_named(&detail, Some(id));
    }

    stack.set_visible_child_name("privacy-overview");

    let root = GtkBox::new(Orientation::Vertical, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);
    root.append(&stack);
    root
}
