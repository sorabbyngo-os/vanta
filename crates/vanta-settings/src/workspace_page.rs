use std::{
    cell::Cell,
    rc::Rc,
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::Duration,
};

use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Button, ComboBoxText, Label, Orientation};
use vanta_ipc::{Action, ActionResult, RequestStatus};

enum WorkspaceCommand {
    Switch(u32),
    Create,
}

struct WorkspaceSnapshot {
    count: u32,
    active_index: u32,
}

pub(crate) struct WorkspacePage {
    pub(crate) widget: GtkBox,
    receiver: Receiver<Result<WorkspaceSnapshot, String>>,
    selector: ComboBoxText,
    count_label: Label,
    status_label: Label,
    changing: Rc<Cell<bool>>,
}

fn label(text: &str, class: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class(class);
    label
}

fn request_workspaces(request_id: &mut u64) -> Result<WorkspaceSnapshot, String> {
    let response = crate::ipc::perform_request(*request_id, Action::ListWorkspaces)?;
    *request_id = request_id.wrapping_add(1);

    if response.status != RequestStatus::Completed {
        return Err("The compositor did not complete the workspace request.".into());
    }

    match response.result {
        Some(ActionResult::Workspaces {
            count,
            active_index,
        }) => Ok(WorkspaceSnapshot {
            count,
            active_index,
        }),
        Some(ActionResult::Err { message }) => Err(message),
        _ => Err("The compositor returned an unexpected workspace response.".into()),
    }
}

fn perform_command(request_id: &mut u64, command: WorkspaceCommand) -> Result<(), String> {
    let action = match command {
        WorkspaceCommand::Switch(index) => Action::SwitchWorkspace { index },
        WorkspaceCommand::Create => Action::CreateWorkspace,
    };

    let response = crate::ipc::perform_request(*request_id, action)?;
    *request_id = request_id.wrapping_add(1);

    if response.status != RequestStatus::Completed {
        return match response.result {
            Some(ActionResult::Err { message }) => Err(message),
            _ => Err("The compositor rejected the workspace operation.".into()),
        };
    }

    Ok(())
}

impl WorkspacePage {
    pub(crate) fn poll(&self) {
        while let Ok(result) = self.receiver.try_recv() {
            match result {
                Ok(snapshot) => {
                    self.changing.set(true);
                    self.selector.remove_all();

                    for index in 0..snapshot.count {
                        let id = index.to_string();
                        self.selector
                            .append(Some(&id), &format!("Workspace {}", index + 1));
                    }

                    if snapshot.count > 0 {
                        let active = snapshot.active_index.to_string();
                        self.selector.set_active_id(Some(&active));
                    }

                    self.count_label.set_text(&snapshot.count.to_string());
                    self.status_label.set_text("");
                    self.changing.set(false);
                }
                Err(error) => {
                    self.status_label.set_text(&error);
                }
            }
        }
    }
}

pub(crate) fn make_workspace_page() -> WorkspacePage {
    let page = GtkBox::new(Orientation::Vertical, 18);
    page.set_hexpand(true);
    page.set_vexpand(true);
    page.set_margin_top(28);
    page.set_margin_bottom(28);
    page.set_margin_start(28);
    page.set_margin_end(28);
    page.add_css_class("display-page");

    let heading = GtkBox::new(Orientation::Vertical, 5);
    heading.append(&label("Workspaces", "display-title"));
    heading.append(&label(
        "Manage your virtual workspaces.",
        "display-subtitle",
    ));
    page.append(&heading);

    let group = GtkBox::new(Orientation::Vertical, 0);
    group.set_hexpand(true);
    group.add_css_class("display-settings-group");
    group.append(&label("WORKSPACES", "display-group-title"));

    let active_row = GtkBox::new(Orientation::Horizontal, 12);
    active_row.set_hexpand(true);
    active_row.set_valign(gtk4::Align::Center);
    active_row.add_css_class("display-setting-row");

    let active_label = label("Active workspace", "display-setting-name");
    active_label.set_hexpand(true);

    let selector = ComboBoxText::new();
    selector.set_valign(gtk4::Align::Center);
    active_row.append(&active_label);
    active_row.append(&selector);
    group.append(&active_row);

    let count_row = GtkBox::new(Orientation::Horizontal, 12);
    count_row.set_hexpand(true);
    count_row.set_valign(gtk4::Align::Center);
    count_row.add_css_class("display-setting-row");

    let count_name = label("Workspace count", "display-setting-name");
    count_name.set_hexpand(true);
    let count_label = label("Connecting…", "display-setting-value");
    count_label.set_xalign(1.0);
    count_label.set_halign(gtk4::Align::End);
    count_row.append(&count_name);
    count_row.append(&count_label);
    group.append(&count_row);
    page.append(&group);

    let actions = GtkBox::new(Orientation::Horizontal, 10);
    actions.set_hexpand(true);

    let add_button = Button::with_label("Add Workspace");
    add_button.set_halign(gtk4::Align::Start);
    actions.append(&add_button);

    let status_label = label("", "card-description");
    status_label.set_hexpand(true);
    status_label.set_valign(gtk4::Align::Center);
    actions.append(&status_label);
    page.append(&actions);

    let changing = Rc::new(Cell::new(false));
    let (command_sender, command_receiver) = mpsc::channel::<WorkspaceCommand>();
    let (update_sender, receiver) = mpsc::channel::<Result<WorkspaceSnapshot, String>>();

    let selector_sender = command_sender.clone();
    let selector_guard = changing.clone();
    let selector_status = status_label.clone();
    selector.connect_changed(move |selector| {
        if selector_guard.get() {
            return;
        }

        if let Some(id) = selector.active_id() {
            if let Ok(index) = id.parse::<u32>() {
                selector_status.set_text("Switching workspace…");
                let _ = selector_sender.send(WorkspaceCommand::Switch(index));
            }
        }
    });

    let add_status = status_label.clone();
    add_button.connect_clicked(move |_| {
        add_status.set_text("Creating workspace…");
        let _ = command_sender.send(WorkspaceCommand::Create);
    });

    thread::Builder::new()
        .name("vanta-workspace-monitor".into())
        .spawn(move || {
            let mut request_id = 1_u64;

            loop {
                match command_receiver.recv_timeout(Duration::from_secs(1)) {
                    Ok(command) => {
                        if let Err(error) = perform_command(&mut request_id, command) {
                            if update_sender.send(Err(error)).is_err() {
                                break;
                            }
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }

                let snapshot = request_workspaces(&mut request_id);
                if update_sender.send(snapshot).is_err() {
                    break;
                }
            }
        })
        .expect("failed to start Vanta workspace monitor");

    WorkspacePage {
        widget: page,
        receiver,
        selector,
        count_label,
        status_label,
        changing,
    }
}
