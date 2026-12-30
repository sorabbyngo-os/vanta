use gtk4::gio::{DesktopAppInfo, Settings};
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, Image, Label, ListBox, ListBoxRow, Orientation, Stack, Switch,
};

const MASTER: &str = "org.gnome.desktop.notifications";
const APP_SCHEMA: &str = "org.gnome.desktop.notifications.application";
const APP_PATH: &str = "/org/gnome/desktop/notifications/application/";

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

fn switch_row(
    card: &GtkBox,
    title: &str,
    subtitle: &str,
    settings: &Settings,
    key: &'static str,
    inverted: bool,
) -> Switch {
    let row = GtkBox::new(Orientation::Horizontal, 12);
    row.set_hexpand(true);

    let text = GtkBox::new(Orientation::Vertical, 4);
    text.set_hexpand(true);

    let heading = Label::new(Some(title));
    heading.set_xalign(0.0);
    text.append(&heading);

    let detail = Label::new(Some(subtitle));
    detail.set_xalign(0.0);
    detail.set_wrap(true);
    detail.add_css_class("page-description");
    text.append(&detail);

    let toggle = Switch::new();
    toggle.set_valign(Align::Center);
    toggle.set_active(if inverted {
        !settings.boolean(key)
    } else {
        settings.boolean(key)
    });

    let stored = settings.clone();
    toggle.connect_active_notify(move |widget| {
        let value = if inverted {
            !widget.is_active()
        } else {
            widget.is_active()
        };
        let _ = stored.set_boolean(key, value);
    });

    row.append(&text);
    row.append(&toggle);
    card.append(&row);
    toggle
}

fn app_detail(stack: &Stack, app_id: &str, app_name: &str, settings: &Settings, master: &Settings) {
    let detail_id = format!("app-details-{app_id}");

    if let Some(existing) = stack.child_by_name(&detail_id) {
        stack.set_visible_child(&existing);
        return;
    }

    let page = GtkBox::new(Orientation::Vertical, 10);
    page.set_margin_top(8);
    page.set_margin_bottom(24);
    page.set_margin_start(8);
    page.set_margin_end(24);

    let header = GtkBox::new(Orientation::Horizontal, 12);
    let back = Button::with_label("‹  Notifications");
    back.add_css_class("page-back-button");
    let stack_back = stack.clone();
    back.connect_clicked(move |_| stack_back.set_visible_child_name("apps"));
    header.append(&back);
    page.append(&header);

    let title = Label::new(Some(app_name));
    title.set_xalign(0.0);
    title.add_css_class("page-title");
    page.append(&title);

    let general = section(&page, "General");
    let enabled = switch_row(
        &general,
        "Notifications",
        "Show in notifications list.",
        settings,
        "enable",
        false,
    );
    let sound = switch_row(
        &general,
        "Sound",
        "Allow notification sounds from this app.",
        settings,
        "enable-sound-alerts",
        false,
    );

    let banners = section(&page, "Banners");
    let show_banners = switch_row(
        &banners,
        "Show Banners",
        "Show notifications above apps.",
        settings,
        "show-banners",
        false,
    );
    let expanded = switch_row(
        &banners,
        "Show Content",
        "Include message details in notification banners.",
        settings,
        "force-expanded",
        false,
    );

    let lock = section(&page, "Lock Screen");
    let lock_banners = switch_row(
        &lock,
        "Show Banners",
        "Show notifications on the lock screen.",
        settings,
        "show-in-lock-screen",
        false,
    );
    let lock_content = switch_row(
        &lock,
        "Show Content",
        "Include message details on the lock screen.",
        settings,
        "details-in-lock-screen",
        false,
    );

    let update_sensitivity = {
        let enabled = enabled.clone();
        let sound = sound.clone();
        let show_banners = show_banners.clone();
        let expanded = expanded.clone();
        let lock_banners = lock_banners.clone();
        let lock_content = lock_content.clone();
        let settings = settings.clone();
        let master = master.clone();

        move || {
            let app_enabled = settings.boolean("enable");
            let banners_allowed = master.boolean("show-banners");
            let lock_allowed = master.boolean("show-in-lock-screen");

            sound.set_sensitive(app_enabled);
            show_banners.set_sensitive(app_enabled && banners_allowed);
            expanded
                .set_sensitive(app_enabled && banners_allowed && settings.boolean("show-banners"));
            lock_banners.set_sensitive(app_enabled && lock_allowed);
            lock_content.set_sensitive(
                app_enabled && lock_allowed && settings.boolean("show-in-lock-screen"),
            );
            let _ = &enabled;
        }
    };

    let update = std::rc::Rc::new(update_sensitivity);
    for toggle in [enabled.clone(), show_banners.clone(), lock_banners.clone()] {
        let update = update.clone();
        toggle.connect_active_notify(move |_| update());
    }
    update();

    stack.add_named(&page, Some(&detail_id));
    stack.set_visible_child(&page);
}

