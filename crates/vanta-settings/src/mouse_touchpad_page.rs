use gtk4::gio::Settings;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, DropDown, Label, Orientation, Scale, Stack, StackSwitcher, Switch,
};

fn section(page: &GtkBox, title: &str) -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, 12);
    card.add_css_class("settings-card");
    card.set_margin_bottom(12);

    let heading = Label::new(Some(title));
    heading.set_xalign(0.0);
    heading.add_css_class("section-title");
    card.append(&heading);

    page.append(&card);
    card
}

fn row(card: &GtkBox, title: &str, subtitle: Option<&str>) -> (GtkBox, Label) {
    let line = GtkBox::new(Orientation::Vertical, 4);
    let heading = Label::new(Some(title));
    heading.set_xalign(0.0);
    heading.set_hexpand(true);

    line.append(&heading);

    if let Some(text) = subtitle {
        let detail = Label::new(Some(text));
        detail.set_xalign(0.0);
        detail.set_wrap(true);
        detail.add_css_class("page-description");
        line.append(&detail);
    }

    let container = GtkBox::new(Orientation::Horizontal, 12);
    container.set_hexpand(true);
    container.append(&line);
    card.append(&container);
    (container, heading)
}

fn switch_row(
    card: &GtkBox,
    settings: &Settings,
    title: &str,
    subtitle: Option<&str>,
    key: &'static str,
) {
    let (line, _) = row(card, title, subtitle);
    let toggle = Switch::new();
    toggle.set_valign(Align::Center);
    toggle.set_active(settings.boolean(key));

    let settings = settings.clone();
    toggle.connect_active_notify(move |widget| {
        let _ = settings.set_boolean(key, widget.is_active());
    });

    line.append(&toggle);
}

fn speed_row(card: &GtkBox, settings: &Settings, title: &str, key: &'static str) {
    let (line, _) = row(card, title, None);
    let scale = Scale::with_range(Orientation::Horizontal, -1.0, 1.0, 0.1);
    scale.set_value(settings.double(key));
    scale.set_draw_value(false);
    scale.set_hexpand(true);
    scale.set_size_request(180, -1);
    scale.set_digits(1);
    scale.add_mark(-1.0, gtk4::PositionType::Bottom, Some("Slow"));
    scale.add_mark(0.0, gtk4::PositionType::Bottom, None);
    scale.add_mark(1.0, gtk4::PositionType::Bottom, Some("Fast"));

    let settings = settings.clone();
    scale.connect_value_changed(move |widget| {
        let _ = settings.set_double(key, widget.value());
    });

    line.append(&scale);
}

fn dropdown_row(
    card: &GtkBox,
    settings: &Settings,
    title: &str,
    key: &'static str,
    choices: &[(&str, &str)],
) {
    let (line, _) = row(card, title, None);
    let dropdown =
        DropDown::from_strings(&choices.iter().map(|(name, _)| *name).collect::<Vec<_>>());

    let current = settings.string(key);
    let selected = choices
        .iter()
        .position(|(_, value)| *value == current.as_str())
        .unwrap_or(0);
    dropdown.set_selected(selected as u32);

    let values: Vec<String> = choices
        .iter()
        .map(|(_, value)| (*value).to_string())
        .collect();
    let settings = settings.clone();
    dropdown.connect_selected_notify(move |widget| {
        if let Some(value) = values.get(widget.selected() as usize) {
            let _ = settings.set_string(key, value);
        }
    });

    line.append(&dropdown);
}

fn scroll_method_row(card: &GtkBox, settings: &Settings) {
    let (line, _) = row(card, "Scroll Method", None);
    let choices = DropDown::from_strings(&["Two Finger", "Edge"]);
    choices.set_selected(if settings.boolean("two-finger-scrolling-enabled") {
        0
    } else {
        1
    });

    let settings = settings.clone();
    choices.connect_selected_notify(move |widget| {
        let two_finger = widget.selected() == 0;
        let _ = settings.set_boolean("two-finger-scrolling-enabled", two_finger);
        let _ = settings.set_boolean("edge-scrolling-enabled", !two_finger);
    });
    line.append(&choices);
}

