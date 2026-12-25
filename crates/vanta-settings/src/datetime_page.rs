use gtk4::gio::Settings;
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Button, CheckButton, ComboBoxText, Dialog, Label, Orientation};
use std::process::Command;

fn timedatectl_value(property: &str) -> String {
    Command::new("timedatectl")
        .args(["show", &format!("--property={property}"), "--value"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default()
}

pub(crate) fn make_datetime_page() -> GtkBox {
    let section = GtkBox::new(Orientation::Vertical, 8);
    section.set_margin_start(14);
    section.set_margin_end(14);
    section.set_margin_top(18);
    section.set_margin_bottom(14);
    section.add_css_class("system-about-row");

    let heading = Label::new(Some("Date & Time"));
    heading.set_xalign(0.0);
    heading.add_css_class("system-info-value");
    section.append(&heading);

    let current = Label::new(None);
    current.set_xalign(0.0);
    current.set_wrap(true);
    section.append(&current);

    gtk4::glib::timeout_add_seconds_local(1, move || {
        let value = Command::new("date")
            .arg("+%A, %d %B %Y  •  %H:%M:%S %Z")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_else(|| "Time unavailable".into());
        current.set_text(&value);
        gtk4::glib::ControlFlow::Continue
    });

    let button = Button::with_label("Time & Date  ›");
    button.set_halign(gtk4::Align::Fill);
    button.add_css_class("system-details-button");
    let parent = section.clone();
    button.connect_clicked(move |_| show_datetime_dialog(&parent));
    section.append(&button);
    section
}

fn show_datetime_dialog(parent: &GtkBox) {
    let dialog = Dialog::new();
    dialog.set_title(Some("Time & Date"));
    dialog.set_modal(true);
    dialog.set_resizable(true);
    dialog.set_default_size(560, 620);

    if let Some(window) = parent.root().and_downcast::<gtk4::Window>() {
        dialog.set_transient_for(Some(&window));
    }

    let content = dialog.content_area();
    content.set_spacing(14);
    content.set_vexpand(true);
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);

    let section = GtkBox::new(Orientation::Vertical, 12);
    section.set_margin_start(8);
    section.set_margin_end(8);

    let ntp = CheckButton::with_label("Set date and time automatically");
    ntp.set_active(timedatectl_value("NTP") == "yes");
    ntp.connect_toggled(|button| {
        let value = if button.is_active() { "true" } else { "false" };
        let _ = Command::new("pkexec")
            .args(["timedatectl", "set-ntp", value])
            .spawn();
    });
    section.append(&ntp);

    let timezone_label = Label::new(Some("Time zone"));
    timezone_label.set_xalign(0.0);
    section.append(&timezone_label);

    let timezone = ComboBoxText::new();
    if let Ok(output) = Command::new("timedatectl").arg("list-timezones").output() {
        for zone in String::from_utf8_lossy(&output.stdout).lines() {
            timezone.append(Some(zone), zone);
        }
    }
    let active_zone = timedatectl_value("Timezone");
    timezone.set_active_id(Some(&active_zone));
    timezone.connect_changed(|combo| {
        if let Some(zone) = combo.active_id() {
            let _ = Command::new("pkexec")
                .args(["timedatectl", "set-timezone", zone.as_str()])
                .spawn();
        }
    });
    section.append(&timezone);

    let interface = Settings::new("org.gnome.desktop.interface");
    let format_label = Label::new(Some("Clock format"));
    format_label.set_xalign(0.0);
    section.append(&format_label);

    let format = ComboBoxText::new();
    format.append(Some("12h"), "12-hour");
    format.append(Some("24h"), "24-hour");
    format.set_active_id(Some(&interface.string("clock-format")));
    let interface_for_format = interface.clone();
    format.connect_changed(move |combo| {
        if let Some(value) = combo.active_id() {
            let _ = interface_for_format.set_string("clock-format", value.as_str());
        }
    });
    section.append(&format);

    for (key, title) in [
        ("clock-show-date", "Show date in the top bar"),
        ("clock-show-weekday", "Show weekday"),
        ("clock-show-seconds", "Show seconds"),
    ] {
        let setting = interface.clone();
        let check = CheckButton::with_label(title);
        check.set_active(interface.boolean(key));
        check.connect_toggled(move |button| {
            let _ = setting.set_boolean(key, button.is_active());
        });
        section.append(&check);
    }

    let calendar = Settings::new("org.gnome.desktop.calendar");
    let weekdate = CheckButton::with_label("Show week numbers in the calendar");
    weekdate.set_active(calendar.boolean("show-weekdate"));
    weekdate.connect_toggled(move |button| {
        let _ = calendar.set_boolean("show-weekdate", button.is_active());
    });
    section.append(&weekdate);

    content.append(&section);
    dialog.present();
}
