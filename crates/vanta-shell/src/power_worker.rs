use std::{
    io,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use smithay_client_toolkit::reexports::calloop::channel;

use vanta_system::{
    SystemBus,
    power::{PowerAction, PowerSnapshot},
    power_events::PowerMonitorEvent,
};

const POWER_FALLBACK_INTERVAL: Duration = Duration::from_secs(5);
const COMMAND_POLL_INTERVAL: Duration = Duration::from_millis(50);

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

                let monitor = match bus.subscribe_power_events() {
                    Ok(monitor) => Some(monitor),
                    Err(error) => {
                        eprintln!("vanta-shell: UPower event monitor unavailable: {error}");
                        None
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

                let mut last_refresh = Instant::now();

                loop {
                    let mut should_refresh = false;

                    match receiver.recv_timeout(COMMAND_POLL_INTERVAL) {
                        Ok(WorkerCommand::Refresh) => should_refresh = true,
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
                            should_refresh = true;
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }

                    if let Some(monitor) = monitor.as_ref() {
                        loop {
                            match monitor.try_recv() {
                                Ok(PowerMonitorEvent::Changed) => should_refresh = true,
                                Ok(PowerMonitorEvent::MonitorError(error)) => {
                                    eprintln!("vanta-shell: UPower monitor: {error}");
                                    should_refresh = true;
                                }
                                Err(mpsc::TryRecvError::Empty) => break,
                                Err(mpsc::TryRecvError::Disconnected) => break,
                            }
                        }
                    }

                    if last_refresh.elapsed() >= POWER_FALLBACK_INTERVAL {
                        should_refresh = true;
                    }

                    if should_refresh {
                        if !refresh() {
                            return;
                        }
                        last_refresh = Instant::now();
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
