use std::{
    sync::mpsc,
    thread::{self, JoinHandle},
};

use smithay_client_toolkit::reexports::calloop::channel;
use vanta_notifications::{send_notification, NotificationClient, NotificationEvent};

enum PublishCommand {
    BatteryLow(f64),
    BatteryVeryLow(f64),
}

pub struct NotificationWorker {
    _client: Option<NotificationClient>,
    bridge: Option<JoinHandle<()>>,
    publisher_sender: Option<mpsc::Sender<PublishCommand>>,
    publisher: Option<JoinHandle<()>>,
}

impl NotificationWorker {
    pub fn new(event_sender: channel::Sender<NotificationEvent>) -> std::io::Result<Self> {
        let (client_sender, client_receiver) = mpsc::channel();
        let client = NotificationClient::new(client_sender)?;

        let bridge = thread::Builder::new()
            .name("vanta-notification-events".into())
            .spawn(move || {
                while let Ok(event) = client_receiver.recv() {
                    if event_sender.send(event).is_err() {
                        break;
                    }
                }
            })?;

        let (publisher_sender, publisher_receiver) = mpsc::channel();
        let publisher = thread::Builder::new()
            .name("vanta-notification-publisher".into())
            .spawn(move || {
                while let Ok(command) = publisher_receiver.recv() {
                    let result = match command {
                        PublishCommand::BatteryLow(percentage) => send_notification(
                            "Vanta",
                            "battery-low",
                            "Battery low",
                            format!(
                                "Battery is at {:.0}%. Connect your charger soon.",
                                percentage
                            )
                            .as_str(),
                            5_000,
                        ),
                        PublishCommand::BatteryVeryLow(percentage) => send_notification(
                            "Vanta",
                            "battery-low",
                            "Battery very low",
                            format!("Battery is at {:.0}%. Connect a charger now.", percentage)
                                .as_str(),
                            5_000,
                        ),
                    };

                    if let Err(error) = result {
                        eprintln!("vanta-shell: battery notification failed: {error}");
                    }
                }
            })?;

        Ok(Self {
            _client: Some(client),
            bridge: Some(bridge),
            publisher_sender: Some(publisher_sender),
            publisher: Some(publisher),
        })
    }

    pub fn notify_battery_low(&self, percentage: f64) {
        if let Some(sender) = self.publisher_sender.as_ref() {
            let _ = sender.send(PublishCommand::BatteryLow(percentage));
        }
    }

    pub fn notify_battery_very_low(&self, percentage: f64) {
        if let Some(sender) = self.publisher_sender.as_ref() {
            let _ = sender.send(PublishCommand::BatteryVeryLow(percentage));
        }
    }
}

impl Drop for NotificationWorker {
    fn drop(&mut self) {
        self._client.take();

        self.publisher_sender.take();
        // Do not block shell shutdown on a potentially stalled D-Bus call.
        self.publisher.take();

        if let Some(bridge) = self.bridge.take() {
            let _ = bridge.join();
        }
    }
}
