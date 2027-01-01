//! Freedesktop-compatible desktop notification service for Vanta.

use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

use zbus::{connection::Builder, object_server::SignalEmitter, Connection, OwnedVariant, Proxy};

pub const BUS_NAME: &str = "org.freedesktop.Notifications";
pub const OBJECT_PATH: &str = "/org/freedesktop/Notifications";

const MAX_ACTIVE: usize = 100;
const MAX_TEXT: usize = 16_384;
const MAX_ACTIONS: usize = 16;
const DEFAULT_TIMEOUT_MS: u64 = 5_000;

#[derive(Clone)]
struct Notification {
    _app_name: String,
    _app_icon: String,
    _summary: String,
    _body: String,
    _actions: Vec<String>,
    expires_at: Option<Instant>,
}

#[derive(Default)]
struct NotificationStore {
    active: HashMap<u32, Notification>,
    order: VecDeque<u32>,
    next_id: u32,
}

impl NotificationStore {
    fn allocate_id(&mut self) -> u32 {
        loop {
            self.next_id = self.next_id.wrapping_add(1);
            if self.next_id == 0 {
                self.next_id = 1;
            }
            if !self.active.contains_key(&self.next_id) {
                return self.next_id;
            }
        }
    }

    fn insert(&mut self, replaces_id: u32, notification: Notification) -> (u32, Option<u32>) {
        if replaces_id != 0 && self.active.contains_key(&replaces_id) {
            self.active.insert(replaces_id, notification);
            return (replaces_id, None);
        }

        let id = self.allocate_id();
        let evicted = if self.active.len() >= MAX_ACTIVE {
            let oldest = self.order.pop_front();
            if let Some(oldest_id) = oldest {
                self.active.remove(&oldest_id);
            }
            oldest
        } else {
            None
        };

        self.active.insert(id, notification);
        self.order.push_back(id);
        (id, evicted)
    }

    fn close(&mut self, id: u32) -> bool {
        let removed = self.active.remove(&id).is_some();
        if removed {
            self.order.retain(|existing| *existing != id);
        }
        removed
    }

    fn prune_expired(&mut self) -> Vec<u32> {
        let now = Instant::now();
        let expired: Vec<u32> = self
            .active
            .iter()
            .filter_map(|(id, notification)| {
                notification
                    .expires_at
                    .filter(|deadline| *deadline <= now)
                    .map(|_| *id)
            })
            .collect();

        for id in &expired {
            self.close(*id);
        }

        expired
    }
}

#[derive(Default)]
pub struct NotificationServer {
    store: Mutex<NotificationStore>,
}

impl NotificationServer {
    fn bounded(value: &str, max_chars: usize) -> String {
        value.chars().take(max_chars).collect()
    }

    fn expiry(timeout_ms: i32) -> Option<Instant> {
        let duration_ms = match timeout_ms {
            0 => return None,
            -1 => DEFAULT_TIMEOUT_MS,
            positive if positive > 0 => positive as u64,
            _ => DEFAULT_TIMEOUT_MS,
        };

        Some(Instant::now() + Duration::from_millis(duration_ms))
    }

    async fn emit_closed(
        emitter: &SignalEmitter<'_>,
        ids: impl IntoIterator<Item = (u32, u32)>,
    ) -> zbus::Result<()> {
        for (id, reason) in ids {
            emitter.notification_closed(id, reason).await?;
        }
        Ok(())
    }

    async fn emit_expired(&self, emitter: &SignalEmitter<'_>) -> zbus::Result<()> {
        let expired = self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .prune_expired();

        Self::emit_closed(emitter, expired.into_iter().map(|id| (id, 1))).await
    }
}

#[zbus::interface(interface = "org.freedesktop.Notifications")]
impl NotificationServer {
    async fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        _hints: HashMap<String, OwnedVariant>,
        expire_timeout: i32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<u32> {
        self.emit_expired(&emitter)
            .await
            .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;

        let actions: Vec<String> = actions
            .into_iter()
            .take(MAX_ACTIONS)
            .map(|action| Self::bounded(&action, 256))
            .collect();

        let app_name = Self::bounded(&app_name, 256);
        let app_icon = Self::bounded(&app_icon, 1_024);
        let summary = Self::bounded(&summary, 4_096);
        let body = Self::bounded(&body, MAX_TEXT);

        let notification = Notification {
            _app_name: app_name.clone(),
            _app_icon: app_icon.clone(),
            _summary: summary.clone(),
            _body: body.clone(),
            _actions: actions.clone(),
            expires_at: Self::expiry(expire_timeout),
        };

        let (id, evicted) = self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(replaces_id, notification);

        emitter
            .notification_added(id, app_name, app_icon, summary, body, actions)
            .await
            .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;

        if let Some(evicted_id) = evicted {
            emitter
                .notification_closed(evicted_id, 4)
                .await
                .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
        }

        Ok(id)
    }

