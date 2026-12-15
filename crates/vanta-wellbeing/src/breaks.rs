use serde::{Deserialize, Serialize};

use crate::model::BreakState;

/// One independent eyesight or movement reminder schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BreakConfig {
    pub enabled: bool,
    pub interval_seconds: u64,
    pub duration_seconds: u64,
}

impl Default for BreakConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_seconds: 20 * 60,
            duration_seconds: 10 * 60,
        }
    }
}

impl BreakConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.enabled && self.interval_seconds == 0 {
            return Err("break interval must be greater than zero");
        }
        if self.enabled && self.duration_seconds == 0 {
            return Err("break duration must be greater than zero");
        }
        Ok(())
    }
}

/// Uses monotonic seconds. Any uninterrupted idle period of the configured
/// duration automatically satisfies the break, even if it starts before the
/// reminder interval expires.
#[derive(Debug, Clone)]
pub struct BreakScheduler {
    config: BreakConfig,
    state: BreakState,
    next_due_at: Option<u64>,
    idle_since: Option<u64>,
}

impl BreakScheduler {
    pub fn new(config: BreakConfig, now: u64) -> Self {
        let enabled = config.enabled;
        let next_due_at = enabled.then(|| now.saturating_add(config.interval_seconds));
        Self {
            config,
            state: if enabled {
                BreakState::Active
            } else {
                BreakState::Disabled
            },
            next_due_at,
            idle_since: None,
        }
    }

    pub fn state(&self) -> BreakState {
        self.state
    }

    pub fn next_due_at(&self) -> Option<u64> {
        self.next_due_at
    }

    pub fn on_idle(&mut self, now: u64) {
        if !self.config.enabled {
            return;
        }
        self.idle_since.get_or_insert(now);
        self.update(now);
    }

    pub fn on_activity(&mut self, now: u64) {
        if !self.config.enabled {
            return;
        }

        // Account for the final idle seconds before ending the idle period.
        self.update(now);
        self.state = if matches!(self.state, BreakState::InBreak | BreakState::BreakDue) {
            BreakState::BreakDue
        } else {
            BreakState::Active
        };
        self.idle_since = None;
    }

    pub fn update(&mut self, now: u64) -> BreakState {
        if !self.config.enabled {
            self.state = BreakState::Disabled;
            return self.state;
        }

        // A qualifying idle period satisfies the break independently of the
        // reminder deadline. This also handles idle periods that began early.
        if self
            .idle_since
            .is_some_and(|start| now.saturating_sub(start) >= self.config.duration_seconds)
        {
            self.state = BreakState::Active;
            self.idle_since = None;
            self.next_due_at = Some(now.saturating_add(self.config.interval_seconds));
            return self.state;
        }

        if self.next_due_at.is_some_and(|due| now >= due) {
            if self.idle_since.is_some() {
                self.state = BreakState::InBreak;
            } else {
                self.state = BreakState::BreakDue;
            }
        } else if self.idle_since.is_some() {
            self.state = BreakState::Idle;
        }

        self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> BreakConfig {
        BreakConfig {
            enabled: true,
            interval_seconds: 600,
            duration_seconds: 20,
        }
    }

    #[test]
    fn break_becomes_due_after_interval() {
        let mut schedule = BreakScheduler::new(config(), 100);
        assert_eq!(schedule.update(699), BreakState::Active);
        assert_eq!(schedule.update(700), BreakState::BreakDue);
    }

    #[test]
    fn uninterrupted_idle_satisfies_break_before_reminder_is_due() {
        let mut schedule = BreakScheduler::new(config(), 100);
        schedule.on_idle(590);
        assert_eq!(schedule.state(), BreakState::Idle);
        assert_eq!(schedule.update(609), BreakState::Idle);
        assert_eq!(schedule.update(610), BreakState::Active);
        assert_eq!(schedule.next_due_at(), Some(1_210));
    }

    #[test]
    fn uninterrupted_idle_satisfies_break_after_reminder_is_due() {
        let mut schedule = BreakScheduler::new(config(), 100);
        schedule.update(700);
        schedule.on_idle(710);
        assert_eq!(schedule.state(), BreakState::InBreak);
        assert_eq!(schedule.update(729), BreakState::InBreak);
        assert_eq!(schedule.update(730), BreakState::Active);
        assert_eq!(schedule.next_due_at(), Some(1_330));
    }

    #[test]
    fn activity_interrupts_idle_and_leaves_due_break_pending() {
        let mut schedule = BreakScheduler::new(config(), 100);
        schedule.update(700);
        schedule.on_idle(710);
        schedule.on_activity(725);
        assert_eq!(schedule.state(), BreakState::BreakDue);
        assert_eq!(schedule.update(900), BreakState::BreakDue);
    }

    #[test]
    fn activity_after_full_idle_duration_does_not_undo_completed_break() {
        let mut schedule = BreakScheduler::new(config(), 100);
        schedule.on_idle(590);
        schedule.on_activity(610);
        assert_eq!(schedule.state(), BreakState::Active);
        assert_eq!(schedule.next_due_at(), Some(1_210));
    }
}
