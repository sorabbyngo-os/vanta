//! Shared lifecycle primitives for background system-event monitors.

use std::future::Future;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::Duration;

use futures_util::future::{select, Either};
use futures_util::FutureExt;

/// Event receiver whose drop requests that its background monitor stop.
pub struct MonitorReceiver<T> {
    receiver: mpsc::Receiver<T>,
    shutdown: Arc<AtomicBool>,
}

impl<T> MonitorReceiver<T> {
    pub fn recv(&self) -> Result<T, mpsc::RecvError> {
        self.receiver.recv()
    }

    pub fn try_recv(&self) -> Result<T, mpsc::TryRecvError> {
        self.receiver.try_recv()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<T, mpsc::RecvTimeoutError> {
        self.receiver.recv_timeout(timeout)
    }
}

impl<T> Drop for MonitorReceiver<T> {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
    }
}

pub(crate) fn monitor_channel<T>() -> (mpsc::Sender<T>, MonitorReceiver<T>, Arc<AtomicBool>) {
    let (sender, receiver) = mpsc::channel();
    let shutdown = Arc::new(AtomicBool::new(false));

    (
        sender,
        MonitorReceiver {
            receiver,
            shutdown: Arc::clone(&shutdown),
        },
        shutdown,
    )
}

/// Poll a future until it completes or shutdown is requested.
/// The monitor future is dropped promptly after cancellation.
pub(crate) async fn cancel_on_shutdown<F: Future>(
    future: F,
    shutdown: &AtomicBool,
) -> Option<F::Output> {
    let monitor = future.fuse();
    let cancellation = async {
        while !shutdown.load(Ordering::Acquire) {
            futures_timer::Delay::new(Duration::from_millis(50)).await;
        }
    }
    .fuse();

    futures_util::pin_mut!(monitor, cancellation);

    match select(monitor, cancellation).await {
        Either::Left((output, _)) => Some(output),
        Either::Right(((), _)) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn dropping_receiver_requests_shutdown() {
        let (sender, receiver, shutdown) = monitor_channel::<u8>();

        assert!(!shutdown.load(Ordering::Acquire));
        drop(receiver);

        assert!(shutdown.load(Ordering::Acquire));
        drop(sender);
    }

    #[test]
    fn cancellation_interrupts_pending_future() {
        let shutdown = Arc::new(AtomicBool::new(false));
        let signal = Arc::clone(&shutdown);

        thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            signal.store(true, Ordering::Release);
        });

        let result = zbus::block_on(cancel_on_shutdown(std::future::pending::<()>(), &shutdown));

        assert_eq!(result, None);
    }

    #[test]
    fn completed_future_returns_its_output() {
        let shutdown = AtomicBool::new(false);

        let result = zbus::block_on(cancel_on_shutdown(async { 42_u32 }, &shutdown));

        assert_eq!(result, Some(42));
    }
}
