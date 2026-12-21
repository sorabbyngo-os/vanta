use std::collections::HashMap;
use std::time::Instant;

use super::Tween;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AnimationId {
    NotificationOpacity,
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

    pub fn start(&mut self, id: AnimationId, tween: Tween) {
        self.animations.insert(id, tween);
    }

    pub fn cancel(&mut self, id: &AnimationId) -> Option<f32> {
        self.animations.remove(id).map(|tween| tween.target())
    }

    pub fn value(&self, id: &AnimationId, now: Instant) -> Option<f32> {
        self.animations.get(id).map(|tween| tween.value(now))
    }

    pub fn is_active(&self, id: &AnimationId) -> bool {
        self.animations.contains_key(id)
    }

    pub fn is_empty(&self) -> bool {
        self.animations.is_empty()
    }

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
