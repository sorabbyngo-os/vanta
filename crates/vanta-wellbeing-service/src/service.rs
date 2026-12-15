//! Account-wide activity coordination and in-memory usage accounting.

use std::collections::BTreeMap;

use vanta_system::logind::LogindEvent;
use vanta_wellbeing::{AccountActivity, ActivityTracker, ActivityTransition};

/// A trustworthy observation from the caller's monotonic clock.
///
/// `local_day_start_unix_seconds` identifies the local calendar day.
/// It is a day key, not a duration clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockSample {
    pub monotonic_seconds: u64,
    pub local_day_start_unix_seconds: u64,
}

/// A local-midnight boundary translated by the caller to monotonic time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDayBoundary {
    pub monotonic_seconds: u64,
    pub day_start_unix_seconds: u64,
}

#[derive(Debug, Clone, Copy)]
struct ActiveInterval {
    start_monotonic_seconds: u64,
    day_start_unix_seconds: u64,
}

/// Coordinates account activity and completed daily usage totals.
///
/// The caller supplies clock samples and local-day boundaries. No clock,
/// timezone, D-Bus, or persistence operations are performed here.
#[derive(Debug, Default)]
pub struct WellbeingService {
    tracker: ActivityTracker,
    active_interval: Option<ActiveInterval>,
    last_trustworthy_sample: Option<ClockSample>,
    pending_day_boundaries: Vec<LocalDayBoundary>,
    daily_usage_seconds: BTreeMap<u64, u64>,
}

