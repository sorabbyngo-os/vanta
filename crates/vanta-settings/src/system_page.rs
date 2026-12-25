use std::{
    fs,
    path::Path,
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Button, Dialog, Label, Orientation, ScrolledWindow};
use vanta_system::SystemBus;

#[derive(Clone, Default)]
struct SystemInfo {
    model: String,
    processor: String,
    graphics: Vec<String>,
    memory: String,
    disk: String,
    os_name: String,
    os_type: String,
    desktop: String,
    windowing: String,
    kernel: String,
}

pub(crate) struct SystemPage {
    pub(crate) widget: GtkBox,
    receiver: Receiver<SystemInfo>,
}

fn read(path: &str) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty() && value != "None")
}

fn format_bytes(value: u64) -> String {
    let mut size = value as f64;
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut index = 0;

    while size >= 1000.0 && index < units.len() - 1 {
        size /= 1000.0;
        index += 1;
    }

    format!("{size:.1} {}", units[index])
}

fn format_memory_bytes(value: u64) -> String {
    let gib = value as f64 / (1024.0 * 1024.0 * 1024.0);
    format!("{gib:.1} GiB")
}

// SMBIOS Type 17 describes the installed physical memory devices.
// Its size field is independent of the RAM reserved by firmware/kernel.
fn firmware_memory_total() -> u64 {
    let root = Path::new("/sys/firmware/dmi/entries");
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };

    let mut total = 0u64;

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("17-") {
            continue;
        }

        let Ok(raw) = fs::read(entry.path().join("raw")) else {
            continue;
        };

        if raw.len() < 0x0e || raw[0] != 17 {
            continue;
        }

        let size = u16::from_le_bytes([raw[0x0c], raw[0x0d]]);
        let bytes = match size {
            0 | 0xffff => 0,
            0x7fff if raw.len() >= 0x20 => {
                let extended = u32::from_le_bytes([raw[0x1c], raw[0x1d], raw[0x1e], raw[0x1f]]);
                (extended as u64) * 1_000_000
            }
            0x7fff => 0,
            value if value & 0x8000 != 0 => ((value & 0x7fff) as u64) * 1000,
            value => (value as u64) * 1_000_000,
        };

        total = total.saturating_add(bytes);
    }

    total
}

fn memory_total() -> u64 {
    fs::read_to_string("/run/vanta/installed-memory-bytes")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or_else(firmware_memory_total)
}

fn processor_name() -> String {
    read("/proc/cpuinfo")
        .and_then(|data| {
            data.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                (key.trim() == "model name").then(|| value.trim().to_owned())
            })
        })
        .unwrap_or_else(|| "Unavailable".into())
}

fn pci_name(vendor: &str, device: &str) -> String {
    let database = [
        "/usr/share/hwdata/pci.ids",
        "/usr/share/misc/pci.ids",
        "/usr/share/pci.ids",
    ];

    for path in database {
        let Ok(data) = fs::read_to_string(path) else {
            continue;
        };

        let mut current_vendor = false;
        for line in data.lines() {
            if line.starts_with('\t') {
                if current_vendor && line.starts_with(&format!("\t{device} ")) {
                    return line[1..].split("  ").next().unwrap_or("").trim().to_owned();
                }
            } else {
                current_vendor = line.starts_with(&format!("{vendor} "));
            }
        }
    }

    format!("{vendor}:{device}")
}

fn graphics_devices() -> Vec<String> {
    let mut devices = Vec::new();

    let Ok(entries) = fs::read_dir("/sys/bus/pci/devices") else {
        return vec!["Unavailable".into()];
    };

    for entry in entries.flatten() {
        let device = entry.path();

        let Some(class) = read(&device.join("class").to_string_lossy()) else {
            continue;
        };
        if !class.trim().starts_with("0x03") {
            continue;
        }

        let Some(vendor) = read(&device.join("vendor").to_string_lossy()) else {
            continue;
        };
        let Some(id) = read(&device.join("device").to_string_lossy()) else {
            continue;
        };

        let vendor = vendor.trim().trim_start_matches("0x").to_ascii_lowercase();
        let id = id.trim().trim_start_matches("0x").to_ascii_lowercase();

        let name = match (vendor.as_str(), id.as_str()) {
            ("8086", "46a6") => "Intel Iris Xe Graphics".to_owned(),
            ("10de", "1fb7") => "NVIDIA T550 Laptop GPU".to_owned(),
            _ => {
                let vendor_name = match vendor.as_str() {
                    "8086" => "Intel",
                    "10de" => "NVIDIA",
                    "1002" => "AMD",
                    _ => "Graphics",
                };
                let model = pci_name(&vendor, &id);
                format!("{vendor_name} {model}")
            }
        };

        devices.push(name);
    }

    devices.sort();
    devices.dedup();

    if devices.is_empty() {
        vec!["Unavailable".into()]
    } else {
        devices
    }
}

