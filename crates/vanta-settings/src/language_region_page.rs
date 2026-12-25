use gtk4::prelude::*;
use gtk4::{Box as GtkBox, DropDown, Label, Orientation};
use std::process::Command;

fn read_output(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default()
}

fn setting_value(schema: &str, key: &str) -> String {
    read_output("gsettings", &["get", schema, key])
        .trim_matches('\'')
        .to_owned()
}

fn input_sources() -> Vec<(String, String)> {
    let raw = read_output(
        "gsettings",
        &["get", "org.gnome.desktop.input-sources", "sources"],
    );

    let mut sources = Vec::new();
    for item in raw
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split("),")
    {
        let item = item
            .trim()
            .trim_start_matches('(')
            .trim_end_matches(')')
            .trim();
        if item.is_empty() {
            continue;
        }

        let Some((kind, id)) = item.split_once(',') else {
            continue;
        };

        let clean = |value: &str| value.trim().trim_matches('\'').trim_matches('"').to_owned();
        let kind = clean(kind);
        let id = clean(id);

        if !kind.is_empty() && !id.is_empty() {
            sources.push((kind, id));
        }
    }
    sources
}

fn current_gnome_layout() -> String {
    input_sources()
        .iter()
        .find(|(kind, _)| kind == "xkb")
        .map(|(_, id)| id.split('+').next().unwrap_or(id).to_owned())
        .unwrap_or_else(|| "us".to_owned())
}

fn set_gnome_layout(layout: &str) -> bool {
    let mut sources = input_sources();
    if let Some((_, id)) = sources.iter_mut().find(|(kind, _)| kind == "xkb") {
        *id = layout.to_owned();
    } else {
        sources.insert(0, ("xkb".to_owned(), layout.to_owned()));
    }

    let value = format!(
        "[{}]",
        sources
            .iter()
            .map(|(kind, id)| format!("('{}', '{}')", kind, id))
            .collect::<Vec<_>>()
            .join(", ")
    );

    Command::new("gsettings")
        .args(["set", "org.gnome.desktop.input-sources", "sources", &value])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn iso_names(
    path: &str,
    collection: &str,
    code_key: &str,
) -> std::collections::HashMap<String, String> {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return std::collections::HashMap::new();
    };
    let Ok(root) = serde_json::from_str::<serde_json::Value>(&contents) else {
        return std::collections::HashMap::new();
    };
    root.get(collection)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some((
                entry.get(code_key)?.as_str()?.to_owned(),
                entry.get("name")?.as_str()?.to_owned(),
            ))
        })
        .collect()
}

fn locale_label(
    locale: &str,
    languages: &std::collections::HashMap<String, String>,
    countries: &std::collections::HashMap<String, String>,
) -> String {
    let base = locale.split(['.', '@']).next().unwrap_or(locale);
    let mut parts = base.split('_');
    let language = parts.next().unwrap_or(base);
    let language_name = languages
        .get(&language.to_ascii_lowercase())
        .cloned()
        .unwrap_or_else(|| language.to_owned());
    let country_name = parts
        .next()
        .and_then(|code| countries.get(&code.to_ascii_uppercase()));

    match country_name {
        Some(country) => format!("{language_name} ({country}) — {locale}"),
        None if language == "C" => format!("POSIX — {locale}"),
        None => format!("{language_name} — {locale}"),
    }
}

fn xkb_layouts() -> Vec<(String, String)> {
    let Ok(xml) = std::fs::read_to_string("/usr/share/X11/xkb/rules/evdev.xml") else {
        return Vec::new();
    };
    let Some((_, layouts)) = xml.split_once("<layoutList>") else {
        return Vec::new();
    };
    let layouts = layouts.split("</layoutList>").next().unwrap_or(layouts);

    layouts
        .split("<layout>")
        .skip(1)
        .filter_map(|entry| {
            let item = entry.split("</layout>").next().unwrap_or(entry);
            let tag = |name: &str| -> Option<String> {
                let start = item.find(&format!("<{name}>"))? + name.len() + 2;
                let end = item[start..].find(&format!("</{name}>"))? + start;
                Some(item[start..end].replace("&amp;", "&").trim().to_owned())
            };
            let id = tag("name")?;
            let label = tag("description").unwrap_or_else(|| id.clone());
            Some((id, label))
        })
        .collect()
}

