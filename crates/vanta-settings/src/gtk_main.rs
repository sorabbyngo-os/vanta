mod network_page;
mod overview;
mod power_page;

use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{
    Application, ApplicationWindow, Box as GtkBox, Button, CssProvider, DropDown, Frame, Label,
    Orientation, Scale, ScrolledWindow, Stack, StackTransitionType,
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
    padding: 22px;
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
"#;

fn label(text: &str, class: &str) -> Label {
    let widget = Label::new(Some(text));
    widget.set_xalign(0.0);
    widget.set_wrap(true);
    widget.add_css_class(class);
    widget
}

fn make_card(title: &str, description: &str) -> Frame {
    let content = GtkBox::new(Orientation::Vertical, 8);
    content.append(&label(title, "card-title"));
    content.append(&label(description, "card-description"));

    let frame = Frame::new(None);
    frame.set_child(Some(&content));
    frame.add_css_class("settings-card");
    frame
}

fn make_overview_page() -> (GtkBox, Vec<Label>) {
    let page = GtkBox::new(Orientation::Vertical, 10);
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
        let content = GtkBox::new(Orientation::Vertical, 8);
        content.append(&label(title, "card-title"));

        let status = label("Loading system information…", "card-description");
        status.set_selectable(true);
        content.append(&status);
        status_labels.push(status);

        let frame = Frame::new(None);
        frame.set_child(Some(&content));
        frame.add_css_class("settings-card");
        page.append(&frame);
    }

    (page, status_labels)
}

fn make_page(title: &str, description: &str, cards: &[(&str, &str)]) -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 10);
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
    let row = GtkBox::new(Orientation::Horizontal, 14);
    row.set_valign(gtk4::Align::Center);

    let text = GtkBox::new(Orientation::Vertical, 3);
    text.set_hexpand(true);
    text.append(&label(title, "card-title"));
    text.append(&label(description, "card-description"));

    row.append(&text);
    row.append(control);
    row
}

