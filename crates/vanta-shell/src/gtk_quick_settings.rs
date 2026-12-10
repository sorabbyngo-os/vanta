use std::ffi::{c_char, c_void, CString};
use std::sync::mpsc::Sender;

use crate::render::quick_settings::ControlAction;
use gtk::prelude::*;

#[link(name = "gtk4-layer-shell")]
unsafe extern "C" {
    fn gtk_layer_init_for_window(window: *mut c_void);
    fn gtk_layer_set_namespace(window: *mut c_void, namespace: *const c_char);
    fn gtk_layer_set_layer(window: *mut c_void, layer: i32);
    fn gtk_layer_set_anchor(window: *mut c_void, edge: i32, anchor: i32);
    fn gtk_layer_set_margin(window: *mut c_void, edge: i32, margin: i32);
    fn gtk_layer_set_exclusive_zone(window: *mut c_void, zone: i32);
    fn gtk_layer_set_keyboard_mode(window: *mut c_void, mode: i32);
}

fn action_button(
    label: &str,
    action: ControlAction,
    sender: &Sender<ControlAction>,
) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.add_css_class("vanta-control");
    let sender = sender.clone();
    button.connect_clicked(move |_| {
        let _ = sender.send(action);
    });
    button
}

fn section_label(label: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(label));
    label.set_halign(gtk::Align::Start);
    label.add_css_class("heading");
    label
}

fn volume_scale(sender: &Sender<ControlAction>) -> gtk::Scale {
    let adjustment = gtk::Adjustment::new(50.0, 0.0, 100.0, 1.0, 5.0, 0.0);
    let scale = gtk::Scale::new(gtk::Orientation::Horizontal, Some(&adjustment));
    scale.set_hexpand(true);
    scale.set_draw_value(false);
    let sender = sender.clone();
    scale.connect_value_changed(move |scale| {
        let value = scale.value().round().clamp(0.0, 100.0) as u32;
        let _ = sender.send(ControlAction::SetSystemVolumePercent(value));
    });
    scale
}

fn brightness_scale(sender: &Sender<ControlAction>) -> gtk::Scale {
    let adjustment = gtk::Adjustment::new(50.0, 0.0, 100.0, 1.0, 5.0, 0.0);
    let scale = gtk::Scale::new(gtk::Orientation::Horizontal, Some(&adjustment));
    scale.set_hexpand(true);
    scale.set_draw_value(false);
    let sender = sender.clone();
    scale.connect_value_changed(move |scale| {
        let value = scale.value().round().clamp(0.0, 100.0) as u32;
        let _ = sender.send(ControlAction::SetBrightnessPercent(value));
    });
    scale
}

pub struct GtkQuickSettings {
    window: gtk::Window,
}

impl GtkQuickSettings {
    pub fn new(sender: Sender<ControlAction>) -> Result<Self, gtk::glib::BoolError> {
        gtk::init()?;

        let window = gtk::Window::new();
        window.set_title(Some("Vanta Control Center"));
        window.set_default_size(376, 480);
        window.set_resizable(false);
        window.set_decorated(false);
        window.set_opacity(0.98);

        let namespace = CString::new("vanta-quick-settings").unwrap();
        let ptr = window.as_ptr().cast::<c_void>();
        unsafe {
            gtk_layer_init_for_window(ptr);
            gtk_layer_set_namespace(ptr, namespace.as_ptr());
            gtk_layer_set_layer(ptr, 3);
            gtk_layer_set_anchor(ptr, 1, 1);
            gtk_layer_set_anchor(ptr, 2, 1);
            gtk_layer_set_margin(ptr, 2, 56);
            gtk_layer_set_margin(ptr, 1, 12);
            gtk_layer_set_exclusive_zone(ptr, 0);
            gtk_layer_set_keyboard_mode(ptr, 2);
        }

        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        root.set_margin_top(18);
        root.set_margin_bottom(16);
        root.set_margin_start(18);
        root.set_margin_end(18);
        root.add_css_class("vanta-quick-panel");

        let heading = gtk::Label::new(Some("Control Center"));
        heading.set_halign(gtk::Align::Start);
        heading.add_css_class("title-2");
        root.append(&heading);

        let subtitle = gtk::Label::new(Some("System controls"));
        subtitle.set_halign(gtk::Align::Start);
        subtitle.add_css_class("dim-label");
        root.append(&subtitle);

        let connectivity = gtk::Grid::new();
        connectivity.set_column_spacing(10);
        connectivity.set_column_homogeneous(true);
        connectivity.attach(
            &action_button("Wi-Fi", ControlAction::OpenWifiDetails, &sender),
            0,
            0,
            1,
            1,
        );
        connectivity.attach(
            &action_button("Bluetooth", ControlAction::OpenBluetoothDetails, &sender),
            1,
            0,
            1,
            1,
        );
        root.append(&connectivity);

        root.append(&section_label("Sound"));
        let sound_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        sound_row.append(&action_button("Mute", ControlAction::ToggleMute, &sender));
        sound_row.append(&volume_scale(&sender));
        root.append(&sound_row);

        root.append(&section_label("Brightness"));
        root.append(&brightness_scale(&sender));

        root.append(&section_label("More controls"));
        let utilities = gtk::Grid::new();
        utilities.set_column_spacing(10);
        utilities.set_row_spacing(8);
        utilities.set_column_homogeneous(true);
        let items = [
            ("Workspaces", ControlAction::OpenWorkspaces),
            ("Appearance", ControlAction::OpenAppearance),
            ("Keyboard", ControlAction::OpenKeyboardBacklight),
            ("Power", ControlAction::OpenPower),
        ];
        for (index, (label, action)) in items.into_iter().enumerate() {
            utilities.attach(
                &action_button(label, action, &sender),
                (index % 2) as i32,
                (index / 2) as i32,
                1,
                1,
            );
        }
        root.append(&utilities);

        window.set_child(Some(&root));
        Ok(Self { window })
    }

    pub fn set_visible(&self, visible: bool) {
        eprintln!(
            "VANTA_GTK_PANEL visible={visible} wayland_display={:?}",
            std::env::var("WAYLAND_DISPLAY").ok()
        );

        if visible {
            self.window.present();
            eprintln!(
                "VANTA_GTK_PANEL presented={} mapped={}",
                self.window.is_visible(),
                self.window.is_mapped()
            );
        } else {
            self.window.set_visible(false);
        }
    }
}