fn add_heading(parent: &GtkBox, title: &str, description: &str) {
    let heading = Label::new(Some(title));
    heading.set_xalign(0.0);
    heading.add_css_class("system-column-title");
    parent.append(&heading);

    let detail = Label::new(Some(description));
    detail.set_xalign(0.0);
    detail.set_wrap(true);
    detail.add_css_class("dim-label");
    parent.append(&detail);
}

fn add_field_label(parent: &GtkBox, title: &str) {
    let label = Label::new(Some(title));
    label.set_xalign(0.0);
    parent.append(&label);
}

fn add_status_label(parent: &GtkBox) -> Label {
    let label = Label::new(None);
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class("dim-label");
    parent.append(&label);
    label
}

fn searchable_dropdown(items: &[(String, String)], selected_id: &str) -> (DropDown, Vec<String>) {
    let ids: Vec<String> = items.iter().map(|(id, _)| id.clone()).collect();

    let search_strings: Vec<String> = items
        .iter()
        .map(|(id, label)| {
            let mut aliases = vec![id.to_ascii_lowercase()];

            aliases.extend(
                id.split(|c: char| !c.is_ascii_alphanumeric())
                    .filter(|part| !part.is_empty())
                    .map(str::to_ascii_lowercase),
            );

            aliases.extend(
                label
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .filter(|part| !part.is_empty())
                    .map(str::to_ascii_lowercase),
            );

            let country = id
                .split(['_', '-'])
                .nth(1)
                .unwrap_or("")
                .split('.')
                .next()
                .unwrap_or("")
                .to_ascii_uppercase();

            match country.as_str() {
                "GB" => aliases.extend([
                    "uk".to_owned(),
                    "britain".to_owned(),
                    "british".to_owned(),
                    "united kingdom".to_owned(),
                ]),
                "US" => aliases.extend([
                    "usa".to_owned(),
                    "america".to_owned(),
                    "american".to_owned(),
                    "united states".to_owned(),
                ]),
                _ => {}
            }

            format!("{label}\u{1f}{}", aliases.join(" "))
        })
        .collect();

    let search_refs: Vec<&str> = search_strings.iter().map(String::as_str).collect();
    let model = gtk4::StringList::new(&search_refs);

    let expression = gtk4::PropertyExpression::new(
        gtk4::StringObject::static_type(),
        None::<&gtk4::Expression>,
        "string",
    );

    let dropdown = DropDown::new(Some(model), Some(&expression));

    let factory = gtk4::SignalListItemFactory::new();

    factory.connect_setup(|_, object| {
        if let Some(item) = object.downcast_ref::<gtk4::ListItem>() {
            let label = Label::new(None);
            label.set_xalign(0.0);
            item.set_child(Some(&label));
        }
    });

    factory.connect_bind(|_, object| {
        let Some(item) = object.downcast_ref::<gtk4::ListItem>() else {
            return;
        };
        let Some(model_item) = item
            .item()
            .and_then(|item| item.downcast::<gtk4::StringObject>().ok())
        else {
            return;
        };
        let Some(label) = item
            .child()
            .and_then(|child| child.downcast::<Label>().ok())
        else {
            return;
        };

        let visible_label = model_item
            .string()
            .split('\u{1f}')
            .next()
            .unwrap_or_default()
            .to_owned();

        label.set_text(&visible_label);
    });

    dropdown.set_factory(Some(&factory));
    dropdown.set_list_factory(Some(&factory));
    dropdown.set_enable_search(true);

    if let Some(index) = ids.iter().position(|id| id == selected_id) {
        dropdown.set_selected(index as u32);
    }

    (dropdown, ids)
}