fn apply_appearance_css(provider: &CssProvider, theme: u32, accent: u32, glass: f64) {
    let accents = ["#65b5ff", "#b69aff", "#69d6a1", "#ffc477"];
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

fn make_appearance_page(provider: CssProvider) -> GtkBox {
    use std::cell::Cell;
    use std::rc::Rc;

    let page = GtkBox::new(Orientation::Vertical, 18);
    page.set_margin_top(8);
    page.set_margin_bottom(24);
    page.set_margin_start(8);
    page.set_margin_end(24);

    page.append(&label("Appearance", "page-title"));
    page.append(&label(
        "Shape the visual identity of your Vanta desktop.",
        "page-description",
    ));

    let theme = Rc::new(Cell::new(0u32));
    let accent = Rc::new(Cell::new(0u32));
    let glass = Rc::new(Cell::new(0.13f64));

    let group = GtkBox::new(Orientation::Vertical, 20);
    group.set_margin_top(4);
    group.set_margin_bottom(4);
    group.set_margin_start(4);
    group.set_margin_end(4);

    let theme_dropdown = DropDown::from_strings(&["Dark", "Light"]);
    theme_dropdown.set_selected(0);
    theme_dropdown.set_size_request(190, -1);

    let provider_for_theme = provider.clone();
    let accent_for_theme = accent.clone();
    let glass_for_theme = glass.clone();
    let theme_for_theme = theme.clone();

    theme_dropdown.connect_selected_notify(move |dropdown| {
        let selected = dropdown.selected();
        theme_for_theme.set(selected);
        apply_appearance_css(
            &provider_for_theme,
            selected,
            accent_for_theme.get(),
            glass_for_theme.get(),
        );
    });

    group.append(&make_setting_row(
        "Colour theme",
        "Choose the overall appearance of Vanta.",
        &theme_dropdown,
    ));

    let accent_dropdown = DropDown::from_strings(&["Azure", "Violet", "Emerald", "Amber"]);
    accent_dropdown.set_selected(0);
    accent_dropdown.set_size_request(190, -1);

    let provider_for_accent = provider.clone();
    let theme_for_accent = theme.clone();
    let glass_for_accent = glass.clone();
    let accent_for_accent = accent.clone();

    accent_dropdown.connect_selected_notify(move |dropdown| {
        let selected = dropdown.selected();
        accent_for_accent.set(selected);
        apply_appearance_css(
            &provider_for_accent,
            theme_for_accent.get(),
            selected,
            glass_for_accent.get(),
        );
    });

    group.append(&make_setting_row(
        "Accent colour",
        "Choose the highlight colour used by Vanta controls.",
        &accent_dropdown,
    ));

    let glass_scale = Scale::with_range(Orientation::Horizontal, 0.0, 0.35, 0.01);
    glass_scale.set_value(0.13);
    glass_scale.set_draw_value(false);
    glass_scale.set_size_request(190, -1);
    glass_scale.set_hexpand(false);

    let provider_for_glass = provider.clone();
    let theme_for_glass = theme.clone();
    let accent_for_glass = accent.clone();
    let glass_for_glass = glass.clone();

    glass_scale.connect_value_changed(move |scale| {
        let value = scale.value();
        glass_for_glass.set(value);
        apply_appearance_css(
            &provider_for_glass,
            theme_for_glass.get(),
            accent_for_glass.get(),
            value,
        );
    });

    group.append(&make_setting_row(
        "Glass intensity",
        "Adjust the translucency of Vanta's surfaces.",
        &glass_scale,
    ));

    let frame = Frame::new(None);
    frame.set_child(Some(&group));
    frame.add_css_class("settings-card");
    page.append(&frame);

    let preview = GtkBox::new(Orientation::Vertical, 8);
    preview.append(&label("Live preview", "card-title"));
    preview.append(&label(
        "Your theme, accent colour and glass intensity are applied immediately.",
        "card-description",
    ));

    let preview_frame = Frame::new(None);
    preview_frame.set_child(Some(&preview));
    preview_frame.add_css_class("settings-card");
    page.append(&preview_frame);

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
    sidebar.set_width_request(245);
    sidebar.add_css_class("sidebar");

    sidebar.append(&label("VANTA", "brand"));
    sidebar.append(&label("SYSTEM SETTINGS", "brand-subtitle"));

    let stack = Stack::new();
    stack.set_transition_type(StackTransitionType::Crossfade);
    stack.set_transition_duration(150);
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    let overview_receiver = crate::overview::start_overview_monitor();
    let mut overview_labels: Vec<Label> = Vec::new();

    let pages: [(&str, &str, &str, &[(&str, &str)]); 8] = [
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
                ("Devices", "Explore connected system devices and storage."),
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
            ],
        ),
        (
            "desktop",
            "Windows & Desktop",
            "Configure your desktop experience.",
            &[
                (
                    "Window layout",
                    "Compositor layout settings will be connected through Vanta IPC.",
                ),
                ("Workspaces", "Workspace behaviour and desktop preferences."),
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
            "power",
            "Power",
            "View power and battery information.",
            &[
                ("Battery", "Battery status and power information."),
                ("Power profiles", "Available system power profiles."),
            ],
        ),
        (
            "devices",
            "Devices",
            "Inspect connected hardware and storage.",
            &[
                ("Storage", "Drives, partitions and mounted filesystems."),
                ("Hardware", "Connected hardware and device information."),
            ],
        ),
    ];

    let mut navigation_buttons: Vec<Button> = Vec::new();

    for (id, title, description, cards) in pages {
        let page = if id == "overview" {
            let (page, labels) = make_overview_page();
            overview_labels = labels;
            page
        } else if id == "appearance" {
            make_appearance_page(provider.clone())
        } else if id == "power" {
            power_page::make_power_page()
        } else if id == "network" {
            network_page::make_network_page()
        } else {
            make_page(title, description, cards)
        };

        stack.add_named(&page, Some(id));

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
        sidebar.append(&button);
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

    let scroll = ScrolledWindow::new();
    scroll.set_hexpand(true);
    scroll.set_vexpand(true);
    scroll.set_halign(gtk4::Align::Fill);
    scroll.set_valign(gtk4::Align::Fill);
    scroll.set_child(Some(&stack));

    let content_container = GtkBox::new(Orientation::Horizontal, 0);
    content_container.set_halign(gtk4::Align::Center);
    content_container.set_hexpand(true);
    content_container.set_vexpand(true);
    content_container.append(&scroll);

    scroll.set_max_content_width(760);
    scroll.set_propagate_natural_width(true);

    main_area.append(&content_container);

    root.append(&sidebar);
    root.append(&main_area);
    window.set_child(Some(&root));

    gtk4::glib::timeout_add_local(Duration::from_millis(250), move || {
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