fn disk_capacity() -> String {
    // /sys/block reports whole-drive sector counts, not mounted filesystem
    // capacity. This includes space used by EFI, boot and system partitions.
    let mut total = 0u64;

    if let Ok(entries) = fs::read_dir("/sys/block") {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();

            if ["loop", "ram", "zram", "dm-", "sr"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
            {
                continue;
            }

            if !path.join("device").exists() {
                continue;
            }

            if read(&path.join("removable").to_string_lossy()).is_some_and(|value| value == "1") {
                continue;
            }

            let sectors = read(&path.join("size").to_string_lossy())
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0);

            // Linux block-device sectors are 512 bytes.
            total = total.saturating_add(sectors.saturating_mul(512));
        }
    }

    if total > 0 {
        return format_bytes(total);
    }

    // Fallback for systems where whole-drive sysfs details are unavailable.
    match SystemBus::connect().and_then(|bus| bus.storage_snapshot()) {
        Ok(snapshot) => {
            let total: u64 = snapshot.drives.iter().map(|drive| drive.size_bytes).sum();

            if total == 0 {
                "Unavailable".into()
            } else {
                format_bytes(total)
            }
        }
        Err(_) => "Unavailable".into(),
    }
}

fn collect() -> SystemInfo {
    let mut info = SystemInfo::default();

    info.model = read("/sys/class/dmi/id/sys_vendor")
        .zip(read("/sys/class/dmi/id/product_name"))
        .map(|(vendor, model)| format!("{vendor} {model}"))
        .unwrap_or_else(|| "Unavailable".into());

    info.processor = processor_name();
    info.graphics = graphics_devices();

    let memory = memory_total();
    info.memory = if memory == 0 {
        "Unavailable".into()
    } else {
        format_memory_bytes(memory)
    };

    info.disk = disk_capacity();

    let mut name = "Unknown".to_owned();
    let mut version = String::new();

    if let Some(release) = read("/etc/os-release") {
        for line in release.lines() {
            if let Some((key, value)) = line.split_once('=') {
                let value = value.trim_matches('"');
                match key {
                    "NAME" => name = value.to_owned(),
                    "VERSION_ID" => version = value.to_owned(),
                    _ => {}
                }
            }
        }
    }

    info.os_name = if version.is_empty() {
        name
    } else {
        format!("{name} {version}")
    };

    info.os_type = format!("{}-bit", usize::BITS);
    info.desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "Unavailable".into());
    info.windowing = std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "Unavailable".into());
    info.kernel = read("/proc/sys/kernel/osrelease").unwrap_or_else(|| "Unavailable".into());

    info
}

fn small_label(text: &str, class: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class(class);
    label
}

fn info_item(parent: &GtkBox, name: &str, value: &str) {
    let item = GtkBox::new(Orientation::Vertical, 1);
    item.set_hexpand(true);

    let heading = small_label(name, "system-info-name");
    let detail = small_label(value, "system-info-value");

    item.append(&heading);
    item.append(&detail);
    parent.append(&item);
}

fn report(info: &SystemInfo) -> String {
    format!(
        "Vanta System Details\n\n\
         HARDWARE INFORMATION\n\
         Model: {}\n\
         Memory: {}\n\
         Processor: {}\n\
         Graphics: {}\n\
         Disk Capacity: {}\n\n\
         SOFTWARE INFORMATION\n\
         OS Name: {}\n\
         OS Type: {}\n\
         Desktop Environment: {}\n\
         Windowing System: {}\n\
         Kernel Version: {}\n",
        info.model,
        info.memory,
        info.processor,
        info.graphics.join(", "),
        info.disk,
        info.os_name,
        info.os_type,
        info.desktop,
        info.windowing,
        info.kernel,
    )
}

fn show_details(parent: &GtkBox, info: &SystemInfo) {
    let dialog = Dialog::new();
    dialog.set_title(Some("System Details"));
    dialog.set_modal(true);
    dialog.set_resizable(true);
    dialog.set_default_size(760, 560);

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

    let top = GtkBox::new(Orientation::Horizontal, 8);
    let copy = Button::with_label("Copy");
    copy.add_css_class("flat");
    let title = small_label("System Details", "system-dialog-title");
    title.set_hexpand(true);
    title.set_halign(gtk4::Align::Center);

    let close = Button::with_label("×");
    close.add_css_class("flat");
    top.append(&copy);
    top.append(&title);
    top.append(&close);
    content.append(&top);

    let details_scroll = ScrolledWindow::new();
    details_scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    details_scroll.set_hexpand(true);
    details_scroll.set_vexpand(true);

    let columns = GtkBox::new(Orientation::Horizontal, 24);
    columns.set_hexpand(true);

    let hardware = GtkBox::new(Orientation::Vertical, 12);
    hardware.set_hexpand(true);
    hardware.append(&small_label("Hardware Information", "system-column-title"));
    info_item(&hardware, "Model", &info.model);
    info_item(&hardware, "Memory", &info.memory);
    info_item(&hardware, "Processor", &info.processor);

    for (index, gpu) in info.graphics.iter().enumerate() {
        let name = if index == 0 {
            "Graphics"
        } else {
            "Additional Graphics"
        };
        info_item(&hardware, name, gpu);
    }

    info_item(&hardware, "Disk Capacity", &info.disk);

    let software = GtkBox::new(Orientation::Vertical, 12);
    software.set_hexpand(true);
    software.append(&small_label("Software Information", "system-column-title"));
    info_item(&software, "OS Name", &info.os_name);
    info_item(&software, "OS Type", &info.os_type);
    info_item(&software, "Desktop Environment", &info.desktop);
    info_item(&software, "Windowing System", &info.windowing);
    info_item(&software, "Kernel Version", &info.kernel);

    columns.append(&hardware);
    columns.append(&software);
    details_scroll.set_child(Some(&columns));
    content.append(&details_scroll);

    let report_text = report(info);
    copy.connect_clicked(move |_| {
        if let Some(display) = gtk4::gdk::Display::default() {
            display.clipboard().set_text(&report_text);
        }
    });

    let dialog_for_close = dialog.clone();
    close.connect_clicked(move |_| dialog_for_close.close());

    dialog.present();
}

