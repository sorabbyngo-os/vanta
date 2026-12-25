use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Label, Orientation};

fn setting_label(text: &str, class: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class(class);
    label
}

fn setting_row(title: &str, description: &str) -> GtkBox {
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

    row
}

fn setting_group(title: &str, rows: &[(&str, &str)]) -> GtkBox {
    let group = GtkBox::new(Orientation::Vertical, 0);
    group.set_hexpand(true);
    group.add_css_class("display-settings-group");

    group.append(&setting_label(title, "display-group-title"));

    for (index, (name, description)) in rows.iter().enumerate() {
        let row = setting_row(name, description);

        if index + 1 != rows.len() {
            row.add_css_class("display-row-separated");
        }

        group.append(&row);
    }

    group
}

pub(crate) fn make_privacy_security_page() -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 12);
    page.set_hexpand(true);
    page.set_vexpand(true);
    page.set_margin_top(4);
    page.set_margin_bottom(16);
    page.set_margin_start(16);
    page.set_margin_end(16);
    page.add_css_class("display-page");

    let heading = GtkBox::new(Orientation::Vertical, 5);
    heading.append(&setting_label("Privacy & Security", "display-title"));
    heading.append(&setting_label(
        "Manage your privacy, connected devices and system protection.",
        "display-subtitle",
    ));

    page.append(&heading);

    page.append(&setting_group(
        "SYSTEM",
        &[
            (
                "Screen Lock",
                "Configure automatic screen locking and lock-screen protection.",
            ),
            (
                "Location Services",
                "Manage access to your location information.",
            ),
            (
                "File History & Wastebasket",
                "Manage file history and deleted files.",
            ),
            (
                "Diagnostics",
                "Review diagnostic information and reporting preferences.",
            ),
        ],
    ));

    page.append(&setting_group(
        "DEVICES",
        &[
            ("Cameras", "Manage connected cameras and camera access."),
            (
                "Thunderbolt",
                "Manage Thunderbolt peripherals and device authorization.",
            ),
            (
                "Device Security",
                "Review hardware security and device protection.",
            ),
        ],
    ));

    page
}
