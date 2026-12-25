use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Label, Orientation, SpinButton, Switch};

fn config_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("vanta").join("theme.json"))
}

fn load() -> serde_json::Value {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}))
}

fn save(key: &str, value: serde_json::Value) {
    let Some(path) = config_path() else { return };
    let Some(parent) = path.parent() else { return };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }

    let mut config = load();
    config[key] = value;
    let Ok(contents) = serde_json::to_vec_pretty(&config) else {
        return;
    };
    let temporary = path.with_extension("json.tmp");
    if std::fs::write(&temporary, contents).is_ok() {
        let _ = std::fs::rename(temporary, path);
    }
}

fn enabled(key: &str, default: bool) -> bool {
    load()
        .get(key)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(default)
}

fn number(key: &str, default: u32) -> u32 {
    load()
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .map(|v| v as u32)
        .unwrap_or(default)
}

fn section(title: &str, description: &str) -> (GtkBox, GtkBox) {
    let card = GtkBox::new(Orientation::Vertical, 12);
    card.add_css_class("settings-card");
    card.set_margin_bottom(12);

    let heading = Label::new(Some(title));
    heading.set_xalign(0.0);
    heading.add_css_class("section-title");

    let detail = Label::new(Some(description));
    detail.set_xalign(0.0);
    detail.set_wrap(true);
    detail.add_css_class("page-description");

    card.append(&heading);
    card.append(&detail);
    let rows = GtkBox::new(Orientation::Vertical, 10);
    card.append(&rows);
    (card, rows)
}

fn switch_row(parent: &GtkBox, title: &str, key: &'static str, default: bool) {
    let row = GtkBox::new(Orientation::Horizontal, 12);
    let label = Label::new(Some(title));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    let toggle = Switch::new();
    toggle.set_valign(Align::Center);
    toggle.set_active(enabled(key, default));
    toggle.connect_active_notify(move |widget| save(key, serde_json::json!(widget.is_active())));
    row.append(&label);
    row.append(&toggle);
    parent.append(&row);
}

fn number_row(parent: &GtkBox, title: &str, key: &'static str, default: u32, min: f64, max: f64) {
    let row = GtkBox::new(Orientation::Horizontal, 12);
    let label = Label::new(Some(title));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    let value = SpinButton::with_range(min, max, 1.0);
    value.set_valign(Align::Center);
    value.set_value(number(key, default) as f64);
    value.connect_value_changed(move |widget| save(key, serde_json::json!(widget.value_as_int())));
    row.append(&label);
    row.append(&value);
    parent.append(&row);
}

pub fn make_wellbeing_page() -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 16);
    page.set_margin_top(12);
    page.set_margin_bottom(20);
    page.set_margin_start(20);
    page.set_margin_end(20);

    let title = Label::new(Some("Wellbeing"));
    title.set_xalign(0.0);
    title.add_css_class("page-title");
    let description = Label::new(Some(
        "Manage screen-time limits and healthy break routines.",
    ));
    description.set_xalign(0.0);
    description.set_wrap(true);
    description.add_css_class("page-description");
    page.append(&title);
    page.append(&description);

    let (daily, daily_rows) = section(
        "Daily screen-time limit",
        "Set a daily usage target and choose when to receive a warning.",
    );
    switch_row(
        &daily_rows,
        "Enable daily limit",
        "wellbeing_daily_enabled",
        false,
    );
    number_row(
        &daily_rows,
        "Daily limit (hours)",
        "wellbeing_daily_hours",
        4,
        1.0,
        24.0,
    );
    number_row(
        &daily_rows,
        "Warning before limit (minutes)",
        "wellbeing_warning_minutes",
        15,
        1.0,
        120.0,
    );
    switch_row(
        &daily_rows,
        "Enable grayscale at limit",
        "wellbeing_grayscale_enabled",
        false,
    );
    page.append(&daily);

    let (eyes, eyes_rows) = section(
        "Eyesight breaks",
        "Schedule regular breaks to rest your eyes.",
    );
    switch_row(
        &eyes_rows,
        "Enable eyesight breaks",
        "wellbeing_eyes_enabled",
        true,
    );
    number_row(
        &eyes_rows,
        "Break interval (minutes)",
        "wellbeing_eyes_interval",
        20,
        5.0,
        180.0,
    );
    number_row(
        &eyes_rows,
        "Break duration (minutes)",
        "wellbeing_eyes_duration",
        10,
        1.0,
        60.0,
    );
    page.append(&eyes);

    let (movement, movement_rows) = section(
        "Movement breaks",
        "Build regular movement into your screen time.",
    );
    switch_row(
        &movement_rows,
        "Enable movement breaks",
        "wellbeing_movement_enabled",
        true,
    );
    number_row(
        &movement_rows,
        "Break interval (minutes)",
        "wellbeing_movement_interval",
        60,
        5.0,
        240.0,
    );
    number_row(
        &movement_rows,
        "Break duration (minutes)",
        "wellbeing_movement_duration",
        5,
        1.0,
        60.0,
    );
    page.append(&movement);

    let status = Label::new(Some(
        "Tracking service is not connected yet. These preferences are saved locally.",
    ));
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.add_css_class("page-description");
    page.append(&status);

    page
}
