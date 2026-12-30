use std::{
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Label, Orientation};
use vanta_system::{ServiceStatus, SystemBus};

const GEOCLUE_BUS: &str = "org.freedesktop.GeoClue2";

fn setting_label(text: &str, class: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class(class);
    label
}

fn information_section(title: &str, initial: &str) -> (GtkBox, Label) {
    let group = GtkBox::new(Orientation::Vertical, 8);
    group.set_hexpand(true);
    group.add_css_class("display-settings-group");

    group.append(&setting_label(title, "display-group-title"));

    let value = setting_label(initial, "card-description");
    value.set_selectable(true);
    group.append(&value);

    (group, value)
}

fn start_worker() -> Receiver<Result<vanta_system::geolocation::GeolocationSnapshot, String>> {
    let (sender, receiver) = mpsc::channel();

    thread::Builder::new()
        .name("vanta-location-services-monitor".into())
        .spawn(move || {
            let bus = match SystemBus::connect() {
                Ok(bus) => bus,
                Err(error) => {
                    let _ = sender.send(Err(error));
                    return;
                }
            };

            loop {
                let result = match bus.service_status(GEOCLUE_BUS) {
                    ServiceStatus::Available => bus.geolocation_snapshot(),
                    ServiceStatus::Unavailable => Err("GeoClue2 is not currently running.".into()),
                    ServiceStatus::Unknown(error) => {
                        Err(format!("Could not determine GeoClue2 status: {error}"))
                    }
                };

                if sender.send(result).is_err() {
                    break;
                }

                thread::sleep(Duration::from_secs(4));
            }
        })
        .expect("Could not start Location Services monitor");

    receiver
}

pub(crate) fn make_location_services_page(stack: &gtk4::Stack) -> GtkBox {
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
    page.append(&setting_label("Location Services", "display-title"));
    page.append(&setting_label(
        "Review the system location service and its current activity.",
        "display-subtitle",
    ));

    let (service_group, service_value) =
        information_section("SYSTEM SERVICE", "Checking GeoClue2…");
    page.append(&service_group);

    let (activity_group, activity_value) =
        information_section("LOCATION ACTIVITY", "Waiting for service information…");
    page.append(&activity_group);

    let (accuracy_group, accuracy_value) =
        information_section("AVAILABLE ACCURACY", "Waiting for service information…");
    page.append(&accuracy_group);

    let (privacy_group, _) = information_section(
        "PRIVACY",
        "This page only reads system service information. It does not request your location, start location tracking, or change application permissions.",
    );
    page.append(&privacy_group);

    let receiver = start_worker();

    let service_label = service_value.clone();
    let activity_label = activity_value.clone();
    let accuracy_label = accuracy_value.clone();

    gtk4::glib::timeout_add_local(Duration::from_millis(300), move || {
        let mut latest = None;

        while let Ok(result) = receiver.try_recv() {
            latest = Some(result);
        }

        if let Some(result) = latest {
            match result {
                Ok(snapshot) => {
                    service_label.set_text("GeoClue2 is available.");

                    activity_label.set_text(if snapshot.in_use {
                        "In use — at least one system client is currently using location."
                    } else {
                        "Not in use — no active GeoClue client is currently using location."
                    });

                    accuracy_label.set_text(&format!(
                        "GeoClue reported accuracy level {}. This describes service capability, not the accuracy of a current location fix.",
                        snapshot.available_accuracy_level
                    ));
                }
                Err(error) => {
                    service_label.set_text(&format!("Service unavailable: {error}"));
                    activity_label.set_text("Activity information is unavailable.");
                    accuracy_label.set_text("Accuracy information is unavailable.");
                }
            }
        }

        gtk4::glib::ControlFlow::Continue
    });

    page
}
