mod bluetooth_page;
mod datetime_page;
mod display_page;
mod ipc;
mod language_region_page;
mod location_services_page;
mod mouse_touchpad_page;
mod network_page;
mod notifications_page;
mod overview;
mod power_page;
mod privacy_security_page;
mod sound_page;
mod system_page;
mod wellbeing_page;
mod workspace_page;

use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{
    Application, ApplicationWindow, Box as GtkBox, Button, CssProvider, FlowBox, Image, Label,
    Orientation, Popover, Scale, ScrolledWindow, SearchEntry, Stack, StackTransitionType,
    ToggleButton,
};

const CSS: &str = r#"
window {
    background: rgba(13, 22, 39, 0.78);
    color: #edf4ff;
}

.sidebar {
    background: rgba(20, 34, 57, 0.58);
    border-right: 1px solid rgba(190, 215, 255, 0.15);
    padding: 16px 10px;
    min-width: 250px;
    max-width: 250px;
}

.search-trigger {
    background: rgba(105, 145, 195, 0.12);
    color: #edf4ff;
    border: 1px solid rgba(150, 185, 230, 0.24);
    border-radius: 8px;
    min-width: 36px;
    min-height: 36px;
    padding: 5px;
    box-shadow: none;
}

.search-trigger:hover {
    background: rgba(105, 160, 230, 0.24);
    border-color: rgba(150, 195, 255, 0.38);
}

.search-popover,
.search-popover > contents {
    background: #142238;
    color: #edf4ff;
    border: 1px solid rgba(170, 200, 240, 0.22);
    border-radius: 13px;
}

.search-content,
.search-results {
    background: transparent;
}

.search-entry,
.search-entry text {
    background: #091525;
    background-color: #091525;
    color: #edf4ff;
    caret-color: #edf4ff;
    border: 1px solid rgba(150, 185, 230, 0.35);
    border-radius: 9px;
    min-height: 38px;
    padding: 4px 9px;
}

.search-entry:focus,
.search-entry:focus text {
    background: #091525;
    color: #edf4ff;
    border-color: #5599ed;
    box-shadow: none;
}

.search-entry:focus {
    border-color: #5599ed;
    box-shadow: none;
}

.search-result {
    background: rgba(105, 145, 195, 0.10);
    color: #edf4ff;
    border: 1px solid rgba(150, 185, 230, 0.12);
    border-radius: 8px;
    padding: 3px 5px;
}

.search-result:hover {
    background: rgba(105, 160, 230, 0.22);
    border-color: rgba(150, 195, 255, 0.28);
}

.search-result .card-title {
    color: #edf4ff;
}

.search-result .card-description {
    color: rgba(205, 222, 247, 0.72);
}

.brand {
    color: #f2f7ff;
    font-size: 19px;
    font-weight: 700;
    padding: 6px 9px 2px 9px;
}

.brand-subtitle {
    color: rgba(195, 213, 239, 0.62);
    font-size: 11px;
    padding: 0 9px 16px 9px;
}

.nav-button {
    background: transparent;
    color: rgba(211, 225, 246, 0.76);
    border: 1px solid transparent;
    border-radius: 8px;
    padding: 8px 10px;
    margin: 1px 0;
    text-align: left;
}

.nav-button:hover {
    background: rgba(170, 205, 255, 0.10);
    color: #ffffff;
    border-color: rgba(190, 220, 255, 0.10);
}

.nav-button.selected {
    background: rgba(75, 145, 235, 0.22);
    color: #9bcaff;
    border: 1px solid rgba(115, 175, 255, 0.24);
    font-weight: 600;
}

.main-area {
    background: rgba(12, 22, 40, 0.28);
    padding: 12px 16px;
}

.page-title {
    color: #f1f6ff;
    font-size: 24px;
    font-weight: 700;
}

.page-description {
    color: rgba(195, 213, 239, 0.68);
    font-size: 13px;
    margin-bottom: 14px;
}

.settings-card {
    background: linear-gradient(
        135deg,
        rgba(160, 195, 240, 0.13),
        rgba(90, 125, 180, 0.07)
    );
    border: 1px solid rgba(195, 220, 255, 0.18);
    border-radius: 11px;
    padding: 14px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.12);
}

.card-title {
    color: #e7f1ff;
    font-size: 13px;
    font-weight: 600;
}

.card-description {
    color: rgba(202, 220, 246, 0.72);
    font-size: 12px;
}

.section-label {
    color: rgba(195, 213, 239, 0.65);
    font-size: 11px;
    font-weight: 700;
}

.appearance-style-choice {
    min-height: 104px;
    padding: 12px;
    border-radius: 10px;
    border: 1px solid rgba(190, 215, 255, 0.18);
    background: rgba(125, 165, 220, 0.08);
}

.appearance-style-choice:checked {
    border: 2px solid @accent_color;
    background: alpha(@accent_color, 0.13);
}

.appearance-style-choice image {
    -gtk-icon-size: 28px;
}

.accent-swatch {
    min-width: 34px;
    min-height: 34px;
    padding: 0;
    border-radius: 999px;
    border: 2px solid transparent;
    color: white;
    font-size: 18px;
}

.accent-swatch:checked {
    border: 3px solid @theme_fg_color;
    box-shadow: 0 0 0 2px @accent_color;
}

