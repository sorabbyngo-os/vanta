use serde::{Deserialize, Serialize};

/// Reaching this limit never locks the session or blocks input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DailyLimitConfig {
    pub enabled: bool,
    pub daily_limit_seconds: u64,
    pub warning_before_seconds: u64,
    pub grayscale_enabled: bool,
}

impl Default for DailyLimitConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            daily_limit_seconds: 4 * 60 * 60,
            warning_before_seconds: 15 * 60,
            grayscale_enabled: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitState {
    Disabled,
    WithinLimit,
    Approaching,
    Reached,
}

impl DailyLimitConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.daily_limit_seconds == 0 {
            return Err("daily limit must be greater than zero");
        }
        if self.warning_before_seconds > self.daily_limit_seconds {
            return Err("warning threshold cannot exceed daily limit");
        }
        Ok(())
    }

    pub fn state_at(&self, used_seconds: u64) -> LimitState {
        if !self.enabled {
            return LimitState::Disabled;
        }
        if used_seconds >= self.daily_limit_seconds {
            return LimitState::Reached;
        }
        if used_seconds
            >= self
                .daily_limit_seconds
                .saturating_sub(self.warning_before_seconds)
        {
            LimitState::Approaching
        } else {
            LimitState::WithinLimit
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_transitions_through_warning_to_reached() {
        let config = DailyLimitConfig {
            enabled: true,
            daily_limit_seconds: 14_400,
            warning_before_seconds: 900,
            grayscale_enabled: true,
        };
        assert_eq!(config.state_at(13_499), LimitState::WithinLimit);
        assert_eq!(config.state_at(13_500), LimitState::Approaching);
        assert_eq!(config.state_at(14_400), LimitState::Reached);
    }

    #[test]
    fn oversized_warning_threshold_does_not_underflow() {
        let config = DailyLimitConfig {
            enabled: true,
            daily_limit_seconds: 100,
            warning_before_seconds: 200,
            grayscale_enabled: false,
        };

        assert_eq!(config.state_at(0), LimitState::Approaching);
        assert_eq!(config.state_at(99), LimitState::Approaching);
        assert_eq!(config.state_at(100), LimitState::Reached);
    }

    #[test]
    fn disabled_limit_remains_disabled() {
        assert_eq!(
            DailyLimitConfig::default().state_at(u64::MAX),
            LimitState::Disabled
        );
    }
}
