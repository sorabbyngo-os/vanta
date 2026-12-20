use std::{
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Label, Orientation};
use vanta_ipc::{Action, ActionResult, RequestStatus};

fn setting_label(text: &str, class: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class(class);
    label
}

fn setting_row(name: &str, value: &str) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 12);
    row.set_hexpand(true);
    row.set_valign(gtk4::Align::Center);
    row.add_css_class("display-setting-row");

    let name_label = setting_label(name, "display-setting-name");
    name_label.set_hexpand(true);

    let value_label = setting_label(value, "display-setting-value");
    value_label.set_xalign(1.0);
    value_label.set_halign(gtk4::Align::End);

    row.append(&name_label);
    row.append(&value_label);
    row
}

fn setting_group(title: &str, rows: &[(&str, &str)]) -> GtkBox {
    let group = GtkBox::new(Orientation::Vertical, 0);
    group.set_hexpand(true);
    group.add_css_class("display-settings-group");
    group.append(&setting_label(title, "display-group-title"));

    for (index, (name, value)) in rows.iter().enumerate() {
        let row = setting_row(name, value);
        if index + 1 != rows.len() {
            row.add_css_class("display-row-separated");
        }
        group.append(&row);
    }

    group
}

pub(crate) fn make_display_page() -> (GtkBox, Receiver<Result<String, String>>) {
    let page = GtkBox::new(Orientation::Vertical, 18);
    page.set_hexpand(true);
    page.set_vexpand(true);
    page.set_margin_top(28);
    page.set_margin_bottom(28);
    page.set_margin_start(28);
    page.set_margin_end(28);
    page.add_css_class("display-page");

    let heading = GtkBox::new(Orientation::Vertical, 5);
    heading.append(&setting_label("Displays", "display-title"));
    heading.append(&setting_label(
        "Configure your screens and workspace.",
        "display-subtitle",
    ));
    page.append(&heading);

    let display_group = setting_group(
        "DISPLAY",
        &[
            ("Orientation", "Unavailable"),
            ("Resolution", "Waiting for compositor"),
            ("Refresh Rate", "Waiting for compositor"),
            ("Scale", "Unavailable"),
        ],
    );
    page.append(&display_group);

    let appearance_group = setting_group("APPEARANCE", &[("Night Light", "Not available yet")]);
    page.append(&appearance_group);

    let workspace_group = setting_group(
        "WINDOW MANAGEMENT",
        &[
            ("Tiling", "Not available yet"),
            ("Workspace behavior", "Not available yet"),
            ("Floating windows", "Not available yet"),
        ],
    );
    page.append(&workspace_group);

    let status = setting_label("Waiting for the Vanta compositor…", "display-live-info");
    status.set_selectable(true);
    page.append(&status);

    let (sender, receiver) = mpsc::channel();

    thread::Builder::new()
        .name("vanta-display-monitor".into())
        .spawn(move || loop {
            let result =
                crate::ipc::perform_request(1, Action::ListDisplays).and_then(|response| {
                    if response.status != RequestStatus::Completed {
                        return Err(format!(
                            "The compositor did not complete the display request: {:?}",
                            response.status
                        ));
                    }

                    match response.result {
                        Some(ActionResult::Displays { displays }) if displays.is_empty() => {
                            Ok("NONE".into())
                        }
                        Some(ActionResult::Displays { displays }) => Ok(displays
                            .into_iter()
                            .map(|display| {
                                format!(
                                    "{}|{}|{}|{:.2}",
                                    display.name,
                                    display.width,
                                    display.height,
                                    display.refresh_millihz as f64 / 1000.0
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(";")),
                        other => Err(format!(
                            "Unexpected response to the display request: {:?}",
                            other
                        )),
                    }
                });

            if sender.send(result).is_err() {
                break;
            }

            thread::sleep(Duration::from_secs(5));
        })
        .expect("failed to start Vanta display monitor");

    (page, receiver)
}

fn set_row_value(group: &GtkBox, row_index: usize, text: &str) {
    // The first child is the group heading; setting rows follow it.
    let mut child = group.first_child();
    for _ in 0..=row_index {
        child = child.and_then(|widget| widget.next_sibling());
    }

    if let Some(row) = child {
        if let Some(value) = row.last_child() {
            if let Ok(label) = value.downcast::<Label>() {
                label.set_text(text);
            }
        }
    }
}

pub(crate) fn update_display_page(page: &GtkBox, result: &str) {
    let mut child = page.first_child();
    child = child.and_then(|widget| widget.next_sibling());

    if let Some(group) = child.and_then(|widget| widget.downcast::<GtkBox>().ok()) {
        if result == "NONE" {
            set_row_value(&group, 2, "No active display");
            set_row_value(&group, 3, "—");
        } else if let Some(first_display) = result.split(';').next() {
            let fields: Vec<&str> = first_display.split('|').collect();
            if fields.len() == 4 {
                set_row_value(&group, 2, &format!("{} × {}", fields[1], fields[2]));
                set_row_value(&group, 3, &format!("{} Hz", fields[3]));
            }
        }
    }

    if let Some(status) = page.last_child() {
        if let Ok(label) = status.downcast::<Label>() {
            let message = if result == "NONE" {
                "No active displays reported by the compositor.".to_string()
            } else {
                result
                    .split(';')
                    .filter_map(|display| {
                        let fields: Vec<&str> = display.split('|').collect();
                        (fields.len() == 4).then(|| {
                            format!(
                                "{}  ·  {} × {}  ·  {} Hz",
                                fields[0], fields[1], fields[2], fields[3]
                            )
                        })
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            label.set_text(if message.is_empty() { result } else { &message });
        }
    }
}