fn acceleration_row(card: &GtkBox, settings: &Settings, title: &str) {
    let (line, _) = row(
        card,
        title,
        Some("Recommended for most users and applications"),
    );
    let toggle = Switch::new();
    toggle.set_valign(Align::Center);
    toggle.set_active(settings.string("accel-profile") != "flat");

    let settings = settings.clone();
    toggle.connect_active_notify(move |widget| {
        let value = if widget.is_active() {
            "default"
        } else {
            "flat"
        };
        let _ = settings.set_string("accel-profile", value);
    });

    line.append(&toggle);
}

fn primary_button_row(card: &GtkBox, settings: &Settings) {
    let (line, _) = row(
        card,
        "Primary Button",
        Some("Order of physical buttons on mice and touchpads"),
    );
    let dropdown = DropDown::from_strings(&["Left", "Right"]);
    dropdown.set_selected(u32::from(settings.boolean("left-handed")));

    let settings = settings.clone();
    dropdown.connect_selected_notify(move |widget| {
        let _ = settings.set_boolean("left-handed", widget.selected() == 1);
    });

    line.append(&dropdown);
}

fn touchpad_enabled_row(card: &GtkBox, settings: &Settings) -> Switch {
    let (line, _) = row(card, "Touchpad", None);
    let toggle = Switch::new();
    toggle.set_valign(Align::Center);
    toggle.set_active(settings.string("send-events") != "disabled");

    let settings = settings.clone();
    toggle.connect_active_notify(move |widget| {
        let value = if widget.is_active() {
            "enabled"
        } else {
            "disabled"
        };
        let _ = settings.set_string("send-events", value);
    });

    line.append(&toggle);
    toggle
}

fn external_mouse_row(card: &GtkBox, settings: &Settings) {
    let (line, _) = row(card, "Disable While a Mouse Is Connected", None);
    let toggle = Switch::new();
    toggle.set_valign(Align::Center);
    toggle.set_active(settings.string("send-events") == "disabled-on-external-mouse");

    let settings = settings.clone();
    toggle.connect_active_notify(move |widget| {
        let value = if widget.is_active() {
            "disabled-on-external-mouse"
        } else {
            "enabled"
        };
        let _ = settings.set_string("send-events", value);
    });

    line.append(&toggle);
}

fn test_button(card: &GtkBox) {
    let button = Button::with_label("Test Settings");
    button.set_halign(Align::End);
    button.connect_clicked(|_| {
        let window = gtk4::Window::builder()
            .title("Test Mouse & Touchpad")
            .default_width(520)
            .default_height(420)
            .modal(true)
            .build();

        let content = GtkBox::new(Orientation::Vertical, 18);
        content.set_margin_top(24);
        content.set_margin_bottom(24);
        content.set_margin_start(24);
        content.set_margin_end(24);

        let click = Button::with_label("Click Here");
        click.set_size_request(220, 180);
        click.add_css_class("suggested-action");

        let status = Label::new(Some("Test primary, secondary and double-click."));
        let status_for_click = status.clone();
        click.connect_clicked(move |_| {
            status_for_click.set_text("Click detected.");
        });

        let scrolling = Label::new(Some(
            "Scrolling test\n\n\
             Use your mouse wheel or touchpad to scroll this area.\n\n\
             Vanta Settings\n\n\
             Move naturally and check the scrolling direction.\n\n\
             Vanta Settings\n\n\
             Move naturally and check the scrolling direction.\n\n\
             Vanta Settings\n\n\
             Move naturally and check the scrolling direction.",
        ));
        scrolling.set_wrap(true);
        let scroll = gtk4::ScrolledWindow::new();
        scroll.set_vexpand(true);
        scroll.set_child(Some(&scrolling));

        content.append(&click);
        content.append(&status);
        content.append(&scroll);
        window.set_child(Some(&content));
        window.present();
    });
    card.append(&button);
}