pub(crate) fn make_language_region_page() -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 16);
    page.set_hexpand(true);
    page.set_halign(gtk4::Align::Center);
    page.set_width_request(720);
    page.set_margin_top(20);
    page.set_margin_bottom(24);
    page.set_margin_start(18);
    page.set_margin_end(18);

    let panel = GtkBox::new(Orientation::Vertical, 14);
    panel.add_css_class("system-about-panel");
    panel.set_margin_bottom(8);

    let language_section = GtkBox::new(Orientation::Vertical, 8);
    language_section.set_margin_start(16);
    language_section.set_margin_end(16);
    language_section.set_margin_top(16);
    language_section.set_margin_bottom(12);
    add_heading(
        &language_section,
        "Language",
        "Choose the language used by system applications and interfaces. Sign out or restart to apply the change everywhere.",
    );

    add_field_label(&language_section, "System language");
    let current_language = std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".into());
    let mut locale_list: Vec<String> = read_output("localectl", &["list-locales"])
        .lines()
        .map(str::to_owned)
        .collect();
    let installed_locales: std::collections::HashSet<String> =
        locale_list.iter().cloned().collect();

    if !locale_list.iter().any(|locale| locale == &current_language) {
        locale_list.push(current_language.clone());
    }
    locale_list.sort();
    locale_list.dedup();

    let language_names = iso_names(
        "/usr/share/iso-codes/json/iso_639-2.json",
        "639-2",
        "alpha_2",
    );
    let country_names = iso_names(
        "/usr/share/iso-codes/json/iso_3166-1.json",
        "3166-1",
        "alpha_2",
    );
    let language_items: Vec<(String, String)> = locale_list
        .iter()
        .map(|locale| {
            let mut label = locale_label(locale, &language_names, &country_names);
            if !installed_locales.contains(locale) {
                label.push_str(" — unavailable");
            }
            (locale.clone(), label)
        })
        .collect();

    let (languages, language_ids) = searchable_dropdown(&language_items, &current_language);
    language_section.append(&languages);

    let language_status = add_status_label(&language_section);
    let language_status_for_change = language_status.clone();
    languages.connect_selected_notify(move |dropdown| {
        let Some(locale) = language_ids.get(dropdown.selected() as usize).cloned() else {
            return;
        };

        language_status_for_change.set_text("Applying system language…");
        match Command::new("pkexec")
            .args(["localectl", "set-locale", &format!("LANG={locale}")])
            .output()
        {
            Ok(output) if output.status.success() => {
                language_status_for_change.set_text(
                    "System language updated. Sign out and back in to apply it everywhere.",
                );
            }
            Ok(output) => {
                let error = String::from_utf8_lossy(&output.stderr);
                language_status_for_change.set_text(&format!(
                    "Could not change system language: {}",
                    error.trim()
                ));
            }
            Err(error) => {
                language_status_for_change
                    .set_text(&format!("Could not run the language command: {error}"));
            }
        }
    });
    panel.append(&language_section);

    let divider = gtk4::Separator::new(Orientation::Horizontal);
    divider.set_margin_start(14);
    divider.set_margin_end(14);
    panel.append(&divider);

    let region_section = GtkBox::new(Orientation::Vertical, 8);
    region_section.set_margin_start(16);
    region_section.set_margin_end(16);
    region_section.set_margin_top(12);
    region_section.set_margin_bottom(12);
    add_heading(
        &region_section,
        "Regional Formats",
        "Choose how dates, times, numbers and currency are displayed.",
    );

    add_field_label(&region_section, "Region");
    let current_region = setting_value("org.gnome.system.locale", "region");
    let effective_region = if current_region.is_empty() {
        current_language.clone()
    } else {
        current_region.clone()
    };

    let mut region_locales = locale_list.clone();
    if !region_locales
        .iter()
        .any(|locale| locale == &effective_region)
    {
        region_locales.push(effective_region.clone());
    }
    region_locales.sort();
    region_locales.dedup();

    let region_items: Vec<(String, String)> = region_locales
        .iter()
        .map(|locale| {
            let mut label = locale_label(locale, &language_names, &country_names);
            if !installed_locales.contains(locale) {
                label.push_str(" — unavailable");
            }
            (locale.clone(), label)
        })
        .collect();

    let (regions, region_ids) = searchable_dropdown(&region_items, &effective_region);
    region_section.append(&regions);

    let region_status = add_status_label(&region_section);
    if current_region.is_empty() {
        region_status.set_text(&format!(
            "Using the system language for regional formats ({effective_region})."
        ));
    }

    let region_status_for_change = region_status.clone();
    regions.connect_selected_notify(move |dropdown| {
        let Some(region) = region_ids.get(dropdown.selected() as usize).cloned() else {
            return;
        };

        match Command::new("gsettings")
            .args([
                "set",
                "org.gnome.system.locale",
                "region",
                &format!("'{region}'"),
            ])
            .status()
        {
            Ok(status) if status.success() => {
                region_status_for_change.set_text(&format!("Regional formats updated: {region}."));
            }
            Ok(_) => {
                region_status_for_change.set_text("Could not update regional formats.");
            }
            Err(error) => {
                region_status_for_change.set_text(&format!(
                    "Could not run the regional-format command: {error}"
                ));
            }
        }
    });
    panel.append(&region_section);

    let divider = gtk4::Separator::new(Orientation::Horizontal);
    divider.set_margin_start(14);
    divider.set_margin_end(14);
    panel.append(&divider);

    let keyboard_section = GtkBox::new(Orientation::Vertical, 8);
    keyboard_section.set_margin_start(16);
    keyboard_section.set_margin_end(16);
    keyboard_section.set_margin_top(12);
    keyboard_section.set_margin_bottom(16);
    add_heading(
        &keyboard_section,
        "Keyboard Layout",
        "Choose the keyboard layout used for typing.",
    );

    add_field_label(&keyboard_section, "Layout");
    let current_layout = current_gnome_layout();

    let mut layout_list = xkb_layouts();
    if layout_list.is_empty() {
        layout_list = read_output("localectl", &["list-x11-keymap-layouts"])
            .lines()
            .map(|layout| (layout.to_owned(), layout.to_owned()))
            .collect();
    }
    if !layout_list
        .iter()
        .any(|(layout, _)| layout == &current_layout)
    {
        layout_list.push((current_layout.clone(), current_layout.clone()));
    }
    layout_list.sort_by(|left, right| left.1.cmp(&right.1));
    layout_list.dedup_by(|left, right| left.0 == right.0);

    let layout_items: Vec<(String, String)> = layout_list
        .iter()
        .map(|(layout, label)| (layout.clone(), format!("{label} ({layout})")))
        .collect();

    let (layouts, layout_ids) = searchable_dropdown(&layout_items, &current_layout);
    keyboard_section.append(&layouts);

    let keyboard_status = add_status_label(&keyboard_section);
    let keyboard_status_for_change = keyboard_status.clone();
    layouts.connect_selected_notify(move |dropdown| {
        let Some(layout) = layout_ids.get(dropdown.selected() as usize).cloned() else {
            return;
        };

        if set_gnome_layout(&layout) {
            keyboard_status_for_change.set_text(&format!("Keyboard layout updated: {layout}."));
        } else {
            keyboard_status_for_change.set_text("Could not update the keyboard layout.");
        }
    });
    panel.append(&keyboard_section);

    let divider = gtk4::Separator::new(Orientation::Horizontal);
    divider.set_margin_start(14);
    divider.set_margin_end(14);
    panel.append(&divider);

    panel.append(&crate::datetime_page::make_datetime_page());

    page.append(&panel);
    page
}
