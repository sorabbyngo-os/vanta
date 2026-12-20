use std::{
    sync::mpsc,
    thread::{self, JoinHandle},
};

use smithay_client_toolkit::reexports::calloop::channel;
use vanta_notifications::{NotificationClient, NotificationEvent};

pub struct NotificationWorker {
    _client: Option<NotificationClient>,
    bridge: Option<JoinHandle<()>>,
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

        Ok(Self {
            _client: Some(client),
            bridge: Some(bridge),
        })
    }
}

impl Drop for NotificationWorker {
    fn drop(&mut self) {
        self._client.take();
        if let Some(bridge) = self.bridge.take() {
            let _ = bridge.join();
        }
    }
}
