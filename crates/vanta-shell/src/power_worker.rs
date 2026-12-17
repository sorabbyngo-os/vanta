use std::{io, sync::mpsc, thread};

use smithay_client_toolkit::reexports::calloop::channel;

use vanta_system::{
    power::{PowerAction, PowerSnapshot},
    SystemBus,
};

pub enum PowerEvent {
    Snapshot(PowerSnapshot),
    ActionCompleted(PowerAction),
    ActionFailed { action: PowerAction, error: String },
    Unavailable(String),
}

enum WorkerCommand {
    Refresh,
    Request(PowerAction),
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

                match bus.power_snapshot() {
                    Ok(snapshot) => {
                        if event_sender.send(PowerEvent::Snapshot(snapshot)).is_err() {
                            return;
                        }
                    }
                    Err(error) => {
                        let _ = event_sender.send(PowerEvent::Unavailable(error));
                    }
                }

                while let Ok(command) = receiver.recv() {
                    match command {
                        WorkerCommand::Refresh => match bus.power_snapshot() {
                            Ok(snapshot) => {
                                if event_sender.send(PowerEvent::Snapshot(snapshot)).is_err() {
                                    return;
                                }
                            }
                            Err(error) => {
                                let _ = event_sender.send(PowerEvent::Unavailable(error));
                            }
                        },
                        WorkerCommand::Request(action) => match bus.request_power_action(action) {
                            Ok(()) => {
                                if event_sender
                                    .send(PowerEvent::ActionCompleted(action))
                                    .is_err()
                                {
                                    return;
                                }
                            }
                            Err(error) => {
                                if event_sender
                                    .send(PowerEvent::ActionFailed { action, error })
                                    .is_err()
                                {
                                    return;
                                }
                            }
                        },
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
}
