use std::collections::HashMap;
use std::time::Instant;

use super::{Easing, Tween};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AnimationId {
    NotificationOpacity,
    NotificationBellSlash,
    QuickSettingsEntrance,
    CalendarEntrance,
    BatteryLowBlink,
    SourceMute(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimationUpdate {
    pub id: AnimationId,
    pub value: f32,
    pub finished: bool,
}

#[derive(Default)]
pub struct AnimationManager {
    animations: HashMap<AnimationId, Tween>,
}

impl AnimationManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts an animation, replacing any existing animation with the same ID.
    pub fn start(&mut self, id: AnimationId, tween: Tween) {
        self.animations.insert(id, tween);
    }

    /// Retargets an animation from its current interpolated value.
    ///
    /// If an animation with this ID is active, its value at `now` becomes
    /// the new starting point. Otherwise, `fallback_from` is used.
    /// Returns the actual starting value to keep the renderer in sync.
    pub fn retarget(
        &mut self,
        id: AnimationId,
        fallback_from: f32,
        to: f32,
        now: Instant,
        duration: std::time::Duration,
        easing: Easing,
    ) -> f32 {
        let from = self
            .animations
            .remove(&id)
            .map(|animation| animation.value(now))
            .unwrap_or(fallback_from);

        self.start(id, Tween::new(from, to, now, duration, easing));
        from
    }

    /// Cancels an animation and returns its value at the supplied time.
    ///
    /// This is the interpolated value, not the animation's final target.
    pub fn cancel(&mut self, id: &AnimationId, now: Instant) -> Option<f32> {
        self.animations.remove(id).map(|tween| tween.value(now))
    }

    /// Returns the current interpolated value of an active animation.
    pub fn value(&self, id: &AnimationId, now: Instant) -> Option<f32> {
        self.animations.get(id).map(|tween| tween.value(now))
    }

    pub fn is_active(&self, id: &AnimationId) -> bool {
        self.animations.contains_key(id)
    }

    pub fn is_empty(&self) -> bool {
        self.animations.is_empty()
    }

    pub fn active_count(&self) -> usize {
        self.animations.len()
    }

    /// Advances all active animations and removes completed ones.
    ///
    /// Every active animation produces one update per tick, including its
    /// final update. Hash-map iteration order is intentionally unspecified.
    pub fn tick(&mut self, now: Instant) -> Vec<AnimationUpdate> {
        let mut updates = Vec::with_capacity(self.animations.len());

        self.animations.retain(|id, tween| {
            let finished = tween.is_finished(now);
            let value = if finished {
                tween.target()
            } else {
                tween.value(now)
            };

            updates.push(AnimationUpdate {
                id: id.clone(),
                value,
                finished,
            });

            !finished
        });

        updates
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::Easing;
    use std::time::Duration;

    fn tween(from: f32, to: f32, start: Instant, duration_ms: u64) -> Tween {
        Tween::new(
            from,
            to,
            start,
            Duration::from_millis(duration_ms),
            Easing::Linear,
        )
    }

    #[test]
    fn starts_and_tracks_an_animation() {
        let start = Instant::now();
        let id = AnimationId::NotificationOpacity;
        let mut manager = AnimationManager::new();

        manager.start(id.clone(), tween(0.0, 1.0, start, 100));

        assert!(manager.is_active(&id));
        assert_eq!(manager.active_count(), 1);
        assert_eq!(manager.value(&id, start), Some(0.0));
        assert!(!manager.is_empty());
    }

    #[test]
    fn replacement_keeps_only_the_new_animation() {
        let start = Instant::now();
        let id = AnimationId::NotificationOpacity;
        let mut manager = AnimationManager::new();

        manager.start(id.clone(), tween(0.0, 1.0, start, 100));
        manager.start(id.clone(), tween(0.4, 0.0, start, 200));

        assert_eq!(manager.active_count(), 1);
        assert_eq!(manager.value(&id, start), Some(0.4));
    }

    #[test]
    fn retarget_starts_from_current_interpolated_value() {
        let start = Instant::now();
        let id = AnimationId::NotificationOpacity;
        let mut manager = AnimationManager::new();

        manager.start(id.clone(), tween(0.0, 1.0, start, 100));

        let retarget_time = start + Duration::from_millis(40);
        let from = manager.retarget(
            id.clone(),
            0.0,
            0.0,
            retarget_time,
            Duration::from_millis(100),
            Easing::Linear,
        );

        assert!((from - 0.4).abs() < 1e-6);
        assert_eq!(manager.value(&id, retarget_time), Some(from));
        assert_eq!(manager.active_count(), 1);
    }

    #[test]
    fn retarget_uses_fallback_when_no_animation_is_active() {
        let start = Instant::now();
        let id = AnimationId::NotificationOpacity;
        let mut manager = AnimationManager::new();

        let from = manager.retarget(
            id.clone(),
            0.65,
            1.0,
            start,
            Duration::from_millis(100),
            Easing::Linear,
        );

        assert_eq!(from, 0.65);
        assert_eq!(manager.value(&id, start), Some(0.65));
        assert_eq!(manager.active_count(), 1);
    }

    #[test]
    fn retarget_can_reverse_direction_without_a_value_jump() {
        let start = Instant::now();
        let id = AnimationId::NotificationOpacity;
        let mut manager = AnimationManager::new();

        manager.start(id.clone(), tween(0.0, 1.0, start, 100));

        let reversal_time = start + Duration::from_millis(60);
        let before = manager.value(&id, reversal_time).unwrap();

        let after = manager.retarget(
            id.clone(),
            0.0,
            0.0,
            reversal_time,
            Duration::from_millis(100),
            Easing::EaseInOutCubic,
        );

        assert!((before - after).abs() < 1e-6);
        assert_eq!(manager.value(&id, reversal_time), Some(after));

        let later = manager
            .value(&id, reversal_time + Duration::from_millis(50))
            .unwrap();

        assert!(later < after);
    }

    #[test]
    fn cancellation_returns_current_interpolated_value() {
        let start = Instant::now();
        let id = AnimationId::NotificationOpacity;
        let mut manager = AnimationManager::new();

        manager.start(id.clone(), tween(0.0, 1.0, start, 100));

        let current = manager.cancel(&id, start + Duration::from_millis(40));

        assert!(matches!(current, Some(value) if (value - 0.4).abs() < 1e-6));
        assert!(!manager.is_active(&id));
        assert!(manager.is_empty());
        assert_eq!(manager.cancel(&id, start), None);
    }

    #[test]
    fn animations_run_independently() {
        let start = Instant::now();
        let notification = AnimationId::NotificationOpacity;
        let source = AnimationId::SourceMute("microphone".to_owned());
        let mut manager = AnimationManager::new();

        manager.start(notification.clone(), tween(0.0, 1.0, start, 100));
        manager.start(source.clone(), tween(1.0, 0.0, start, 200));

        assert_eq!(manager.active_count(), 2);

        let updates = manager.tick(start + Duration::from_millis(100));

        assert_eq!(updates.len(), 2);
        assert!(updates
            .iter()
            .any(|update| { update.id == notification && update.finished && update.value == 1.0 }));
        assert!(updates
            .iter()
            .any(|update| { update.id == source && !update.finished && update.value == 0.5 }));

        assert_eq!(manager.active_count(), 1);
        assert!(!manager.is_active(&notification));
        assert!(manager.is_active(&source));
    }

    #[test]
    fn completed_animation_is_removed_after_final_update() {
        let start = Instant::now();
        let id = AnimationId::NotificationOpacity;
        let mut manager = AnimationManager::new();

        manager.start(id.clone(), tween(0.0, 1.0, start, 50));

        let updates = manager.tick(start + Duration::from_millis(50));

        assert_eq!(updates.len(), 1);
        assert!(updates[0].finished);
        assert_eq!(updates[0].value, 1.0);
        assert!(manager.is_empty());
        assert!(!manager.is_active(&id));
    }

    #[test]
    fn zero_duration_animation_finishes_on_first_tick() {
        let start = Instant::now();
        let id = AnimationId::NotificationOpacity;
        let mut manager = AnimationManager::new();

        manager.start(id.clone(), tween(0.0, 1.0, start, 0));

        let updates = manager.tick(start);

        assert_eq!(updates.len(), 1);
        assert!(updates[0].finished);
        assert_eq!(updates[0].value, 1.0);
        assert!(manager.is_empty());
    }

    #[test]
    fn ticking_empty_manager_returns_no_updates() {
        let manager = &mut AnimationManager::new();

        assert!(manager.tick(Instant::now()).is_empty());
        assert!(manager.is_empty());
    }
}