fn update_main_values(values: &[Label], info: &SystemInfo) {
    let entries = [
        info.os_name.clone(),
        info.model.clone(),
        info.processor.clone(),
        info.memory.clone(),
        info.disk.clone(),
    ];

    for (label, value) in values.iter().zip(entries) {
        label.set_text(&value);
    }
}

impl SystemPage {
    pub(crate) fn poll(&self) {
        let mut latest = None;
        while let Ok(info) = self.receiver.try_recv() {
            latest = Some(info);
        }
        if let Some(info) = latest {
            // Main panel labels are updated by the receiver attached at creation.
            let _ = info;
        }
    }
}

pub(crate) fn make_system_page() -> SystemPage {
    let page = GtkBox::new(Orientation::Vertical, 0);
    page.set_hexpand(true);
    page.set_vexpand(true);
    page.set_halign(gtk4::Align::Fill);
    page.set_valign(gtk4::Align::Fill);

    let panel = GtkBox::new(Orientation::Vertical, 0);
    panel.set_width_request(720);
    panel.set_halign(gtk4::Align::Center);
    panel.set_valign(gtk4::Align::Start);
    panel.set_hexpand(false);
    panel.add_css_class("system-about-panel");

    let values = [
        Label::new(Some("Loading…")),
        Label::new(Some("Loading…")),
        Label::new(Some("Loading…")),
        Label::new(Some("Loading…")),
        Label::new(Some("Loading…")),
    ];

    let names = [
        "Operating System",
        "Hardware Model",
        "Processor",
        "Memory",
        "Disk Capacity",
    ];

    for (index, name) in names.iter().enumerate() {
        let row = GtkBox::new(Orientation::Vertical, 2);
        row.set_margin_start(14);
        row.set_margin_end(14);
        row.set_margin_top(3);
        row.set_margin_bottom(3);
        row.add_css_class("system-about-row");

        row.append(&small_label(name, "system-info-name"));
        values[index].set_xalign(0.0);
        values[index].set_wrap(true);
        values[index].add_css_class("system-info-value");
        row.append(&values[index]);
        panel.append(&row);
    }

    let details = Button::with_label("About  ›");
    details.set_halign(gtk4::Align::Fill);
    details.set_margin_start(10);
    details.set_margin_end(10);
    details.set_margin_top(4);
    details.set_margin_bottom(8);
    details.add_css_class("system-details-button");

    let latest_info = std::rc::Rc::new(std::cell::RefCell::new(SystemInfo::default()));
    let dialog_parent = page.clone();
    let latest_for_dialog = latest_info.clone();

    details.connect_clicked(move |_| {
        show_details(&dialog_parent, &latest_for_dialog.borrow());
    });

    panel.append(&details);

    let divider = gtk4::Separator::new(Orientation::Horizontal);
    divider.set_margin_start(12);
    divider.set_margin_end(12);
    panel.append(&divider);
    panel.append(&crate::datetime_page::make_datetime_page());

    page.append(&panel);

    let (sender, receiver) = mpsc::channel::<SystemInfo>();
    let values_for_worker = values.clone();
    let latest_for_worker = latest_info.clone();

    gtk4::glib::timeout_add_local(Duration::from_millis(250), move || {
        while let Ok(info) = receiver.try_recv() {
            update_main_values(&values_for_worker, &info);
            *latest_for_worker.borrow_mut() = info;
        }
        gtk4::glib::ControlFlow::Continue
    });

    thread::Builder::new()
        .name("vanta-system-about".into())
        .spawn(move || loop {
            if sender.send(collect()).is_err() {
                break;
            }
            thread::sleep(Duration::from_secs(30));
        })
        .expect("failed to start system information worker");

    SystemPage {
        widget: page,
        receiver: mpsc::channel().1,
    }
}
