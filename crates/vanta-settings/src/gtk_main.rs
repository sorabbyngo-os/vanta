mod network_page;
mod overview;
mod power_page;
mod sound_page;

use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{
    Application, ApplicationWindow, Box as GtkBox, Button, CssProvider, FlowBox, Image, Label,
    Orientation, Scale, ScrolledWindow, Stack, StackTransitionType, ToggleButton,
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

    let theme = Rc::new(Cell::new(0u32));
    let accent = Rc::new(Cell::new(0u32));
    let glass = Rc::new(Cell::new(0.13f64));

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

        button.set_active(index == 0);

        let provider_for_style = provider.clone();
        let accent_for_style = accent.clone();
        let glass_for_style = glass.clone();
        let theme_for_style = theme.clone();

        button.connect_toggled(move |button| {
            if !button.is_active() {
                return;
            }

            let selected = index as u32;
            theme_for_style.set(selected);
            apply_appearance_css(
                &provider_for_style,
                selected,
                accent_for_style.get(),
                glass_for_style.get(),
            );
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

        button.set_active(index == 0);

        let provider_for_accent = provider.clone();
        let theme_for_accent = theme.clone();
        let glass_for_accent = glass.clone();
        let accent_for_accent = accent.clone();

        button.connect_toggled(move |button| {
            if !button.is_active() {
                return;
            }

            let selected = index as u32;
            accent_for_accent.set(selected);
            apply_appearance_css(
                &provider_for_accent,
                theme_for_accent.get(),
                selected,
                glass_for_accent.get(),
            );
        });

        accent_choices.insert(&button, -1);
    }

    accent_section.append(&accent_choices);
    page.append(&accent_section);

    let glass_section = GtkBox::new(Orientation::Vertical, 8);
    glass_section.set_hexpand(true);
    glass_section.set_halign(gtk4::Align::Fill);

    let glass_scale = Scale::with_range(Orientation::Horizontal, 0.0, 0.35, 0.01);
    glass_scale.set_value(0.13);
    glass_scale.set_draw_value(false);
    glass_scale.set_hexpand(true);
    glass_scale.set_halign(gtk4::Align::Fill);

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

    let pages: [(&str, &str, &str, &[(&str, &str)]); 9] = [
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
            "sound",
            "Sound",
            "Control audio output and input devices.",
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
    let mut sound_page_commands = None;

    for (id, title, description, cards) in pages {
        let page = if id == "overview" {
            let (page, labels) = make_overview_page();
            overview_labels = labels;
            page
        } else if id == "appearance" {
            make_appearance_page(provider.clone())
        } else if id == "sound" {
            let (page, commands) = sound_page::make_sound_page();
            sound_page_commands = Some(commands);
            page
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

    // Subscribe to audio updates only while the Sound page is visible.
    if let Some(commands) = sound_page_commands {
        stack.connect_visible_child_notify(move |stack| {
            let visible = stack.visible_child_name().as_deref() == Some("sound");
            let _ = commands.send(sound_page::SoundPageCommand::SetVisible(visible));
        });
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
    content_container.set_halign(gtk4::Align::Fill);
    content_container.set_hexpand(true);
    content_container.set_vexpand(true);
    content_container.append(&scroll);

    scroll.set_max_content_width(-1);
    scroll.set_propagate_natural_width(false);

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