fn make_mouse_page(mouse: &Settings) -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 12);
    page.set_margin_top(16);
    page.set_margin_bottom(20);
    page.set_margin_start(20);
    page.set_margin_end(20);

    let general = section(&page, "General");
    primary_button_row(&general, mouse);

    let controls = section(&page, "Mouse");
    speed_row(&controls, mouse, "Pointer Speed", "speed");
    acceleration_row(&controls, mouse, "Mouse Acceleration");
    switch_row(
        &controls,
        mouse,
        "Natural Scrolling",
        Some("Scrolling moves the content"),
        "natural-scroll",
    );

    let test = section(&page, " ");
    test_button(&test);
    page
}

fn make_touchpad_page(touchpad: &Settings) -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 12);
    page.set_margin_top(16);
    page.set_margin_bottom(20);
    page.set_margin_start(20);
    page.set_margin_end(20);

    let enabled = section(&page, " ");
    let toggle = touchpad_enabled_row(&enabled, touchpad);

    let general = section(&page, "General");
    switch_row(
        &general,
        touchpad,
        "Disable While Typing",
        None,
        "disable-while-typing",
    );
    external_mouse_row(&general, touchpad);
    speed_row(&general, touchpad, "Pointer Speed", "speed");

    let clicking = section(&page, "Clicking");
    dropdown_row(
        &clicking,
        touchpad,
        "Secondary Click",
        "click-method",
        &[("Two Finger Push", "fingers"), ("Corner Push", "areas")],
    );
    switch_row(&clicking, touchpad, "Tap to Click", None, "tap-to-click");

    let scrolling = section(&page, "Scrolling");
    scroll_method_row(&scrolling, touchpad);
    switch_row(
        &scrolling,
        touchpad,
        "Natural Scrolling",
        None,
        "natural-scroll",
    );

    let test = section(&page, " ");
    test_button(&test);

    for child in [
        general.clone(),
        clicking.clone(),
        scrolling.clone(),
        test.clone(),
    ] {
        child.set_sensitive(toggle.is_active());
    }
    toggle.connect_active_notify(move |widget| {
        for child in [&general, &clicking, &scrolling, &test] {
            child.set_sensitive(widget.is_active());
        }
    });

    page
}

fn make_pointingstick_page(pointingstick: &Settings) -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 12);
    page.set_margin_top(16);
    page.set_margin_bottom(20);
    page.set_margin_start(20);
    page.set_margin_end(20);

    let controls = section(&page, "Pointing Stick");
    speed_row(&controls, pointingstick, "Pointer Speed", "speed");
    acceleration_row(&controls, pointingstick, "Pointing Stick Acceleration");

    let test = section(&page, " ");
    test_button(&test);
    page
}

pub fn make_mouse_touchpad_page() -> GtkBox {
    let mouse = Settings::new("org.gnome.desktop.peripherals.mouse");
    let touchpad = Settings::new("org.gnome.desktop.peripherals.touchpad");
    let pointingstick = Settings::new("org.gnome.desktop.peripherals.pointingstick");

    let page = GtkBox::new(Orientation::Vertical, 8);
    page.set_margin_top(12);
    page.set_margin_bottom(20);
    page.set_margin_start(20);
    page.set_margin_end(20);

    let title = Label::new(Some("Mouse & Touchpad"));
    title.set_xalign(0.0);
    title.add_css_class("page-title");
    page.append(&title);

    let stack = Stack::new();
    stack.set_transition_type(gtk4::StackTransitionType::SlideLeftRight);
    stack.set_transition_duration(180);
    stack.set_vexpand(true);

    stack.add_titled(&make_mouse_page(&mouse), Some("mouse"), "Mouse");
    stack.add_titled(&make_touchpad_page(&touchpad), Some("touchpad"), "Touchpad");
    stack.add_titled(
        &make_pointingstick_page(&pointingstick),
        Some("pointingstick"),
        "Pointing Stick",
    );

    let switcher = StackSwitcher::new();
    switcher.set_stack(Some(&stack));
    switcher.set_halign(Align::Center);

    page.append(&switcher);
    page.append(&stack);
    page
}
