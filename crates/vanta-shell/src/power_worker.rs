use std::{
    io,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Duration,
};

use smithay_client_toolkit::reexports::calloop::channel;

use vanta_system::{
    power::{PowerAction, PowerSnapshot},
    SystemBus,
};

const POWER_POLL_INTERVAL: Duration = Duration::from_secs(15);

pub enum PowerEvent {
    Snapshot(PowerSnapshot),
    ActionCompleted(PowerAction),
    ActionFailed { action: PowerAction, error: String },
    ProfileSetCompleted(String),
    ProfileSetFailed { profile: String, error: String },
    Unavailable(String),
}

enum WorkerCommand {
    Refresh,
    Request(PowerAction),
    SetProfile(String),
}

pub struct PowerWorker {
    sender: mpsc::Sender<WorkerCommand>,
    _worker: thread::JoinHandle<()>,
}

impl PowerWorker {
    pub fn new(event_sender: channel::Sender<PowerEvent>) -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel();

        let worker = thread::Builder::new()
            .name("vanta-shell-power".into())
            .spawn(move || {
                let bus = match SystemBus::connect() {
                    Ok(bus) => bus,
                    Err(error) => {
                        let _ = event_sender.send(PowerEvent::Unavailable(error));
                        return;
                    }
                };

                let refresh = || match bus.power_snapshot() {
                    Ok(snapshot) => event_sender.send(PowerEvent::Snapshot(snapshot)).is_ok(),
                    Err(error) => {
                        let _ = event_sender.send(PowerEvent::Unavailable(error));
                        true
                    }
                };

                if !refresh() {
                    return;
                }

                loop {
                    match receiver.recv_timeout(POWER_POLL_INTERVAL) {
                        Ok(WorkerCommand::Refresh) => {
                            if !refresh() {
                                return;
                            }
                        }
                        Ok(WorkerCommand::Request(action)) => {
                            let event = match bus.request_power_action(action) {
                                Ok(()) => PowerEvent::ActionCompleted(action),
                                Err(error) => PowerEvent::ActionFailed { action, error },
                            };
                            if event_sender.send(event).is_err() {
                                return;
                            }
                        }
                        Ok(WorkerCommand::SetProfile(profile)) => {
                            let event = match bus.set_power_profile(&profile) {
                                Ok(()) => PowerEvent::ProfileSetCompleted(profile),
                                Err(error) => PowerEvent::ProfileSetFailed { profile, error },
                            };
                            if event_sender.send(event).is_err() {
                                return;
                            }
                            if !refresh() {
                                return;
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            if !refresh() {
                                return;
                            }
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            })?;

        Ok(Self {
            sender,
            _worker: worker,
        })
    }

    pub fn refresh(&self) -> Result<(), String> {
        self.sender
            .send(WorkerCommand::Refresh)
            .map_err(|error| format!("Power worker is unavailable: {error}"))
    }

    pub fn request(&self, action: PowerAction) -> Result<(), String> {
        self.sender
            .send(WorkerCommand::Request(action))
            .map_err(|error| format!("Power worker is unavailable: {error}"))
    }

    pub fn set_profile(&self, profile: String) -> Result<(), String> {
        self.sender
            .send(WorkerCommand::SetProfile(profile))
            .map_err(|error| format!("Power worker is unavailable: {error}"))
    }
}