    async fn close_notification(
        &self,
        id: u32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        self.emit_expired(&emitter)
            .await
            .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;

        let removed = self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .close(id);

        if removed {
            emitter
                .notification_closed(id, 3)
                .await
                .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
        }

        Ok(())
    }

    async fn get_capabilities(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<Vec<String>> {
        self.emit_expired(&emitter)
            .await
            .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;

        // Advertise only capabilities currently supported by the shell.
        Ok(vec!["body".to_string()])
    }

    async fn get_server_information(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<(String, String, String, String)> {
        self.emit_expired(&emitter)
            .await
            .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;

        Ok((
            "Vanta Notifications".to_string(),
            "Sorabbyngo".to_string(),
            env!("CARGO_PKG_VERSION").to_string(),
            "1.2".to_string(),
        ))
    }

    #[zbus(signal)]
    async fn notification_added(
        emitter: &SignalEmitter<'_>,
        id: u32,
        app_name: String,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn notification_closed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(
        emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: String,
    ) -> zbus::Result<()>;
}

/// Run the session D-Bus notification service until the process is stopped.
/// Publish a desktop notification through the configured Vanta notification bus.
pub fn send_notification(
    app_name: &str,
    app_icon: &str,
    summary: &str,
    body: &str,
    timeout_ms: i32,
) -> Result<u32, String> {
    zbus::block_on(async {
        let connection = Connection::session()
            .await
            .map_err(|error| format!("Notification session bus: {error}"))?;

        let bus_name = configured_bus_name();
        let proxy = Proxy::new(
            &connection,
            bus_name.as_str(),
            OBJECT_PATH,
            "org.freedesktop.Notifications",
        )
        .await
        .map_err(|error| format!("Notification service unavailable: {error}"))?;

        let hints: HashMap<String, OwnedVariant> = HashMap::new();
        proxy
            .call(
                "Notify",
                &(
                    app_name,
                    0_u32,
                    app_icon,
                    summary,
                    body,
                    Vec::<String>::new(),
                    hints,
                    timeout_ms,
                ),
            )
            .await
            .map_err(|error| format!("Could not publish notification: {error}"))
    })
}

pub fn configured_bus_name() -> String {
    std::env::var("VANTA_NOTIFICATIONS_BUS_NAME")
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| BUS_NAME.to_owned())
}

/// Run the session D-Bus notification service until the process is stopped.
pub fn run() -> zbus::Result<()> {
    zbus::block_on(async {
        let bus_name = configured_bus_name();

        let _connection = Builder::session()
            .name(bus_name.as_str())
            .serve_at(OBJECT_PATH, NotificationServer::default())
            .build()
            .await?;

        eprintln!("vanta-notifications: registered {bus_name}");

        std::future::pending::<()>().await;

        #[allow(unreachable_code)]
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(expires_at: Option<Instant>) -> Notification {
        Notification {
            _app_name: "test".into(),
            _app_icon: String::new(),
            _summary: "summary".into(),
            _body: "body".into(),
            _actions: Vec::new(),
            expires_at,
        }
    }

    #[test]
    fn replacement_preserves_notification_id() {
        let mut store = NotificationStore::default();

        let (first_id, _) = store.insert(0, notification(None));
        let (replacement_id, evicted) = store.insert(first_id, notification(None));

        assert_eq!(first_id, replacement_id);
        assert_eq!(store.active.len(), 1);
        assert_eq!(evicted, None);
    }

    #[test]
    fn active_notifications_are_bounded() {
        let mut store = NotificationStore::default();

        for _ in 0..MAX_ACTIVE {
            store.insert(0, notification(None));
        }

        let oldest = *store.order.front().unwrap();
        let (new_id, evicted) = store.insert(0, notification(None));

        assert_ne!(new_id, oldest);
        assert_eq!(evicted, Some(oldest));
        assert_eq!(store.active.len(), MAX_ACTIVE);
        assert!(!store.active.contains_key(&oldest));
    }

    #[test]
    fn expired_notifications_are_removed() {
        let mut store = NotificationStore::default();

        let expired_id = store
            .insert(
                0,
                notification(Some(Instant::now() - Duration::from_secs(1))),
            )
            .0;

        let active_id = store.insert(0, notification(None)).0;
        let expired = store.prune_expired();

        assert_eq!(expired, vec![expired_id]);
        assert!(!store.active.contains_key(&expired_id));
        assert!(store.active.contains_key(&active_id));
    }

    #[test]
    fn zero_timeout_means_no_expiry() {
        assert!(NotificationServer::expiry(0).is_none());
    }

    #[test]
    fn negative_one_uses_default_timeout() {
        assert!(NotificationServer::expiry(-1).is_some());
    }

    #[test]
    fn text_is_bounded_by_characters() {
        assert_eq!(NotificationServer::bounded("abcdef", 3), "abc");
    }
}

/// Notification data received from the session D-Bus service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationData {
    pub id: u32,
    pub app_name: String,
    pub app_icon: String,
    pub summary: String,
    pub body: String,
    pub actions: Vec<String>,
}

/// Events emitted by the notification service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationEvent {
    Added(NotificationData),
    Closed { id: u32, reason: u32 },
    ActionInvoked { id: u32, action_key: String },
    Disconnected(String),
}

/// Background D-Bus signal subscriber.
pub struct NotificationClient {
    connection: Option<zbus::Connection>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl NotificationClient {
    pub fn new(sender: std::sync::mpsc::Sender<NotificationEvent>) -> std::io::Result<Self> {
        use futures_util::StreamExt;
        use std::num::NonZeroUsize;
        use zbus::{message::Type, Connection, MatchRule, MessageStream};

        let connection = zbus::block_on(Connection::session())
            .map_err(|error| std::io::Error::other(error.to_string()))?;

        let worker_connection = connection.clone();
        let bus_name = configured_bus_name();
        let (ready_sender, ready_receiver) = std::sync::mpsc::sync_channel(1);

        let worker = std::thread::Builder::new()
            .name("vanta-notification-dbus".into())
            .spawn(move || {
                let async_ready_sender = ready_sender.clone();
                let async_sender = sender.clone();

                let result =
                    zbus::block_on(async move {
                        let rule = MatchRule::builder()
                            .sender(bus_name.as_str())
                            .msg_type(Type::Signal)
                            .interface("org.freedesktop.Notifications")
                            .path("/org/freedesktop/Notifications")
                            .build()?;

                        let mut stream = MessageStream::for_match_rule(
                            rule,
                            &worker_connection,
                            NonZeroUsize::new(64),
                        )
                        .await?;

                        let _ = async_ready_sender.send(Ok::<(), String>(()));

                        while let Some(message) = stream.next().await {
                            let message = match message {
                                Ok(message) => message,
                                Err(error) => {
                                    let _ = async_sender
                                        .send(NotificationEvent::Disconnected(error.to_string()));
                                    continue;
                                }
                            };

                            let member = message
                                .header()
                                .member()
                                .map(|member| member.as_str().to_owned());

                            let event = match member.as_deref() {
                            Some("NotificationAdded") => {
                                message.body().deserialize::<(
                                    u32, String, String, String, String, Vec<String>
                                )>().ok().map(
                                    |(id, app_name, app_icon, summary, body, actions)| {
                                        NotificationEvent::Added(NotificationData {
                                            id, app_name, app_icon, summary, body, actions,
                                        })
                                    }
                                )
                            }
                            Some("NotificationClosed") => {
                                message.body().deserialize::<(u32, u32)>().ok()
                                    .map(|(id, reason)| NotificationEvent::Closed { id, reason })
                            }
                            Some("ActionInvoked") => {
                                message.body().deserialize::<(u32, String)>().ok()
                                    .map(|(id, action_key)| {
                                        NotificationEvent::ActionInvoked { id, action_key }
                                    })
                            }
                            _ => None,
                        };

                            if let Some(event) = event {
                                if async_sender.send(event).is_err() {
                                    break;
                                }
                            }
                        }

                        Ok::<(), zbus::Error>(())
                    });

                if let Err(error) = result {
                    let message = error.to_string();
                    let _ = ready_sender.send(Err(message.clone()));
                    let _ = sender.send(NotificationEvent::Disconnected(message));
                }
            })
            .map_err(|error| std::io::Error::other(error.to_string()))?;

        ready_receiver
            .recv()
            .map_err(|error| std::io::Error::other(error.to_string()))?
            .map_err(std::io::Error::other)?;

        Ok(Self {
            connection: Some(connection),
            worker: Some(worker),
        })
    }
}

impl Drop for NotificationClient {
    fn drop(&mut self) {
        if let Some(connection) = self.connection.take() {
            let _ = zbus::block_on(connection.close());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