.accent-swatch.blue { background: #3584e4; }
.accent-swatch.teal { background: #2190a4; }
.accent-swatch.green { background: #3a944a; }
.accent-swatch.yellow { background: #c88800; }
.accent-swatch.orange { background: #e66100; }
.accent-swatch.red { background: #e01b24; }
.accent-swatch.pink { background: #d56199; }
.accent-swatch.purple { background: #9141ac; }
.accent-swatch.slate { background: #6e7b8b; }


/* Vanta System — compact About page */
.system-about-panel {
    background: rgba(48, 49, 56, 0.88);
    border: 1px solid rgba(190, 200, 218, 0.12);
    border-radius: 16px;
    padding: 10px;
}
.system-about-row {
    min-height: 40px;
    padding: 4px 8px;
    border-bottom: 1px solid rgba(205, 215, 231, 0.09);
}
.system-info-name {
    color: rgba(190, 205, 226, 0.66);
    font-size: 11px;
    font-weight: 600;
}
.system-info-value {
    color: #f1f4fa;
    font-size: 13px;
    font-weight: 500;
}
.system-column-title {
    color: #f1f4fa;
    font-size: 14px;
    font-weight: 700;
}
.system-dialog-title {
    color: #f4f6fb;
    font-size: 20px;
    font-weight: 700;
}
.system-details-button {
    min-height: 34px;
    margin: 4px 4px 2px 4px;
    border-radius: 9px;
    font-weight: 600;
}

/* Vanta Sound — dedicated audio control surface */
.sound-page {
    padding: 8px 6px 28px 6px;
}


/* Vanta Display page */
.display-page {
    background: transparent;
}
.display-title {
    color: #f4f6fb;
    font-size: 27px;
    font-weight: 700;
}
.display-subtitle {
    color: rgba(205, 215, 231, 0.66);
    font-size: 13px;
}
.display-settings-group {
    background: rgba(48, 49, 56, 0.88);
    border: 1px solid rgba(190, 200, 218, 0.10);
    border-radius: 13px;
    padding: 8px 14px;
}
.display-group-title {
    color: rgba(180, 195, 216, 0.58);
    font-size: 10px;
    font-weight: 800;
    letter-spacing: 1.2px;
    padding: 9px 2px 5px 2px;
}
.display-setting-row {
    min-height: 48px;
    padding: 8px 2px;
}
.display-row-separated {
    border-bottom: 1px solid rgba(205, 215, 231, 0.10);
}
.display-setting-name {
    color: #edf1f8;
    font-size: 13px;
}
.display-setting-value {
    color: rgba(220, 228, 241, 0.78);
    font-size: 13px;
}
.display-live-info {
    color: rgba(190, 207, 230, 0.70);
    font-size: 11px;
    padding: 2px 3px;
}

.sound-title {
    color: #f4f8ff;
    font-size: 30px;
    font-weight: 750;
    letter-spacing: -0.8px;
}

.sound-subtitle {
    color: rgba(195, 215, 243, 0.66);
    font-size: 13px;
}

.sound-eyebrow {
    color: rgba(159, 190, 229, 0.70);
    font-size: 10px;
    font-weight: 800;
    letter-spacing: 1.5px;
}

.sound-status {
    color: #8ce2bd;
    background: rgba(52, 172, 126, 0.13);
    border: 1px solid rgba(90, 210, 165, 0.22);
    border-radius: 999px;
    padding: 7px 12px;
    font-size: 10px;
    font-weight: 750;
}

.sound-card {
    background: linear-gradient(
        145deg,
        rgba(113, 157, 219, 0.13),
        rgba(39, 61, 95, 0.18)
    );
    border: 1px solid rgba(177, 207, 248, 0.17);
    border-radius: 17px;
    padding: 20px;
}

.sound-output-card {
    background: linear-gradient(
        135deg,
        rgba(59, 119, 204, 0.20),
        rgba(38, 60, 98, 0.22)
    );
    border-color: rgba(113, 170, 244, 0.26);
}

.sound-card-title {
    color: #edf5ff;
    font-size: 16px;
    font-weight: 700;
}

.sound-card-description {
    color: rgba(191, 211, 239, 0.68);
    font-size: 12px;
}

.sound-device-icon {
    color: #a9ceff;
    background: rgba(93, 151, 225, 0.17);
    border: 1px solid rgba(135, 183, 243, 0.18);
    border-radius: 13px;
    padding: 12px;
    font-size: 25px;
    font-weight: 700;
}

.sound-device-name {
    color: #f1f6ff;
    font-size: 14px;
    font-weight: 650;
}

.sound-device-detail {
    color: rgba(193, 214, 242, 0.63);
    font-size: 11px;
}

.sound-value {
    color: #acd0ff;
    font-size: 16px;
    font-weight: 750;
}

.sound-page scale trough {
    min-height: 8px;
    background: rgba(185, 211, 247, 0.15);
    border-radius: 999px;
}

.sound-page scale highlight {
    background: #6daaf5;
    border-radius: 999px;
}

.sound-page scale slider {
    min-width: 18px;
    min-height: 18px;
    background: #f3f8ff;
    border: 2px solid #78b2fa;
    border-radius: 999px;
}

.sound-page progressbar trough {
    min-height: 16px;
    background: rgba(174, 203, 239, 0.12);
    border: 1px solid rgba(177, 207, 248, 0.12);
    border-radius: 999px;
}

.sound-page progressbar progress {
    min-height: 14px;
    background: linear-gradient(90deg, #4f9ce9, #63d8b0);
    border-radius: 999px;
}

.sound-meter-caption {
    color: rgba(191, 213, 241, 0.70);
    font-size: 11px;
}

.sound-action {
    min-height: 32px;
    padding: 5px 12px;
    border-radius: 9px;
    font-weight: 650;
}

.sound-primary-action {
    background: #397fd0;
    color: white;
    border: 1px solid rgba(151, 196, 251, 0.25);
}

.sound-primary-action:hover {
    background: #4c91e2;
}

.sound-secondary-action {
    background: rgba(156, 190, 235, 0.10);
    color: #dceaff;
    border: 1px solid rgba(174, 205, 245, 0.17);
}

.sound-secondary-action:hover {
    background: rgba(156, 190, 235, 0.19);
}

.sound-output-tile {
    min-height: 52px;
    padding: 8px 10px;
    border-radius: 10px;
    color: #dceaff;
    background: rgba(156, 190, 235, 0.08);
    border: 1px solid rgba(174, 205, 245, 0.17);
    font-size: 11px;
    font-weight: 650;
}

.sound-output-tile:checked {
    color: #ffffff;
    background: rgba(57, 127, 208, 0.55);
    border: 1px solid rgba(135, 183, 243, 0.75);
}

.sound-recording-indicator trough {
    min-height: 7px;
    background: rgba(174, 203, 239, 0.10);
    border: none;
    border-radius: 999px;
}

.sound-recording-indicator progress {
    min-height: 7px;
    background: linear-gradient(90deg, #397fd0, #63d8b0);
    border-radius: 999px;
}

.sound-device-list {
    color: rgba(207, 224, 247, 0.83);
    font-size: 12px;
}

.sound-privacy {
    color: rgba(166, 197, 230, 0.56);
    font-size: 11px;
}


/* Vanta Display — monitor workspace and configuration surface */
.display-page {
    padding: 4px 6px 8px 6px;
}

.display-title {
    color: #f4f8ff;
    font-size: 30px;
    font-weight: 750;
    letter-spacing: -0.8px;
}

.display-subtitle {
    color: rgba(195, 215, 243, 0.66);
    font-size: 13px;
}

.display-eyebrow {
    color: rgba(159, 190, 229, 0.70);
    font-size: 10px;
    font-weight: 800;
    letter-spacing: 1.5px;
}

.display-card {
    background: linear-gradient(
        145deg,
        rgba(113, 157, 219, 0.13),
        rgba(39, 61, 95, 0.18)
    );
    border: 1px solid rgba(177, 207, 248, 0.17);
    border-radius: 17px;
    padding: 20px;
}

.display-preview-card {
    background: linear-gradient(
        145deg,
        rgba(73, 128, 205, 0.19),
        rgba(35, 58, 91, 0.24)
    );
}

.display-preview-stage {
    background: radial-gradient(
        ellipse at center,
        rgba(81, 145, 226, 0.13),
        rgba(20, 36, 60, 0.04) 72%
    );
    border-radius: 14px;
    padding: 18px;
}

.display-monitor-frame {
    background: linear-gradient(145deg, #7896bc, #344c6d);
    border: 1px solid rgba(207, 228, 255, 0.48);
    border-radius: 11px;
    padding: 4px;
}

.display-monitor-screen {
    background: linear-gradient(145deg, #182d4b, #0d192d);
    border: 1px solid rgba(169, 206, 255, 0.25);
    border-radius: 7px;
}

.display-monitor-brand {
    color: #b7d7ff;
    font-size: 22px;
    font-weight: 800;
    letter-spacing: 5px;
}

.display-monitor-mode {
    color: rgba(214, 231, 255, 0.82);
    font-size: 11px;
    padding-bottom: 9px;
}

.display-monitor-stand {
    color: #7896bc;
    font-size: 19px;
    font-weight: 800;
}

.display-preview-caption {
    color: rgba(195, 215, 243, 0.58);
    font-size: 11px;
}

.display-device-icon {
    color: #a9ceff;
    background: rgba(93, 151, 225, 0.17);
    border: 1px solid rgba(135, 183, 243, 0.18);
    border-radius: 13px;
    padding: 10px;
    font-size: 25px;
    font-weight: 700;
}

.display-device-title {
    color: #edf4ff;
    font-size: 15px;
    font-weight: 700;
}

.display-live-details {
    color: rgba(195, 215, 243, 0.72);
    font-size: 12px;
}

.display-live-status {
    color: #8ce2bd;
    background: rgba(52, 172, 126, 0.13);
    border: 1px solid rgba(90, 210, 165, 0.22);
    border-radius: 999px;
    padding: 6px 9px;
    font-size: 10px;
    font-weight: 800;
}

.display-setting-row {
    min-height: 40px;
    padding: 4px 0;
    border-bottom: 1px solid rgba(177, 207, 248, 0.10);
}

.display-setting-name {
    color: #e7f1ff;
    font-size: 13px;
    font-weight: 600;
}

.display-setting-value {
    color: rgba(195, 215, 243, 0.62);
    font-size: 12px;
}

.display-footnote {
    color: rgba(195, 215, 243, 0.54);
    font-size: 11px;
    margin-top: 5px;
}


/* Vanta — balanced, readable page sizing */
.system-about-panel {
    padding: 22px;
    border-radius: 18px;
}
.system-about-row {
    min-height: 58px;
    padding: 9px 12px;
}
.system-info-name {
    font-size: 13px;
}
.system-info-value {
    font-size: 16px;
}
.system-column-title {
    font-size: 17px;
}
.system-details-button {
    min-height: 42px;
    margin-top: 10px;
}

.display-page {
    padding: 6px 12px 10px;
}
.display-title {
    font-size: 34px;
}
.display-subtitle {
    font-size: 15px;
}
.display-settings-group {
    padding: 16px 22px;
    border-radius: 16px;
}
.display-group-title {
    font-size: 12px;
    padding: 12px 3px 8px;
}
.display-setting-row {
    min-height: 62px;
    padding: 10px 4px;
}
.display-setting-name {
    font-size: 15px;
}
.display-setting-value {
    font-size: 14px;
}
.display-live-info,
.display-live-details {
    font-size: 13px;
}
.display-footnote {
    font-size: 12px;
}


/* Back navigation: opaque and visible without hover */
button.page-back-button {
    background: #243b59;
    background-color: #243b59;
    background-image: none;
    color: #f4f8ff;
    border: 1px solid #6688b5;
    border-radius: 6px;
    padding: 2px 8px;
    min-width: 0;
    min-height: 22px;
    font-size: 0.82em;
    font-weight: 600;
    box-shadow: none;
}

button.page-back-button label {
    color: #f4f8ff;
}

button.page-back-button:hover {
    background: #31547d;
    background-color: #31547d;
    color: #ffffff;
    border-color: #8db8ed;
}

button.page-back-button:focus {
    border: 2px solid #8db8ed;
    box-shadow: none;
}

button.page-back-button:active {
    background: #1b304b;
    background-color: #1b304b;
}
"#;

fn label(text: &str, class: &str) -> Label {
    let widget = Label::new(Some(text));
    widget.set_xalign(0.0);
    widget.set_wrap(true);
    widget.add_css_class(class);
    widget
}

fn make_card(title: &str, description: &str) -> GtkBox {
    let section = GtkBox::new(Orientation::Vertical, 6);
    section.set_hexpand(true);
    section.set_halign(gtk4::Align::Fill);
    section.append(&label(title, "card-title"));
    section.append(&label(description, "card-description"));
    section
}

fn make_overview_page() -> (GtkBox, Vec<Label>) {
    let page = GtkBox::new(Orientation::Vertical, 10);
    page.set_hexpand(true);
    page.set_halign(gtk4::Align::Fill);
    page.set_margin_top(8);
    page.set_margin_bottom(24);
    page.set_margin_start(8);
    page.set_margin_end(24);

    page.append(&label("Overview", "page-title"));
    page.append(&label(
        "Live information about your Vanta system.",
        "page-description",
    ));

    let mut status_labels = Vec::new();

    for title in ["Network", "Bluetooth", "Power", "Storage"] {
        let section = GtkBox::new(Orientation::Vertical, 6);
        section.set_hexpand(true);
        section.set_halign(gtk4::Align::Fill);
        section.append(&label(title, "card-title"));

        let status = label("Loading system information…", "card-description");
        status.set_selectable(true);
        section.append(&status);
        status_labels.push(status);

        page.append(&section);
    }

    (page, status_labels)
}

fn make_page(title: &str, description: &str, cards: &[(&str, &str)]) -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 10);
    page.set_hexpand(true);
    page.set_halign(gtk4::Align::Fill);
    page.set_margin_top(8);
    page.set_margin_bottom(24);
    page.set_margin_start(8);
    page.set_margin_end(24);

    page.append(&label(title, "page-title"));
    page.append(&label(description, "page-description"));

    for (card_title, card_description) in cards {
        page.append(&make_card(card_title, card_description));
    }

    page
}

fn make_setting_row(title: &str, description: &str, control: &impl IsA<gtk4::Widget>) -> GtkBox {
    let row = GtkBox::new(Orientation::Vertical, 8);
    row.set_hexpand(true);
    row.set_halign(gtk4::Align::Fill);

    let text = GtkBox::new(Orientation::Vertical, 3);
    text.set_hexpand(true);
    text.set_halign(gtk4::Align::Fill);
    text.append(&label(title, "card-title"));
    text.append(&label(description, "card-description"));

    control.set_hexpand(true);
    control.set_halign(gtk4::Align::Fill);

    row.append(&text);
    row.append(control);
    row
}

fn apply_appearance_css(provider: &CssProvider, theme: u32, accent: u32, glass: f64) {
    let accents = [
        "#3584e4", "#2190a4", "#3a944a", "#c88800", "#e66100", "#e01b24", "#d56199", "#9141ac",
        "#6e7b8b",
    ];
    let accent_color = accents.get(accent as usize).unwrap_or(&accents[0]);

    let overrides = if theme == 1 {
        format!(
            r#"
            window {{
                background: rgba(225, 234, 247, 0.94);
                color: #17263d;
            }}
            .sidebar {{
                background: rgba(238, 244, 253, {glass});
                border-right: 1px solid rgba(50, 75, 110, 0.16);
            }}
            .main-area {{
                background: rgba(220, 231, 247, 0.25);
            }}
            .brand, .page-title, .card-title {{
                color: #172b49;
            }}
            .brand-subtitle, .page-description, .card-description,
            .section-label {{
                color: rgba(35, 55, 85, 0.70);
            }}
            .settings-card {{
                background: rgba(255, 255, 255, {glass});
                border: 1px solid rgba(65, 95, 135, 0.20);
            }}
            .nav-button {{
                color: #405574;
            }}
            .nav-button.selected {{
                background: alpha({accent_color}, 0.15);
                color: {accent_color};
                border-color: alpha({accent_color}, 0.35);
            }}

            /* Complete light surface */
            .sidebar label, .main-area label {{
                color: #263953;
            }}
            .sidebar .brand {{
                color: #172b49;
            }}
            .sidebar .brand-subtitle {{
                color: #64758d;
            }}
            .main-area .page-title, .main-area .card-title {{
                color: #172b49;
            }}
            .main-area .page-description,
            .main-area .card-description,
            .main-area .section-label {{
                color: #64758d;
            }}
            .settings-card, .appearance-style-choice {{
                background: #ffffff;
                color: #263953;
                border: 1px solid #d5dfed;
                box-shadow: 0 3px 12px rgba(35, 55, 85, 0.06);
            }}
            .appearance-style-choice:checked {{
                background: alpha({accent_color}, 0.10);
                border: 2px solid {accent_color};
            }}
            .nav-button {{
                background: transparent;
                color: #405574;
            }}
            .nav-button:hover {{
                background: #e5edf8;
                color: #172b49;
            }}
            .nav-button.selected {{
                background: alpha({accent_color}, 0.13);
                color: {accent_color};
                border-color: alpha({accent_color}, 0.35);
            }}
            /* Keep search surfaces dark in both appearance modes */
            .search-trigger {{
                background: #1b304c;
                color: #edf4ff;
                border: 1px solid rgba(150, 185, 230, 0.28);
                box-shadow: none;
            }}
            .search-trigger:hover {{
                background: #29466b;
                border-color: #5599ed;
            }}
            .search-popover,
            .search-popover > contents {{
                background: #142238;
                color: #edf4ff;
                border: 1px solid rgba(170, 200, 240, 0.22);
            }}
            .search-content,
            .search-results {{
                background: transparent;
            }}
            .search-entry,
            .search-entry text {{
                background: #091525;
                background-color: #091525;
                color: #edf4ff;
                caret-color: #edf4ff;
                border: 1px solid rgba(150, 185, 230, 0.35);
            }}
            .search-entry:focus,
            .search-entry:focus text {{
                background: #091525;
                color: #edf4ff;
                border-color: {accent_color};
                box-shadow: none;
            }}
            .search-result {{
                background: #1b304c;
                color: #edf4ff;
                border: 1px solid rgba(150, 185, 230, 0.18);
            }}
            .search-result:hover {{
                background: #29466b;
                border-color: alpha({accent_color}, 0.55);
            }}
            .search-result .card-title {{
                color: #edf4ff;
            }}
            .search-result .card-description {{
                color: #bdcde3;
            }}

            .main-area button:not(.accent-swatch) {{
                color: #263953;
            }}
            .main-area entry, .main-area textview,
            .main-area spinbutton, .main-area dropdown,
            .main-area combobox {{
                color: #263953;
                background: #ffffff;
                border: 1px solid #cbd7e7;
            }}
            .main-area scale trough,
            .main-area progressbar trough {{
                background: #dce5f0;
            }}
            .main-area scale highlight,
            .main-area progressbar progress {{
                background: {accent_color};
            }}

            /* Sound page light palette */
            .sound-title, .sound-card-title,
            .sound-device-name {{
                color: #172b49;
            }}
            .sound-subtitle, .sound-eyebrow,
            .sound-card-description, .sound-device-detail,
            .sound-meter-caption, .sound-device-list,
            .sound-privacy {{
                color: #64758d;
            }}
            .sound-card, .sound-output-card {{
                background: #ffffff;
                border: 1px solid #d5dfed;
            }}
            .sound-device-icon {{
                color: {accent_color};
                background: #eaf1fa;
                border-color: #d5dfed;
            }}
            .sound-value {{
                color: {accent_color};
            }}
            .sound-output-tile {{
                color: #263953;
                background: #f0f4fa;
                border-color: #d5dfed;
            }}
            .sound-output-tile:checked {{
                color: #172b49;
                background: alpha({accent_color}, 0.15);
                border-color: {accent_color};
            }}
            .sound-secondary-action {{
                color: #263953;
                background: #edf2f8;
                border-color: #d5dfed;
            }}
        "#
        )
    } else {
        format!(
            r#"
            window {{
                background: rgba(13, 22, 39, 0.78);
                color: #edf4ff;
            }}
            .sidebar {{
                background: rgba(20, 34, 57, {glass});
                border-right: 1px solid rgba(190, 215, 255, 0.15);
            }}
            .main-area {{
                background: rgba(12, 22, 40, 0.28);
            }}
            .brand, .page-title {{
                color: #f1f6ff;
            }}
            .card-title {{
                color: #e7f1ff;
            }}
            .brand-subtitle, .page-description, .card-description,
            .section-label {{
                color: rgba(195, 213, 239, 0.68);
            }}
            .settings-card {{
                background: rgba(125, 165, 220, {glass});
                border: 1px solid rgba(195, 220, 255, 0.18);
            }}
            .nav-button.selected {{
                background: alpha({accent_color}, 0.22);
                color: {accent_color};
                border-color: alpha({accent_color}, 0.35);
            }}
        "#
        )
    };

    provider.load_from_data(&format!("{CSS}\n{overrides}"));
}

fn appearance_config_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
        })?;
    Some(base.join("vanta").join("theme.json"))
}

fn load_appearance_preferences() -> (u32, u32, f64) {
    let Some(path) = appearance_config_path() else {
        return (0, 0, 0.13);
    };
    let Ok(contents) =
        std::fs::read_to_string(&path).or_else(|_| std::fs::read_to_string("ui/theme.json"))
    else {
        return (0, 0, 0.13);
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&contents) else {
        return (0, 0, 0.13);
    };
    let style = value
        .get("appearance_style")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0)
        .min(1) as u32;
    let accent = value
        .get("appearance_accent")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0)
        .min(8) as u32;
    let glass = value
        .get("glass_intensity")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(0.13)
        .clamp(0.0, 0.35);
    (style, accent, glass)
}

fn save_appearance_preferences(style: u32, accent: u32, glass: f64) {
    let Some(path) = appearance_config_path() else {
        eprintln!("vanta-settings: cannot determine theme config directory");
        return;
    };
    let parent = path.parent().expect("theme config parent");
    if let Err(error) = std::fs::create_dir_all(parent) {
        eprintln!("vanta-settings: cannot create theme config directory: {error}");
        return;
    }

    let mut value = std::fs::read_to_string(&path)
        .or_else(|_| std::fs::read_to_string("ui/theme.json"))
        .ok()
        .and_then(|contents| serde_json::from_str::<serde_json::Value>(&contents).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));

    let accents = [
        "3584E4", "2190A4", "3A944A", "C88800", "E66100", "E01B24", "D56199", "9141AC", "6E7B8B",
    ];
    let rgb = accents[accent.min(8) as usize];

    value["appearance_style"] = serde_json::json!(style);
    value["appearance_accent"] = serde_json::json!(accent);
    value["glass_intensity"] = serde_json::json!(glass);
    value["accent"] = serde_json::json!(format!("FF{rgb}"));
    value["panel_accent"] = serde_json::json!(format!("66{rgb}"));

    let alpha = (glass * 255.0).round() as u8;
    let old_glass = value
        .get("glass_surface")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("603D526D");
    let rgb_part = old_glass.trim_start_matches('#').trim_start_matches("0x");
    let rgb_part = if rgb_part.len() >= 6 {
        &rgb_part[rgb_part.len() - 6..]
    } else {
        "3D526D"
    };
    value["glass_surface"] = serde_json::json!(format!("{alpha:02X}{rgb_part}"));

    if style == 1 {
        value["panel"] = serde_json::json!("E6EEF4FD");
        value["surface"] = serde_json::json!("FFF7FAFF");
        value["surface_hover"] = serde_json::json!("FFE5EDF8");
        value["text"] = serde_json::json!("FF17263D");
        value["text_muted"] = serde_json::json!("FF52647D");
        value["border"] = serde_json::json!("557D91B5");
        value["quick_panel"] = serde_json::json!("F0E8EEF7");
        value["quick_card"] = serde_json::json!("FFFFFFFF");
        value["quick_active"] = serde_json::json!("FFE0E9F5");
        value["quick_track"] = serde_json::json!("FFB9C8DA");
    } else {
        value["panel"] = serde_json::json!("90101828");
        value["surface"] = serde_json::json!("FF252D40");
        value["surface_hover"] = serde_json::json!("FF35415A");
        value["text"] = serde_json::json!("FFF2F5FC");
        value["text_muted"] = serde_json::json!("FF9AA8BD");
        value["border"] = serde_json::json!("557D91B5");
        value["quick_panel"] = serde_json::json!("F0222427");
        value["quick_card"] = serde_json::json!("FF34373B");
        value["quick_active"] = serde_json::json!("FF45494E");
        value["quick_track"] = serde_json::json!("FF555A61");
    }

    let temporary = parent.join("theme.json.tmp");
    let result = serde_json::to_vec_pretty(&value)
        .map_err(|error| std::io::Error::other(error.to_string()))
        .and_then(|bytes| std::fs::write(&temporary, bytes))
        .and_then(|_| std::fs::rename(&temporary, &path));

    if let Err(error) = result {
        eprintln!("vanta-settings: failed to save appearance: {error}");
    }
}

fn make_appearance_page(provider: CssProvider) -> GtkBox {
    use std::cell::Cell;
    use std::rc::Rc;

    let page = GtkBox::new(Orientation::Vertical, 18);
    page.set_hexpand(true);
    page.set_halign(gtk4::Align::Fill);
    page.set_margin_top(8);
    page.set_margin_bottom(24);
    page.set_margin_start(8);
    page.set_margin_end(24);

    page.append(&label("Appearance", "page-title"));
    page.append(&label(
        "Shape the visual identity of your Vanta desktop.",
        "page-description",
    ));

    let (initial_theme, initial_accent, initial_glass) = load_appearance_preferences();
    let theme = Rc::new(Cell::new(initial_theme));
    let accent = Rc::new(Cell::new(initial_accent));
    let glass = Rc::new(Cell::new(initial_glass));

    let style_section = GtkBox::new(Orientation::Vertical, 10);
    style_section.set_hexpand(true);
    style_section.set_halign(gtk4::Align::Fill);
    style_section.append(&label("Style", "card-title"));
    style_section.append(&label(
        "Choose the overall appearance of your Vanta desktop.",
        "card-description",
    ));

    let style_choices = GtkBox::new(Orientation::Horizontal, 12);
    style_choices.set_hexpand(true);
    style_choices.set_halign(gtk4::Align::Fill);
    let mut first_style: Option<ToggleButton> = None;

    for (index, (name, icon_name)) in [
        ("Dark", "weather-clear-night-symbolic"),
        ("Light", "weather-clear-symbolic"),
    ]
    .into_iter()
    .enumerate()
    {
        let button = ToggleButton::new();
        button.add_css_class("appearance-style-choice");
        button.set_hexpand(true);
        button.set_tooltip_text(Some(name));

        let content = GtkBox::new(Orientation::Vertical, 8);
        content.set_halign(gtk4::Align::Center);
        content.set_valign(gtk4::Align::Center);
        let icon = Image::from_icon_name(icon_name);
        icon.set_pixel_size(30);
        content.append(&icon);
        content.append(&label(name, "card-title"));
        button.set_child(Some(&content));

        if let Some(first) = first_style.as_ref() {
            button.set_group(Some(first));
        } else {
            first_style = Some(button.clone());
        }

        button.set_active(index as u32 == initial_theme);

        let p = provider.clone();
        let a = accent.clone();
        let g = glass.clone();
        let t = theme.clone();
        button.connect_toggled(move |button| {
            if !button.is_active() {
                return;
            }
            let selected = index as u32;
            t.set(selected);
            apply_appearance_css(&p, selected, a.get(), g.get());
            save_appearance_preferences(selected, a.get(), g.get());
        });

        style_choices.append(&button);
    }

    style_section.append(&style_choices);
    page.append(&style_section);

    let accent_section = GtkBox::new(Orientation::Vertical, 10);
    accent_section.set_hexpand(true);
    accent_section.set_halign(gtk4::Align::Fill);
    accent_section.append(&label("Accent Color", "card-title"));
    accent_section.append(&label(
        "Choose the highlight colour used by Vanta controls.",
        "card-description",
    ));

    let accent_choices = FlowBox::new();
    accent_choices.set_selection_mode(gtk4::SelectionMode::None);
    accent_choices.set_min_children_per_line(3);
    accent_choices.set_max_children_per_line(9);
    accent_choices.set_row_spacing(10);
    accent_choices.set_column_spacing(10);
    accent_choices.set_hexpand(true);
    accent_choices.set_halign(gtk4::Align::Start);

    let accent_options = [
        ("Blue", "blue"),
        ("Teal", "teal"),
        ("Green", "green"),
        ("Yellow", "yellow"),
        ("Orange", "orange"),
        ("Red", "red"),
        ("Pink", "pink"),
        ("Purple", "purple"),
        ("Slate", "slate"),
    ];
    let mut first_accent: Option<ToggleButton> = None;

    for (index, (name, css_class)) in accent_options.into_iter().enumerate() {
        let button = ToggleButton::with_label("●");
        button.add_css_class("accent-swatch");
        button.add_css_class(css_class);
        button.set_tooltip_text(Some(name));
        button.set_size_request(38, 38);

        if let Some(first) = first_accent.as_ref() {
            button.set_group(Some(first));
        } else {
            first_accent = Some(button.clone());
        }

        button.set_active(index as u32 == initial_accent);

        let p = provider.clone();
        let t = theme.clone();
        let g = glass.clone();
        let a = accent.clone();
        button.connect_toggled(move |button| {
            if !button.is_active() {
                return;
            }
            let selected = index as u32;
            a.set(selected);
            apply_appearance_css(&p, t.get(), selected, g.get());
            save_appearance_preferences(t.get(), selected, g.get());
        });

        accent_choices.insert(&button, -1);
    }

    accent_section.append(&accent_choices);
    page.append(&accent_section);

    let glass_section = GtkBox::new(Orientation::Vertical, 8);
    glass_section.set_hexpand(true);
    glass_section.set_halign(gtk4::Align::Fill);

    let glass_scale = Scale::with_range(Orientation::Horizontal, 0.0, 0.35, 0.01);
    glass_scale.set_value(initial_glass);
    glass_scale.set_draw_value(false);
    glass_scale.set_hexpand(true);
    glass_scale.set_halign(gtk4::Align::Fill);

    let p = provider.clone();
    let t = theme.clone();
    let a = accent.clone();
    let g = glass.clone();
    glass_scale.connect_value_changed(move |scale| {
        let value = scale.value();
        g.set(value);
        apply_appearance_css(&p, t.get(), a.get(), value);
        save_appearance_preferences(t.get(), a.get(), value);
    });

    glass_section.append(&label("Glass intensity", "card-title"));
    glass_section.append(&label(
        "Adjust the translucency of Vanta's surfaces.",
        "card-description",
    ));
    glass_section.append(&glass_scale);
    page.append(&glass_section);

    let preview = GtkBox::new(Orientation::Vertical, 8);
    preview.set_hexpand(true);
    preview.set_halign(gtk4::Align::Fill);
    preview.append(&label("Live preview", "card-title"));
    preview.append(&label(
        "Your style, accent colour and glass intensity are applied immediately.",
        "card-description",
    ));
    page.append(&preview);

    apply_appearance_css(&provider, initial_theme, initial_accent, initial_glass);
    page
}

fn build_ui(application: &Application) {
    let provider = CssProvider::new();
    provider.load_from_data(CSS);

    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let window = ApplicationWindow::builder()
        .application(application)
        .title("Vanta Settings")
        .default_width(1100)
        .default_height(760)
        .build();

    let root = GtkBox::new(Orientation::Horizontal, 0);

    // Navigation sidebar
    let sidebar = GtkBox::new(Orientation::Vertical, 4);
    sidebar.set_width_request(250);
    sidebar.set_hexpand(false);
    sidebar.set_halign(gtk4::Align::Start);
    sidebar.add_css_class("sidebar");

    let brand_row = GtkBox::new(Orientation::Horizontal, 6);
    brand_row.set_hexpand(true);
    brand_row.set_halign(gtk4::Align::Fill);

    let brand_label = label("VANTA", "brand");
    brand_label.set_hexpand(true);
    brand_label.set_valign(gtk4::Align::Center);
    brand_row.append(&brand_label);

    let search_button = Button::from_icon_name("system-search-symbolic");
    search_button.set_tooltip_text(Some("Search settings"));
    search_button.add_css_class("search-trigger");
    search_button.set_valign(gtk4::Align::Center);
    brand_row.append(&search_button);

    sidebar.append(&brand_row);
    sidebar.append(&label("SYSTEM SETTINGS", "brand-subtitle"));

    let search_popover = Popover::new();
    search_popover.add_css_class("search-popover");
    search_popover.set_parent(&search_button);
    search_popover.set_has_arrow(true);

    let search_content = GtkBox::new(Orientation::Vertical, 8);
    search_content.add_css_class("search-content");
    search_content.set_margin_top(10);
    search_content.set_margin_bottom(10);
    search_content.set_margin_start(10);
    search_content.set_margin_end(10);
    search_content.set_size_request(390, 420);

    let search_entry = SearchEntry::new();
    search_entry.add_css_class("search-entry");
    search_entry.set_placeholder_text(Some("Search settings…"));
    search_entry.set_hexpand(true);
    search_content.append(&search_entry);

    let search_scroll = ScrolledWindow::new();
    search_scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    search_scroll.set_vexpand(true);

    let search_results = GtkBox::new(Orientation::Vertical, 3);
    search_results.add_css_class("search-results");
    search_results.set_hexpand(true);
    search_scroll.set_child(Some(&search_results));
    search_content.append(&search_scroll);

    search_popover.set_child(Some(&search_content));

    let search_popover_for_button = search_popover.clone();
    let search_entry_for_button = search_entry.clone();
    search_button.connect_clicked(move |_| {
        search_popover_for_button.popup();
        search_entry_for_button.grab_focus();
    });

    let stack = Stack::new();
    stack.set_transition_type(StackTransitionType::Crossfade);
    stack.set_transition_duration(150);
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    let overview_receiver = crate::overview::start_overview_monitor();
    let mut overview_labels: Vec<Label> = Vec::new();
    let workspace_page = workspace_page::make_workspace_page();
    let (display_page_widget, display_receiver, display_size_guard) =
        display_page::make_display_page(&workspace_page.widget);
    let system_page = system_page::make_system_page();

    let pages: [(&str, &str, &str, &[(&str, &str)]); 13] = [
        (
            "overview",
            "Overview",
            "Your system at a glance.",
            &[
                (
                    "Appearance",
                    "Personalize the look and feel of your desktop.",
                ),
                ("Display", "Manage your screens and display configuration."),
                (
                    "Network",
                    "View network connectivity and available interfaces.",
                ),
                (
                    "Mouse & Touchpad",
                    "Configure your mouse, touchpad and gestures.",
                ),
            ],
        ),
        (
            "appearance",
            "Appearance",
            "Personalize the Vanta desktop.",
            &[
                (
                    "Theme",
                    "Theme selection and appearance preferences will be implemented here.",
                ),
                (
                    "Accent colour",
                    "Choose the accent colour used throughout Vanta.",
                ),
                ("Icons", "Configure the original Vanta icon style."),
            ],
        ),
        (
            "display",
            "Display",
            "Manage your displays.",
            &[
                (
                    "Connected displays",
                    "Display detection and configuration will be connected to the compositor.",
                ),
                (
                    "Resolution and scaling",
                    "Display resolution, refresh rate and scaling controls.",
                ),
                (
                    "Window layout",
                    "Compositor layout settings will be connected through Vanta IPC.",
                ),
            ],
        ),
        (
            "network",
            "Network",
            "View your network connections.",
            &[
                (
                    "Network status",
                    "Live NetworkManager information will appear here.",
                ),
                (
                    "Network devices",
                    "Connected Ethernet and Wi-Fi interfaces.",
                ),
            ],
        ),
        (
            "bluetooth",
            "Bluetooth",
            "Manage Bluetooth devices.",
            &[
                (
                    "Bluetooth adapters",
                    "Adapter status and available device information.",
                ),
                ("Paired devices", "Paired and connected device information."),
            ],
        ),
        (
            "sound",
            "Sound",
            "Control audio output and input devices.",
            &[],
        ),
        (
            "notifications",
            "Notifications",
            "Manage notifications and alerts.",
            &[],
        ),
        (
            "power",
            "Power",
            "View power and battery information.",
            &[
                ("Battery", "Battery status and power information."),
                ("Power profiles", "Available system power profiles."),
            ],
        ),
        (
            "mouse-touchpad",
            "Mouse & Touchpad",
            "Configure mouse, touchpad and gestures.",
            &[],
        ),
        (
            "system",
            "System",
            "Hardware specifications and software information.",
            &[],
        ),
        (
            "language-region",
            "Language & Region",
            "Configure system language, regional formats and keyboard layout.",
            &[],
        ),
        (
            "wellbeing",
            "Wellbeing",
            "Manage screen time and healthy break routines.",
            &[],
        ),
        (
            "privacy-security",
            "Privacy & Security",
            "Manage privacy, device access and system security.",
            &[
                ("Screen Lock", "Configure automatic screen locking."),
                (
                    "Location Services",
                    "Manage access to location information.",
                ),
                (
                    "File History & Wastebasket",
                    "Manage file history and deleted files.",
                ),
                ("Diagnostics", "Review system diagnostics and reporting."),
                ("Cameras", "Manage camera devices and access."),
                ("Thunderbolt", "Manage Thunderbolt device security."),
                ("Device Security", "Review hardware and device security."),
            ],
        ),
    ];

    // Index pages, cards and individual settings areas, then aggregate
    // their searchable terms into one result per destination page.
    let mut search_items: Vec<(String, String, String, String)> = Vec::new();

    for (id, title, description, cards) in pages.iter() {
        let aliases = match *id {
            "overview" => "home dashboard status system overview",
            "appearance" => "personalization personalisation theme dark light mode accent colour color icons wallpaper",
            "display" => "screens monitor resolution scaling refresh rate brightness layout orientation",
            "network" => "wifi wi-fi wireless internet ethernet connection connectivity ip address",
            "bluetooth" => "wireless paired devices adapters headphones speakers",
            "sound" => "audio volume speakers microphone input output headphones mute",
            "notifications" => "alerts banners applications app notifications do not disturb",
            "power" => "battery energy charging saver power profiles performance",
            "mouse-touchpad" => "pointer cursor mouse speed touchpad gestures scrolling clicking",
            "system" => "hardware device information about operating system cpu processor memory ram storage graphics",
            "language-region" => "language locale regional formats region keyboard layout date time clock timezone time zone formats",
            "wellbeing" => "screen time breaks health focus usage routine",
            "privacy-security" => "privacy security permissions protection screen lock location camera webcam thunderbolt devices diagnostics history wastebasket files reporting hardware access",
            _ => "",
        };

        search_items.push((
            id.to_string(),
            title.to_string(),
            format!("Settings page · {description}"),
            format!("{title} {description} {aliases}").to_lowercase(),
        ));

        for (card_title, card_description) in *cards {
            search_items.push((
                id.to_string(),
                (*card_title).to_string(),
                format!("{title} · {card_description}"),
                format!("{card_title} {card_description} {title} {aliases}").to_lowercase(),
            ));
        }

        // Index individual settings areas and controls.
        let areas: &[(&str, &str, &str)] = match *id {
            "display" => &[
                (
                    "Displays",
                    "Connected screens and display configuration.",
                    "screen monitor external multiple",
                ),
                (
                    "Resolution & Scaling",
                    "Display resolution, scale and refresh rate.",
                    "resolution scaling refresh rate pixels",
                ),
                (
                    "Window Management",
                    "Tiling and compositor window layout.",
                    "windows tiling layout workspace compositor",
                ),
            ],
            "network" => &[
                (
                    "Wi-Fi",
                    "Enable or disable wireless networking.",
                    "wireless wlan radio",
                ),
                (
                    "Airplane Mode",
                    "Turn wireless connections off or on.",
                    "flight airplane wireless radio",
                ),
                (
                    "Wi-Fi Hotspot",
                    "Share your connection through a wireless hotspot.",
                    "sharing access point tethering ssid password",
                ),
                (
                    "Saved Wi-Fi Networks",
                    "View and manage saved wireless networks.",
                    "remembered known connections forget",
                ),
                (
                    "Hidden Wi-Fi Network",
                    "Connect to a network that does not broadcast its name.",
                    "hidden ssid manual connection",
                ),
                (
                    "Nearby Wi-Fi Networks",
                    "Scan for available wireless networks.",
                    "scan discover signal nearby",
                ),
                (
                    "Ethernet",
                    "View connected wired network interfaces.",
                    "wired lan cable network device",
                ),
            ],
            "bluetooth" => &[
                (
                    "Bluetooth Power",
                    "Turn Bluetooth on or off.",
                    "wireless radio enable disable",
                ),
                (
                    "Bluetooth Adapter",
                    "View Bluetooth adapter information.",
                    "hardware controller status",
                ),
                (
                    "Paired Devices",
                    "View paired and connected Bluetooth devices.",
                    "headphones speakers keyboard mouse accessories",
                ),
            ],
            "sound" => &[
                (
                    "Audio Output",
                    "Choose and inspect the default playback device.",
                    "speaker output playback device",
                ),
                (
                    "System Output Volume",
                    "Adjust the overall speaker volume.",
                    "volume loudness sound level",
                ),
                (
                    "Speaker Test",
                    "Test left, right and both speaker channels.",
                    "audio test left right channels",
                ),
                (
                    "Output Devices",
                    "Select a speaker and adjust its volume.",
                    "speakers headphones playback",
                ),
                (
                    "Microphone Input",
                    "View available recording and input devices.",
                    "mic microphone recording capture",
                ),
                (
                    "Microphone Gain",
                    "Adjust the selected microphone input level.",
                    "input sensitivity gain recording",
                ),
                (
                    "Live Input Level",
                    "Monitor the microphone signal level.",
                    "meter monitoring microphone audio",
                ),
                (
                    "Audio Recording",
                    "Record a sample from the selected microphone.",
                    "record recording capture sample",
                ),
                (
                    "Audio Playback Test",
                    "Play a recorded sample through a speaker.",
                    "play playback test sound",
                ),
            ],
            "notifications" => &[
                (
                    "Do Not Disturb",
                    "Temporarily hide notification banners.",
                    "quiet silence focus suppress alerts",
                ),
                (
                    "Lock Screen Notifications",
                    "Control notifications shown on the lock screen.",
                    "lock screen privacy alerts",
                ),
                (
                    "App Notifications",
                    "Manage notification permissions for applications.",
                    "applications apps per app permissions",
                ),
                (
                    "Notification Banners",
                    "Control pop-up notification banners.",
                    "popup alerts show banners",
                ),
                (
                    "Notification Sounds",
                    "Control notification sounds for individual apps.",
                    "audio sound alerts",
                ),
                (
                    "Notification Content",
                    "Control message details shown in notifications.",
                    "message preview privacy details",
                ),
            ],
            "power" => &[
                (
                    "Power Source",
                    "View the current power source.",
                    "ac adapter mains plugged charging",
                ),
                (
                    "Batteries",
                    "View battery status and information.",
                    "battery capacity percentage charge",
                ),
                (
                    "Power Profile",
                    "View available system power profiles.",
                    "balanced performance power saver energy",
                ),
                (
                    "Performance",
                    "View system performance and power status.",
                    "efficiency performance energy",
                ),
            ],
            "mouse-touchpad" => &[
                (
                    "Mouse",
                    "Configure mouse behavior and buttons.",
                    "pointer peripheral external mouse",
                ),
                (
                    "Pointer Speed",
                    "Adjust pointer movement speed.",
                    "cursor sensitivity slow fast",
                ),
                (
                    "Mouse Acceleration",
                    "Configure mouse acceleration.",
                    "pointer speed adaptive flat",
                ),
                (
                    "Primary Button",
                    "Choose left-handed or right-handed button order.",
                    "left right handed clicking",
                ),
                (
                    "Natural Scrolling",
                    "Configure natural scrolling behavior.",
                    "reverse direction scroll",
                ),
                (
                    "Touchpad",
                    "Enable or disable the touchpad.",
                    "trackpad laptop gestures",
                ),
                (
                    "Disable While Typing",
                    "Prevent accidental touchpad input while typing.",
                    "keyboard typing palm rejection",
                ),
                (
                    "Disable While a Mouse Is Connected",
                    "Control touchpad behavior when an external mouse is connected.",
                    "external usb mouse",
                ),
                (
                    "Secondary Click",
                    "Choose the touchpad secondary-click gesture.",
                    "right click two finger corner",
                ),
                (
                    "Tap to Click",
                    "Use touchpad taps as clicks.",
                    "tap tapping touch",
                ),
                (
                    "Scroll Method",
                    "Choose two-finger or edge scrolling.",
                    "two finger edge scroll",
                ),
                (
                    "Pointing Stick",
                    "Configure pointing-stick speed and acceleration.",
                    "trackpoint nub pointer",
                ),
            ],
            "system" => &[
                (
                    "Hardware Information",
                    "View information about system hardware.",
                    "cpu processor memory ram storage graphics gpu device",
                ),
                (
                    "Software Information",
                    "View operating system and software details.",
                    "os version kernel distribution release",
                ),
                (
                    "System Details",
                    "Open detailed hardware and software information.",
                    "about specifications report copy",
                ),
            ],
            "language-region" => &[
                (
                    "System Language",
                    "Choose the language used by system applications.",
                    "locale translation interface language",
                ),
                (
                    "Regional Formats",
                    "Configure date, time, number and currency formats.",
                    "region country locale currency decimal",
                ),
                (
                    "Keyboard Layout",
                    "Choose the keyboard layout used for typing.",
                    "keyboard input xkb typing keys",
                ),
                (
                    "Date & Time",
                    "Open date and time preferences.",
                    "clock calendar time date",
                ),
                (
                    "Automatic Date & Time",
                    "Synchronize the system clock automatically.",
                    "ntp network time synchronization",
                ),
                (
                    "Time Zone",
                    "Choose the system time zone.",
                    "timezone utc location clock",
                ),
                (
                    "Clock Format",
                    "Choose a 12-hour or 24-hour clock.",
                    "time display am pm",
                ),
                (
                    "Calendar Display",
                    "Configure date, weekday, seconds and week-number display.",
                    "calendar weekday seconds week numbers top bar",
                ),
            ],
            "wellbeing" => &[
                (
                    "Daily Screen-Time Limit",
                    "Set a daily usage target and warning.",
                    "screen time usage hours limit",
                ),
                (
                    "Screen-Time Warning",
                    "Choose when to receive a usage warning.",
                    "notification reminder minutes",
                ),
                (
                    "Grayscale at Limit",
                    "Enable grayscale when the daily limit is reached.",
                    "monochrome black white display",
                ),
                (
                    "Eyesight Breaks",
                    "Schedule regular breaks to rest your eyes.",
                    "eye rest vision interval duration",
                ),
                (
                    "Movement Breaks",
                    "Schedule regular movement breaks.",
                    "exercise stretch activity interval duration",
                ),
            ],
            "privacy-security" => &[
                (
                    "Screen Lock",
                    "Configure automatic screen locking and lock-screen protection.",
                    "lock password authentication idle timeout security",
                ),
                (
                    "Location Services",
                    "Manage applications and services that access location information.",
                    "gps geolocation location permissions tracking",
                ),
                (
                    "File History & Wastebasket",
                    "Manage file history, retention and deleted files.",
                    "backup trash recycle bin deleted files restore retention",
                ),
                (
                    "Diagnostics",
                    "Review diagnostic information and system reporting preferences.",
                    "telemetry reports crash logs error reporting",
                ),
                (
                    "Cameras",
                    "Manage connected cameras and camera access.",
                    "webcam video camera permissions devices",
                ),
                (
                    "Thunderbolt",
                    "Manage Thunderbolt peripherals and device authorization.",
                    "usb-c thunderbolt external peripherals authorization",
                ),
                (
                    "Device Security",
                    "Review hardware security and device protection.",
                    "hardware secure boot firmware tpm protection",
                ),
            ],
            _ => &[],
        };

        for (area_title, area_description, area_keywords) in areas {
            search_items.push((
                id.to_string(),
                (*area_title).to_string(),
                format!("{title} · {area_description}"),
                format!("{area_title} {area_description} {title} {aliases} {area_keywords}")
                    .to_lowercase(),
            ));
        }
    }

    // Keep one honest, page-level destination while retaining all indexed
    // aliases, card names and settings-area keywords for search matching.
    let mut page_search_items: Vec<(String, String, String, String)> = Vec::new();

    for (page_id, title, detail, searchable_text) in search_items {
        if let Some(existing) = page_search_items.iter_mut().find(|item| item.0 == page_id) {
            existing.3.push(' ');
            existing.3.push_str(&searchable_text);
        } else {
            page_search_items.push((page_id, title, detail, searchable_text));
        }
    }

    let search_items = page_search_items;

    let mut navigation_buttons: Vec<Button> = Vec::new();
    let mut navigation_page_ids: Vec<String> = Vec::new();
    let mut sound_page_commands = None;

    for (id, title, description, cards) in pages {
        let page = if id == "mouse-touchpad" {
            mouse_touchpad_page::make_mouse_touchpad_page()
        } else if id == "notifications" {
            notifications_page::make_notifications_page()
        } else if id == "wellbeing" {
            wellbeing_page::make_wellbeing_page()
        } else if id == "privacy-security" {
            privacy_security_page::make_privacy_security_page()
        } else if id == "overview" {
            let (page, labels) = make_overview_page();
            overview_labels = labels;
            page
        } else if id == "appearance" {
            make_appearance_page(provider.clone())
        } else if id == "display" {
            display_page_widget.clone()
        } else if id == "system" {
            system_page.widget.clone()
        } else if id == "sound" {
            let (page, commands) = sound_page::make_sound_page();
            sound_page_commands = Some(commands);
            page
        } else if id == "power" {
            power_page::make_power_page()
        } else if id == "bluetooth" {
            bluetooth_page::make_bluetooth_page()
        } else if id == "network" {
            network_page::make_network_page()
        } else if id == "language-region" {
            language_region_page::make_language_region_page()
        } else {
            make_page(title, description, cards)
        };

        let page_content = GtkBox::new(Orientation::Vertical, 0);
        page_content.set_hexpand(true);
        page_content.set_vexpand(true);

        if id != "overview" {
            let back = Button::with_label("‹  Settings");
            back.set_halign(gtk4::Align::Start);
            back.add_css_class("page-back-button");
            back.set_margin_top(10);
            back.set_margin_start(16);
            back.set_margin_bottom(6);

            let stack_for_back = stack.clone();
            let buttons_for_back = navigation_buttons.clone();
            let page_ids_for_back = navigation_page_ids.clone();

            back.connect_clicked(move |_| {
                stack_for_back.set_visible_child_name("overview");

                for (index, nav_button) in buttons_for_back.iter().enumerate() {
                    nav_button.remove_css_class("selected");

                    if page_ids_for_back.get(index).map(String::as_str) == Some("overview") {
                        nav_button.add_css_class("selected");
                    }
                }
            });

            page_content.append(&back);
        }

        page_content.append(&page);

        let page_scroll = ScrolledWindow::new();
        page_scroll.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Automatic);
        page_scroll.set_hexpand(true);
        page_scroll.set_vexpand(true);
        page_scroll.set_child(Some(&page_content));
        stack.add_named(&page_scroll, Some(id));

        let button = Button::with_label(title);
        button.set_halign(gtk4::Align::Fill);
        button.add_css_class("nav-button");
        if id == "overview" {
            button.add_css_class("selected");
        }

        let stack_for_button = stack.clone();
        let id_for_button = id.to_string();
        button.connect_clicked(move |_| {
            stack_for_button.set_visible_child_name(&id_for_button);
        });

        navigation_buttons.push(button.clone());
        navigation_page_ids.push(id.to_string());
        sidebar.append(&button);
    }

    // Filter every indexed destination as the user types.
    // Matching is substring-based and deliberately has no result limit.
    let search_items_for_filter = search_items.clone();
    let search_results_for_filter = search_results.clone();
    let stack_for_search = stack.clone();
    let navigation_buttons_for_search = navigation_buttons.clone();
    let navigation_page_ids_for_search = navigation_page_ids.clone();
    let popover_for_search = search_popover.clone();

    search_entry.connect_search_changed(move |entry| {
        while let Some(child) = search_results_for_filter.first_child() {
            search_results_for_filter.remove(&child);
        }

        let query = entry.text().trim().to_lowercase();

        if query.is_empty() {
            search_results_for_filter.append(&label(
                "Type to discover settings across Vanta.",
                "card-description",
            ));
            return;
        }

        let terms: Vec<&str> = query.split_whitespace().collect();
        let mut match_count = 0usize;

        for (page_id, title, detail, searchable_text) in &search_items_for_filter {
            if !terms.iter().all(|term| searchable_text.contains(term)) {
                continue;
            }

            match_count += 1;

            let result_button = Button::new();
            result_button.set_hexpand(true);
            result_button.set_halign(gtk4::Align::Fill);
            result_button.add_css_class("search-result");

            let result_content = GtkBox::new(Orientation::Vertical, 2);
            result_content.set_margin_top(5);
            result_content.set_margin_bottom(5);
            result_content.set_margin_start(7);
            result_content.set_margin_end(7);

            result_content.append(&label(title, "card-title"));
            result_content.append(&label(detail, "card-description"));
            result_button.set_child(Some(&result_content));

            let destination = page_id.clone();
            let stack_for_result = stack_for_search.clone();
            let buttons_for_result = navigation_buttons_for_search.clone();
            let page_ids_for_result = navigation_page_ids_for_search.clone();
            let popover_for_result = popover_for_search.clone();

            result_button.connect_clicked(move |_| {
                stack_for_result.set_visible_child_name(&destination);

                for (index, button) in buttons_for_result.iter().enumerate() {
                    button.remove_css_class("selected");

                    if page_ids_for_result.get(index) == Some(&destination) {
                        button.add_css_class("selected");
                    }
                }

                popover_for_result.popdown();
            });

            search_results_for_filter.append(&result_button);
        }

        if match_count == 0 {
            search_results_for_filter
                .append(&label("No matching settings found.", "card-description"));
        }
    });

    // Subscribe to audio updates only while the Sound page is visible.
    if let Some(commands) = sound_page_commands {
        let commands_for_notify = commands.clone();

        stack.connect_visible_child_notify(move |stack| {
            let visible = stack.visible_child_name().as_deref() == Some("sound");
            let _ = commands_for_notify.send(sound_page::SoundPageCommand::SetVisible(visible));
        });

        // Apply the current page state immediately; the notification only
        // handles changes that happen after this connection.
        let visible = stack.visible_child_name().as_deref() == Some("sound");
        let _ = commands.send(sound_page::SoundPageCommand::SetVisible(visible));
    }

    // Keep the selected navigation item visually distinct.
    for button in &navigation_buttons {
        let current = button.clone();
        let buttons = navigation_buttons.clone();
        let stack_for_button = stack.clone();

        current.clone().connect_clicked(move |_| {
            for item in &buttons {
                item.remove_css_class("selected");
            }
            current.add_css_class("selected");
            let _ = stack_for_button.visible_child_name();
        });
    }

    let main_area = GtkBox::new(Orientation::Vertical, 0);
    main_area.set_hexpand(true);
    main_area.set_vexpand(true);
    main_area.add_css_class("main-area");

    stack.set_hexpand(true);
    stack.set_vexpand(true);
    main_area.append(&stack);

    root.append(&sidebar);
    root.append(&main_area);
    window.set_child(Some(&root));

    gtk4::glib::timeout_add_local(Duration::from_millis(250), move || {
        workspace_page.poll();
        system_page.poll();

        while let Ok(message) = display_receiver.try_recv() {
            match message {
                Ok(text) => display_page::update_display_page(
                    &display_page_widget,
                    &text,
                    &display_size_guard,
                ),
                Err(error) => display_page::update_display_page(
                    &display_page_widget,
                    &format!("Unable to read display information: {error}"),
                    &display_size_guard,
                ),
            }
        }

        let mut latest = None;

        while let Ok(data) = overview_receiver.try_recv() {
            latest = Some(data);
        }

        if let Some(data) = latest {
            overview_labels[0].set_text(&data.network);
            overview_labels[1].set_text(&data.bluetooth);
            overview_labels[2].set_text(&data.power);
            overview_labels[3].set_text(&data.storage);
        }

        gtk4::glib::ControlFlow::Continue
    });

    window.present();
}

fn main() {
    let application = Application::builder()
        .application_id("org.vanta.Settings")
        .build();

    application.connect_activate(build_ui);
    application.run();
}