impl WellbeingService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn activity_state(&self) -> vanta_wellbeing::ActivityState {
        self.tracker.state()
    }

    /// Completed usage, keyed by local-day-start Unix timestamp.
    ///
    /// The currently open interval is intentionally not included.
    pub fn daily_usage_seconds(&self) -> &BTreeMap<u64, u64> {
        &self.daily_usage_seconds
    }

    /// Register a local-day boundary for the currently active interval.
    ///
    /// Boundaries may be reported after a later heartbeat, but their
    /// monotonic timestamps must be after the interval start and strictly
    /// increasing relative to previously registered boundaries.
    pub fn record_local_day_boundary(
        &mut self,
        boundary: LocalDayBoundary,
    ) -> Result<(), &'static str> {
        let Some(interval) = self.active_interval else {
            return Err("Cannot record a local-day boundary without an active interval");
        };

        if boundary.monotonic_seconds <= interval.start_monotonic_seconds {
            return Err("Local-day boundary must be after the active interval start");
        }

        if let Some(previous) = self.pending_day_boundaries.last() {
            if boundary.monotonic_seconds <= previous.monotonic_seconds {
                return Err("Local-day boundaries must be in increasing monotonic order");
            }
        }

        self.pending_day_boundaries.push(boundary);
        Ok(())
    }

    /// Apply a logind event using the caller's current clock sample.
    ///
    /// Every successful snapshot, including an unchanged heartbeat, refreshes
    /// the last trustworthy sample. Degradation closes an active interval at
    /// that last successful sample, never at the detection timestamp.
    pub fn apply_event(
        &mut self,
        event: &LogindEvent,
        sample: ClockSample,
    ) -> Option<ActivityTransition> {
        let was_active = self.tracker.state().account_activity == AccountActivity::Active;

        // Successful observations must never move the monotonic timeline
        // backwards. Ignore stale snapshots without changing service state.
        if !matches!(event, LogindEvent::Degraded { .. })
            && self
                .last_trustworthy_sample
                .is_some_and(|last| sample.monotonic_seconds < last.monotonic_seconds)
        {
            return None;
        }

        if matches!(event, LogindEvent::Degraded { .. }) {
            if was_active {
                if let Some(last) = self.last_trustworthy_sample {
                    self.close_active_interval(last.monotonic_seconds);
                }
            }

            return self.tracker.apply_event(event, sample.monotonic_seconds);
        }

        let transition = self.tracker.apply_event(event, sample.monotonic_seconds);
        let is_active = self.tracker.state().account_activity == AccountActivity::Active;

        if was_active && !is_active {
            self.close_active_interval(sample.monotonic_seconds);
        } else if !was_active && is_active {
            self.open_active_interval(sample);
        }

        // This also runs for unchanged snapshots, which are monitor heartbeats.
        self.last_trustworthy_sample = Some(sample);
        transition
    }

    fn open_active_interval(&mut self, sample: ClockSample) {
        self.pending_day_boundaries.clear();
        self.active_interval = Some(ActiveInterval {
            start_monotonic_seconds: sample.monotonic_seconds,
            day_start_unix_seconds: sample.local_day_start_unix_seconds,
        });
    }

    fn close_active_interval(&mut self, end_monotonic_seconds: u64) {
        let Some(interval) = self.active_interval.take() else {
            self.pending_day_boundaries.clear();
            return;
        };

        let mut cursor = interval.start_monotonic_seconds;
        let mut day_key = interval.day_start_unix_seconds;
        let boundaries = std::mem::take(&mut self.pending_day_boundaries);

        for boundary in boundaries {
            if boundary.monotonic_seconds <= cursor
                || boundary.monotonic_seconds > end_monotonic_seconds
            {
                continue;
            }

            self.add_usage(day_key, boundary.monotonic_seconds - cursor);
            cursor = boundary.monotonic_seconds;
            day_key = boundary.day_start_unix_seconds;
        }

        if end_monotonic_seconds > cursor {
            self.add_usage(day_key, end_monotonic_seconds - cursor);
        }

        self.pending_day_boundaries.clear();
    }

    fn add_usage(&mut self, day_key: u64, seconds: u64) {
        let total = self.daily_usage_seconds.entry(day_key).or_default();
        *total = total.saturating_add(seconds);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vanta_system::logind::{LogindSession, LogindSnapshot};
    use vanta_wellbeing::{AccountActivity, TrackingStatus};

    fn sample(monotonic_seconds: u64, day: u64) -> ClockSample {
        ClockSample {
            monotonic_seconds,
            local_day_start_unix_seconds: day,
        }
    }

    fn snapshot(account_idle: bool) -> LogindSnapshot {
        LogindSnapshot {
            compositor_session: LogindSession {
                id: "2".into(),
                uid: 1000,
                session_type: "wayland".into(),
                class: "user".into(),
                active: true,
                state: "active".into(),
                can_idle: true,
                idle_hint: false,
            },
            account_idle_hint: account_idle,
            account_state: "active".into(),
            sessions: Vec::new(),
            preparing_for_sleep: false,
        }
    }

    fn event(idle: bool) -> LogindEvent {
        LogindEvent::Snapshot(snapshot(idle))
    }

    #[test]
    fn accounts_active_time_until_account_becomes_idle() {
        let mut service = WellbeingService::new();

        service.apply_event(&event(false), sample(10, 100));
        service.apply_event(&event(true), sample(40, 100));

        assert_eq!(service.daily_usage_seconds().get(&100), Some(&30));
        assert_eq!(
            service.activity_state().account_activity,
            AccountActivity::Idle
        );
    }

    #[test]
    fn heartbeat_refreshes_last_trustworthy_time_before_degradation() {
        let mut service = WellbeingService::new();

        service.apply_event(&event(false), sample(10, 100));
        service.apply_event(&event(false), sample(20, 100));
        service.apply_event(
            &LogindEvent::Degraded {
                reason: "test disconnect".into(),
            },
            sample(30, 100),
        );

        assert_eq!(service.daily_usage_seconds().get(&100), Some(&10));
        assert_eq!(
            service.activity_state().tracking_status,
            TrackingStatus::Degraded
        );
    }

    #[test]
    fn ignores_out_of_order_snapshot_without_changing_activity_state() {
        let mut service = WellbeingService::new();

        service.apply_event(&event(false), sample(10, 100));
        service.apply_event(&event(false), sample(20, 100));
        let transition = service.apply_event(&event(true), sample(15, 100));

        assert!(transition.is_none());
        assert_eq!(
            service.activity_state().account_activity,
            AccountActivity::Active
        );
        assert!(service.daily_usage_seconds().is_empty());

        service.apply_event(&event(true), sample(30, 100));
        assert_eq!(service.daily_usage_seconds().get(&100), Some(&20));
        assert_eq!(
            service.activity_state().account_activity,
            AccountActivity::Idle
        );
    }

    #[test]
    fn out_of_order_snapshot_does_not_move_degradation_cutoff_backwards() {
        let mut service = WellbeingService::new();

        service.apply_event(&event(false), sample(10, 100));
        service.apply_event(&event(false), sample(20, 100));
        service.apply_event(&event(false), sample(15, 100));
        service.apply_event(
            &LogindEvent::Degraded {
                reason: "test disconnect".into(),
            },
            sample(30, 100),
        );

        assert_eq!(service.daily_usage_seconds().get(&100), Some(&10));
        assert_eq!(
            service.activity_state().tracking_status,
            TrackingStatus::Degraded
        );
    }

    #[test]
    fn splits_usage_at_a_local_day_boundary() {
        let mut service = WellbeingService::new();

        service.apply_event(&event(false), sample(10, 100));
        service
            .record_local_day_boundary(LocalDayBoundary {
                monotonic_seconds: 20,
                day_start_unix_seconds: 200,
            })
            .unwrap();
        service.apply_event(&event(true), sample(30, 200));

        assert_eq!(service.daily_usage_seconds().get(&100), Some(&10));
        assert_eq!(service.daily_usage_seconds().get(&200), Some(&10));
    }

    #[test]
    fn excludes_suspended_time_and_resumes_active_usage_after_sleep() {
        let mut service = WellbeingService::new();

        service.apply_event(&event(false), sample(10, 100));

        let mut sleeping_snapshot = snapshot(false);
        sleeping_snapshot.preparing_for_sleep = true;
        service.apply_event(&LogindEvent::Snapshot(sleeping_snapshot), sample(30, 100));

        assert_eq!(
            service.activity_state().account_activity,
            AccountActivity::Suspended
        );
        assert_eq!(service.daily_usage_seconds().get(&100), Some(&20));

        service.apply_event(&LogindEvent::Restored(snapshot(false)), sample(100, 100));
        assert_eq!(
            service.activity_state().account_activity,
            AccountActivity::Active
        );

        service.apply_event(&event(true), sample(110, 100));

        assert_eq!(service.daily_usage_seconds().get(&100), Some(&30));
        assert_eq!(
            service.activity_state().account_activity,
            AccountActivity::Idle
        );
    }

    #[test]
    fn restored_activity_starts_a_fresh_interval_without_gap_accounting() {
        let mut service = WellbeingService::new();

        service.apply_event(&event(false), sample(10, 100));
        service.apply_event(&event(false), sample(20, 100));
        service.apply_event(
            &LogindEvent::Degraded {
                reason: "test disconnect".into(),
            },
            sample(30, 100),
        );
        service.apply_event(&LogindEvent::Restored(snapshot(false)), sample(100, 100));
        service.apply_event(&event(true), sample(110, 100));

        assert_eq!(service.daily_usage_seconds().get(&100), Some(&20));
    }

    #[test]
    fn rejects_day_boundaries_without_an_active_interval() {
        let mut service = WellbeingService::new();

        assert!(service
            .record_local_day_boundary(LocalDayBoundary {
                monotonic_seconds: 20,
                day_start_unix_seconds: 200,
            })
            .is_err());
    }

    #[test]
    fn rejects_boundaries_at_or_before_the_active_interval_start() {
        let mut service = WellbeingService::new();
        service.apply_event(&event(false), sample(10, 100));

        assert!(service
            .record_local_day_boundary(LocalDayBoundary {
                monotonic_seconds: 10,
                day_start_unix_seconds: 200,
            })
            .is_err());
        assert!(service
            .record_local_day_boundary(LocalDayBoundary {
                monotonic_seconds: 9,
                day_start_unix_seconds: 200,
            })
            .is_err());
    }

    #[test]
    fn rejects_non_increasing_day_boundaries() {
        let mut service = WellbeingService::new();
        service.apply_event(&event(false), sample(10, 100));

        service
            .record_local_day_boundary(LocalDayBoundary {
                monotonic_seconds: 20,
                day_start_unix_seconds: 200,
            })
            .unwrap();

        assert!(service
            .record_local_day_boundary(LocalDayBoundary {
                monotonic_seconds: 20,
                day_start_unix_seconds: 300,
            })
            .is_err());
        assert!(service
            .record_local_day_boundary(LocalDayBoundary {
                monotonic_seconds: 19,
                day_start_unix_seconds: 300,
            })
            .is_err());
    }

    #[test]
    fn accepts_a_boundary_reported_after_a_later_heartbeat() {
        let mut service = WellbeingService::new();

        service.apply_event(&event(false), sample(10, 100));
        service.apply_event(&event(false), sample(30, 100));

        service
            .record_local_day_boundary(LocalDayBoundary {
                monotonic_seconds: 20,
                day_start_unix_seconds: 200,
            })
            .unwrap();

        service.apply_event(&event(true), sample(40, 200));

        assert_eq!(service.daily_usage_seconds().get(&100), Some(&10));
        assert_eq!(service.daily_usage_seconds().get(&200), Some(&20));
    }

    #[test]
    fn midnight_before_suspend_is_accounted_without_counting_sleep() {
        let mut service = WellbeingService::new();

        service.apply_event(&event(false), sample(10, 100));
        service
            .record_local_day_boundary(LocalDayBoundary {
                monotonic_seconds: 20,
                day_start_unix_seconds: 200,
            })
            .unwrap();

        let mut sleeping_snapshot = snapshot(false);
        sleeping_snapshot.preparing_for_sleep = true;
        service.apply_event(&LogindEvent::Snapshot(sleeping_snapshot), sample(30, 200));

        assert_eq!(service.daily_usage_seconds().get(&100), Some(&10));
        assert_eq!(service.daily_usage_seconds().get(&200), Some(&10));

        service.apply_event(&LogindEvent::Restored(snapshot(false)), sample(100, 200));
        service.apply_event(&event(true), sample(110, 200));

        assert_eq!(service.daily_usage_seconds().get(&200), Some(&20));
        assert_eq!(service.daily_usage_seconds().get(&100), Some(&10));
    }

    #[test]
    fn midnight_during_suspend_uses_restored_day_without_sleep_usage() {
        let mut service = WellbeingService::new();

        service.apply_event(&event(false), sample(10, 100));

        let mut sleeping_snapshot = snapshot(false);
        sleeping_snapshot.preparing_for_sleep = true;
        service.apply_event(&LogindEvent::Snapshot(sleeping_snapshot), sample(30, 100));

        assert_eq!(service.daily_usage_seconds().get(&100), Some(&20));

        assert!(service
            .record_local_day_boundary(LocalDayBoundary {
                monotonic_seconds: 50,
                day_start_unix_seconds: 200,
            })
            .is_err());

        service.apply_event(&LogindEvent::Restored(snapshot(false)), sample(100, 200));
        service.apply_event(&event(true), sample(110, 200));

        assert_eq!(service.daily_usage_seconds().get(&100), Some(&20));
        assert_eq!(service.daily_usage_seconds().get(&200), Some(&10));
    }
}
