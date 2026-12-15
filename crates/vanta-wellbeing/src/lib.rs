//! Account-wide wellbeing domain logic for Vanta.
//!
//! Platform adapters provide monotonic timestamps and local-calendar
//! boundaries. This crate does not depend on a compositor, UI, or D-Bus.

pub mod accounting;
pub mod activity;
pub mod breaks;
pub mod limits;
pub mod model;

pub use accounting::{split_interval_at_boundaries, UsageSegment};
pub use activity::{ActivityState, ActivityTracker, ActivityTransition};
pub use breaks::{BreakConfig, BreakScheduler};
pub use limits::{DailyLimitConfig, LimitState};
pub use model::{AccountActivity, BreakKind, BreakState, SessionActivity, TrackingStatus};
