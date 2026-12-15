//! Translate system logind events into platform-independent wellbeing activity.

use vanta_system::logind::LogindEvent;

use crate::model::{AccountActivity, SessionActivity, TrackingStatus};

/// Latest activity information known to the wellbeing service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivityState {
    pub account_activity: AccountActivity,
    /// `None` until the first trustworthy logind snapshot.
    pub session_activity: Option<SessionActivity>,
    pub tracking_status: TrackingStatus,
}

/// A change in activity state, timestamped by the caller's monotonic clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivityTransition {
    pub previous: ActivityState,
    pub current: ActivityState,
    pub monotonic_seconds: u64,
}

/// Converts logind events into wellbeing activity transitions.
///
/// This type does not read clocks, perform D-Bus operations, or accumulate
/// usage. The owner supplies monotonic timestamps and consumes transitions.
#[derive(Debug, Clone)]
pub struct ActivityTracker {
    state: ActivityState,
}

impl Default for ActivityTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl ActivityTracker {
    pub fn new() -> Self {
        Self {
            state: ActivityState {
                account_activity: AccountActivity::Unavailable,
                session_activity: None,
                tracking_status: TrackingStatus::Unavailable,
            },
        }
    }

    pub fn state(&self) -> ActivityState {
        self.state
    }

    /// Apply one logind event. Returns `Some` only when the public state changes.
    pub fn apply_event(
        &mut self,
        event: &LogindEvent,
        monotonic_seconds: u64,
    ) -> Option<ActivityTransition> {
        let next = match event {
            LogindEvent::Snapshot(snapshot) | LogindEvent::Restored(snapshot) => {
                let suspended = snapshot.preparing_for_sleep;
                ActivityState {
                    account_activity: if suspended {
                        AccountActivity::Suspended
                    } else if snapshot.account_idle_hint {
                        AccountActivity::Idle
                    } else {
                        AccountActivity::Active
                    },
                    session_activity: Some(if suspended {
                        SessionActivity::Suspended
                    } else if !snapshot.compositor_session.active {
                        SessionActivity::Inactive
                    } else if snapshot.compositor_session.idle_hint {
                        SessionActivity::Idle
                    } else {
                        SessionActivity::Active
                    }),
                    tracking_status: TrackingStatus::Available,
                }
            }
            LogindEvent::Degraded { .. } => ActivityState {
                account_activity: AccountActivity::Unavailable,
                // Retain the last observation, but tracking_status indicates
                // that it is stale and must not be treated as current.
                session_activity: self.state.session_activity,
                tracking_status: TrackingStatus::Degraded,
            },
        };

        if next == self.state {
            return None;
        }

        let previous = self.state;
        self.state = next;
        Some(ActivityTransition {
            previous,
            current: next,
            monotonic_seconds,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vanta_system::logind::{LogindSession, LogindSnapshot};

    fn snapshot(
        account_idle: bool,
        active: bool,
        session_idle: bool,
        sleeping: bool,
    ) -> LogindSnapshot {
        LogindSnapshot {
            compositor_session: LogindSession {
                id: "3".into(),
                uid: 1000,
                session_type: "wayland".into(),
                class: "user".into(),
                active,
                state: if active { "active" } else { "online" }.into(),
                can_idle: true,
                idle_hint: session_idle,
            },
            account_idle_hint: account_idle,
            account_state: "active".into(),
            sessions: Vec::new(),
            preparing_for_sleep: sleeping,
        }
    }

    #[test]
    fn initial_state_is_unavailable_until_a_snapshot_arrives() {
        let tracker = ActivityTracker::new();
        assert_eq!(
            tracker.state().account_activity,
            AccountActivity::Unavailable
        );
        assert_eq!(tracker.state().session_activity, None);
        assert_eq!(tracker.state().tracking_status, TrackingStatus::Unavailable);
    }

    #[test]
    fn account_idle_and_session_activity_are_tracked_independently() {
        let mut tracker = ActivityTracker::new();
        let event = LogindEvent::Snapshot(snapshot(true, true, false, false));

        let transition = tracker.apply_event(&event, 42).unwrap();
        assert_eq!(transition.monotonic_seconds, 42);
        assert_eq!(tracker.state().account_activity, AccountActivity::Idle);
        assert_eq!(
            tracker.state().session_activity,
            Some(SessionActivity::Active)
        );
        assert_eq!(tracker.state().tracking_status, TrackingStatus::Available);
    }

    #[test]
    fn inactive_compositor_session_does_not_make_account_idle() {
        let mut tracker = ActivityTracker::new();
        tracker.apply_event(
            &LogindEvent::Snapshot(snapshot(false, false, false, false)),
            10,
        );

        assert_eq!(tracker.state().account_activity, AccountActivity::Active);
        assert_eq!(
            tracker.state().session_activity,
            Some(SessionActivity::Inactive)
        );
    }

    #[test]
    fn sleep_preparation_takes_precedence_over_idle_and_inactive() {
        let mut tracker = ActivityTracker::new();
        tracker.apply_event(
            &LogindEvent::Snapshot(snapshot(true, false, true, true)),
            10,
        );

        assert_eq!(tracker.state().account_activity, AccountActivity::Suspended);
        assert_eq!(
            tracker.state().session_activity,
            Some(SessionActivity::Suspended)
        );
    }

    #[test]
    fn degraded_tracking_closes_account_activity_and_retains_session_observation() {
        let mut tracker = ActivityTracker::new();
        tracker.apply_event(
            &LogindEvent::Snapshot(snapshot(false, true, false, false)),
            10,
        );

        let transition = tracker
            .apply_event(
                &LogindEvent::Degraded {
                    reason: "test".into(),
                },
                20,
            )
            .unwrap();

        assert_eq!(
            transition.previous.account_activity,
            AccountActivity::Active
        );
        assert_eq!(
            transition.current.account_activity,
            AccountActivity::Unavailable
        );
        assert_eq!(
            transition.current.session_activity,
            Some(SessionActivity::Active)
        );
        assert_eq!(transition.current.tracking_status, TrackingStatus::Degraded);
    }

    #[test]
    fn restored_snapshot_reestablishes_a_fresh_baseline() {
        let mut tracker = ActivityTracker::new();
        tracker.apply_event(
            &LogindEvent::Degraded {
                reason: "test".into(),
            },
            20,
        );

        let transition = tracker
            .apply_event(
                &LogindEvent::Restored(snapshot(true, true, true, false)),
                90,
            )
            .unwrap();

        assert_eq!(transition.monotonic_seconds, 90);
        assert_eq!(transition.current.account_activity, AccountActivity::Idle);
        assert_eq!(
            transition.current.session_activity,
            Some(SessionActivity::Idle)
        );
        assert_eq!(
            transition.current.tracking_status,
            TrackingStatus::Available
        );
    }

    #[test]
    fn unchanged_snapshot_does_not_emit_a_transition() {
        let mut tracker = ActivityTracker::new();
        let event = LogindEvent::Snapshot(snapshot(false, true, false, false));

        assert!(tracker.apply_event(&event, 10).is_some());
        assert!(tracker.apply_event(&event, 11).is_none());
    }
}