fn app_notifications(stack: &Stack, page: &GtkBox, master: &Settings) {
    let card = section(page, "App Notifications");
    let list = ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::None);
    list.add_css_class("boxed-list");

    let mut apps = Vec::new();

    for id in master.strv("application-children") {
        let app_id = id.to_string();
        let path = format!("{APP_PATH}{app_id}/");
        let settings = Settings::with_path(APP_SCHEMA, &path);
        let desktop_id = settings.string("application-id");

        let Some(app) = DesktopAppInfo::new(&desktop_id) else {
            continue;
        };
        if !app.should_show() {
            continue;
        }

        apps.push((app.name().to_string(), app_id, app, settings));
    }

    apps.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));

    for (name, app_id, app, settings) in apps {
        let row = ListBoxRow::new();
        let content = GtkBox::new(Orientation::Horizontal, 12);
        content.set_margin_top(8);
        content.set_margin_bottom(8);
        content.set_margin_start(12);
        content.set_margin_end(12);

        if let Some(icon) = app.icon() {
            let image = Image::from_gicon(&icon);
            image.set_pixel_size(32);
            content.append(&image);
        }

        let label = Label::new(Some(&name));
        label.set_xalign(0.0);
        label.set_hexpand(true);

        let enabled = Switch::new();
        enabled.set_valign(Align::Center);
        enabled.set_active(settings.boolean("enable"));

        let stored = settings.clone();
        enabled.connect_active_notify(move |widget| {
            let _ = stored.set_boolean("enable", widget.is_active());
        });

        content.append(&label);
        content.append(&enabled);
        row.set_child(Some(&content));
        list.append(&row);

        let stack_for_row = stack.clone();
        let master_for_row = master.clone();
        let settings_for_row = settings.clone();
        let app_id_for_row = app_id.clone();
        let name_for_row = name.clone();

        row.set_activatable(true);
        row.set_selectable(false);

        row.connect_activate(move |_| {
            app_detail(
                &stack_for_row,
                &app_id_for_row,
                &name_for_row,
                &settings_for_row,
                &master_for_row,
            );
        });
    }

    card.append(&list);
}

pub fn make_notifications_page() -> GtkBox {
    let root = GtkBox::new(Orientation::Vertical, 0);
    root.set_hexpand(true);

    let stack = Stack::new();
    stack.set_transition_type(gtk4::StackTransitionType::SlideLeftRight);
    stack.set_transition_duration(180);
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    let page = GtkBox::new(Orientation::Vertical, 10);
    page.set_margin_top(8);
    page.set_margin_bottom(24);
    page.set_margin_start(8);
    page.set_margin_end(24);

    let title = Label::new(Some("Notifications"));
    title.set_xalign(0.0);
    title.add_css_class("page-title");
    page.append(&title);

    let description = Label::new(Some(
        "Control notifications, alerts, and what appears on your lock screen.",
    ));
    description.set_xalign(0.0);
    description.set_wrap(true);
    description.add_css_class("page-description");
    page.append(&description);

    let master = Settings::new(MASTER);
    let general = section(&page, "General");

    switch_row(
        &general,
        "Do Not Disturb",
        "Temporarily hide notification banners.",
        &master,
        "show-banners",
        true,
    );
    switch_row(
        &general,
        "Lock Screen Notifications",
        "Show notifications on the lock screen.",
        &master,
        "show-in-lock-screen",
        false,
    );

    app_notifications(&stack, &page, &master);

    stack.add_named(&page, Some("apps"));
    stack.set_visible_child_name("apps");
    root.append(&stack);
    root
}
