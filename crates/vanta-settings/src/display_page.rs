use std::{
    cell::Cell,
    rc::Rc,
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::Duration,
};

use gtk4::prelude::*;
use gtk4::{Box as GtkBox, ComboBoxText, Label, Orientation};
use vanta_ipc::{Action, ActionResult, LayoutMode, RequestStatus};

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

fn layout_mode_id(mode: LayoutMode) -> &'static str {
    match mode {
        LayoutMode::Adaptive => "adaptive",
        LayoutMode::Manual => "manual",
        LayoutMode::Fractional => "fractional",
        LayoutMode::Floating => "floating",
        LayoutMode::MasterStack => "master_stack",
    }
}

enum DisplayCommand {
    Layout(LayoutMode),
    WindowSize(u32, u32),
}

fn parse_layout_mode(id: &str) -> Option<LayoutMode> {
    match id {
        "adaptive" => Some(LayoutMode::Adaptive),
        "manual" => Some(LayoutMode::Manual),
        "fractional" => Some(LayoutMode::Fractional),
        "floating" => Some(LayoutMode::Floating),
        "master_stack" => Some(LayoutMode::MasterStack),
        _ => None,
    }
}

pub(crate) fn make_display_page() -> (GtkBox, Receiver<Result<String, String>>, Rc<Cell<bool>>) {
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

    let (command_sender, command_receiver) = mpsc::channel::<DisplayCommand>();

    let display_group = setting_group(
        "DISPLAY",
        &[("Window Size", "Waiting for compositor")],
    );
    let size_row = display_group
        .last_child()
        .and_then(|widget| widget.downcast::<GtkBox>().ok())
        .expect("window size row");
    let old_value = size_row.last_child().expect("window size value");
    size_row.remove(&old_value);

    let size_selector = ComboBoxText::new();
    for (id, label) in [
        ("1280x720", "1280 × 720"),
        ("1280x800", "1280 × 800"),
        ("1600x900", "1600 × 900"),
        ("1920x1080", "1920 × 1080"),
    ] {
        size_selector.append(Some(id), label);
    }
    size_selector.set_tooltip_text(Some(
        "Resize the Vanta window. This does not change your monitor's resolution.",
    ));
    size_selector.set_valign(gtk4::Align::Center);

    let changing_size = Rc::new(Cell::new(false));
    let size_sender = command_sender.clone();
    let size_change_guard = changing_size.clone();
    size_selector.connect_changed(move |selector| {
        if size_change_guard.get() {
            return;
        }
        if let Some(id) = selector.active_id() {
            if let Some((width, height)) = id.split_once('x') {
                if let (Ok(width), Ok(height)) =
                    (width.parse::<u32>(), height.parse::<u32>())
                {
                    let _ = size_sender.send(DisplayCommand::WindowSize(width, height));
                }
            }
        }
    });

    size_row.append(&size_selector);
    page.append(&display_group);

    let workspace_group = GtkBox::new(Orientation::Vertical, 0);
    workspace_group.set_hexpand(true);
    workspace_group.add_css_class("display-settings-group");
    workspace_group.append(&setting_label("WINDOW MANAGEMENT", "display-group-title"));

    
    let layout_row = GtkBox::new(Orientation::Horizontal, 12);
    layout_row.set_hexpand(true);
    layout_row.set_valign(gtk4::Align::Center);
    layout_row.add_css_class("display-setting-row");

    let layout_name = setting_label("Tiling", "display-setting-name");
    layout_name.set_hexpand(true);

    let layout_selector = ComboBoxText::new();
    layout_selector.append(Some("adaptive"), "Adaptive");
    layout_selector.append(Some("manual"), "Manual");
    layout_selector.append(Some("fractional"), "Fractional");
    layout_selector.append(Some("master_stack"), "Master and stack");
    layout_selector.append(Some("floating"), "Floating");
    layout_selector.set_tooltip_text(Some("Choose how windows are arranged"));
    layout_selector.set_valign(gtk4::Align::Center);

    layout_selector.connect_changed(move |selector| {
        if let Some(id) = selector.active_id() {
            if let Some(mode) = parse_layout_mode(id.as_str()) {
                let _ = command_sender.send(DisplayCommand::Layout(mode));
            }
        }
    });

    layout_row.append(&layout_name);
    layout_row.append(&layout_selector);
    layout_row.add_css_class("display-row-separated");
    workspace_group.append(&layout_row);

    page.append(&workspace_group);

    let status = setting_label("Waiting for the Vanta compositor…", "display-live-info");
    status.set_selectable(true);
    page.append(&status);

    let (sender, receiver) = mpsc::channel();

    thread::Builder::new()
        .name("vanta-display-monitor".into())
        .spawn(move || {
            let mut request_id = 1_u64;

            loop {
                let mut layout_error = String::new();

                match command_receiver.recv_timeout(Duration::from_secs(1)) {
                    Ok(DisplayCommand::Layout(mode)) => {
                        match crate::ipc::perform_request(
                            request_id,
                            Action::SetLayoutMode { mode },
                        ) {
                            Ok(response)
                                if response.status == RequestStatus::Completed
                                    && matches!(
                                        response.result,
                                        Some(ActionResult::LayoutMode { mode: applied })
                                            if applied == mode
                                    ) => {}
                            Ok(response) => {
                                layout_error = format!(
                                    "The compositor did not apply the selected window layout: {:?}",
                                    response.status
                                );
                            }
                            Err(error) => {
                                layout_error =
                                    format!("Could not change the window layout: {error}");
                            }
                        }
                        request_id = request_id.wrapping_add(1);
                    }
                    Ok(DisplayCommand::WindowSize(width, height)) => {
                        match crate::ipc::perform_request(
                            request_id,
                            Action::SetDisplayMode { width, height },
                        ) {
                            Ok(response) if response.status == RequestStatus::Accepted => {
                                layout_error = format!(
                                    "Requesting window size {} × {}…",
                                    width, height
                                );
                            }
                            Ok(response) => {
                                layout_error = format!(
                                    "The compositor did not accept the window size: {:?}",
                                    response.status
                                );
                            }
                            Err(error) => {
                                layout_error =
                                    format!("Could not resize the Vanta window: {error}");
                            }
                        }
                        request_id = request_id.wrapping_add(1);
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }

                let result = (|| {
                    let display_response =
                        crate::ipc::perform_request(request_id, Action::ListDisplays)?;
                    request_id = request_id.wrapping_add(1);

                    if display_response.status != RequestStatus::Completed {
                        return Err(format!(
                            "The compositor did not complete the display request: {:?}",
                            display_response.status
                        ));
                    }

                    let display_text = match display_response.result {
                        Some(ActionResult::Displays { displays }) if displays.is_empty() => {
                            "NONE".to_string()
                        }
                        Some(ActionResult::Displays { displays }) => displays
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
                            .join(";"),
                        other => {
                            return Err(format!(
                                "Unexpected response to the display request: {:?}",
                                other
                            ));
                        }
                    };

                    if let Some(first_display) = display_text.split(';').next() {
                        let fields: Vec<&str> = first_display.split('|').collect();
                        if fields.len() == 4 && layout_error.starts_with("Requesting window size ") {
                            let applied = format!("{} × {}", fields[1], fields[2]);
                            let requested = layout_error
                                .trim_start_matches("Requesting window size ")
                                .trim_end_matches('…');
                            if applied == requested {
                                layout_error.clear();
                            }
                        }
                    }

                    let mode_response =
                        crate::ipc::perform_request(request_id, Action::GetLayoutMode)?;
                    request_id = request_id.wrapping_add(1);

                    if mode_response.status != RequestStatus::Completed {
                        return Err(format!(
                            "The compositor did not return the window layout mode: {:?}",
                            mode_response.status
                        ));
                    }

                    let mode_id = match mode_response.result {
                        Some(ActionResult::LayoutMode { mode }) => layout_mode_id(mode),
                        other => {
                            return Err(format!(
                                "Unexpected response to the layout request: {:?}",
                                other
                            ));
                        }
                    };

                    Ok(format!("{display_text}##{mode_id}##{layout_error}"))
                })();

                if sender.send(result).is_err() {
                    break;
                }
            }
        })
        .expect("failed to start Vanta display monitor");

    (page, receiver, changing_size)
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

pub(crate) fn update_display_page(page: &GtkBox, result: &str, changing_size: &Rc<Cell<bool>>) {
    let mut parts = result.splitn(3, "##");
    let display_result = parts.next().unwrap_or(result);
    let mode_id = parts.next().unwrap_or("");
    let layout_error = parts.next().unwrap_or("");

    let mut page_child = page.first_child();
    for _ in 0..2 {
        page_child = page_child.and_then(|widget| widget.next_sibling());
    }

    if let Some(workspace_group) = page_child.and_then(|widget| widget.downcast::<GtkBox>().ok()) {
        if let Some(layout_row) = workspace_group.last_child() {
            if let Some(selector) = layout_row.last_child() {
                if let Ok(selector) = selector.downcast::<ComboBoxText>() {
                    if !mode_id.is_empty() {
                        selector.set_active_id(Some(mode_id));
                    }
                }
            }
        }
    }

    let mut child = page.first_child();
    child = child.and_then(|widget| widget.next_sibling());

    if let Some(group) = child.and_then(|widget| widget.downcast::<GtkBox>().ok()) {
        if let Some(row) = group.last_child() {
            if let Some(selector) = row.last_child() {
                if let Ok(selector) = selector.downcast::<ComboBoxText>() {
                    if let Some(first_display) = display_result.split(';').next() {
                        let fields: Vec<&str> = first_display.split('|').collect();
                        if fields.len() == 4 {
                            let id = format!("{}x{}", fields[1], fields[2]);
                            if selector.active_id().as_deref() != Some(id.as_str()) {
                                changing_size.set(true);
                                selector.set_active_id(Some(&id));
                                changing_size.set(false);
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some(status) = page.last_child() {
        if let Ok(label) = status.downcast::<Label>() {
            let message = if display_result == "NONE" {
                "No active displays reported by the compositor.".to_string()
            } else {
                display_result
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
            if !layout_error.is_empty() {
                label.set_text(layout_error);
            } else {
                label.set_text(if message.is_empty() { result } else { &message });
            }
        }
    }
}
