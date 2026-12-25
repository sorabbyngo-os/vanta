use super::geometry::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractionState {
    Normal,
    Hovered,
    Pressed,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InteractionUpdate {
    pub state: InteractionState,
    pub changed: bool,
    pub activated: bool,
}

/// Pointer interaction state shared by buttons, tiles, and other clickable
/// widgets. Coordinates use the same logical space as the widget bounds.
#[derive(Debug, Clone, Copy)]
pub struct WidgetInteraction {
    bounds: Rect,
    hovered: bool,
    pointer_down: bool,
    disabled: bool,
}

impl WidgetInteraction {
    pub fn new(bounds: Rect) -> Self {
        Self {
            bounds,
            hovered: false,
            pointer_down: false,
            disabled: false,
        }
    }

    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    pub fn set_bounds(&mut self, bounds: Rect) -> InteractionUpdate {
        let before = self.state();
        self.bounds = bounds;

        // Geometry changes invalidate the previous pointer sequence.
        // The next pointer event will establish hover against the new bounds.
        self.hovered = false;
        self.pointer_down = false;

        self.update(before, false)
    }

    pub fn set_disabled(&mut self, disabled: bool) -> InteractionUpdate {
        let before = self.state();
        self.disabled = disabled;

        if disabled {
            self.hovered = false;
            self.pointer_down = false;
        }

        self.update(before, false)
    }

    pub fn pointer_move(&mut self, x: f32, y: f32) -> InteractionUpdate {
        let before = self.state();

        if !self.disabled {
            self.hovered = self.bounds.contains(x, y);
        }

        self.update(before, false)
    }

    pub fn pointer_down(&mut self, x: f32, y: f32) -> InteractionUpdate {
        let before = self.state();

        if !self.disabled {
            self.hovered = self.bounds.contains(x, y);
            self.pointer_down = self.hovered;
        }

        self.update(before, false)
    }

    /// Activation occurs only when a press begun inside is released inside.
    pub fn pointer_up(&mut self, x: f32, y: f32) -> InteractionUpdate {
        let before = self.state();
        let inside = self.bounds.contains(x, y);
        let activated = !self.disabled && self.pointer_down && inside;

        self.pointer_down = false;
        self.hovered = !self.disabled && inside;

        self.update(before, activated)
    }

    /// Leaving the widget removes hover but preserves an active pointer press.
    /// A subsequent release outside cancels activation.
    pub fn pointer_leave(&mut self) -> InteractionUpdate {
        let before = self.state();
        self.hovered = false;
        self.update(before, false)
    }

    pub fn state(&self) -> InteractionState {
        if self.disabled {
            InteractionState::Disabled
        } else if self.pointer_down && self.hovered {
            InteractionState::Pressed
        } else if self.hovered {
            InteractionState::Hovered
        } else {
            InteractionState::Normal
        }
    }

    fn update(&self, before: InteractionState, activated: bool) -> InteractionUpdate {
        let state = self.state();

        InteractionUpdate {
            state,
            changed: before != state,
            activated,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interaction() -> WidgetInteraction {
        WidgetInteraction::new(Rect::new(10.0, 10.0, 100.0, 40.0).unwrap())
    }

    #[test]
    fn pointer_motion_enters_and_leaves_widget() {
        let mut widget = interaction();

        let entered = widget.pointer_move(20.0, 20.0);
        assert_eq!(entered.state, InteractionState::Hovered);
        assert!(entered.changed);

        let left = widget.pointer_move(200.0, 20.0);
        assert_eq!(left.state, InteractionState::Normal);
        assert!(left.changed);
    }

    #[test]
    fn press_and_release_inside_activates_once() {
        let mut widget = interaction();

        let pressed = widget.pointer_down(20.0, 20.0);
        assert_eq!(pressed.state, InteractionState::Pressed);
        assert!(!pressed.activated);

        let released = widget.pointer_up(20.0, 20.0);
        assert_eq!(released.state, InteractionState::Hovered);
        assert!(released.activated);
    }

    #[test]
    fn release_outside_cancels_activation() {
        let mut widget = interaction();

        widget.pointer_down(20.0, 20.0);
        let released = widget.pointer_up(150.0, 20.0);

        assert_eq!(released.state, InteractionState::Normal);
        assert!(!released.activated);
    }

    #[test]
    fn leaving_during_press_does_not_activate_on_release() {
        let mut widget = interaction();

        widget.pointer_down(20.0, 20.0);
        assert_eq!(widget.pointer_leave().state, InteractionState::Normal);

        let released = widget.pointer_up(150.0, 20.0);
        assert!(!released.activated);
        assert_eq!(released.state, InteractionState::Normal);
    }

    #[test]
    fn changing_bounds_cancels_hover_and_active_press() {
        let mut widget = interaction();

        widget.pointer_move(20.0, 20.0);
        assert_eq!(widget.state(), InteractionState::Hovered);

        widget.pointer_down(20.0, 20.0);
        assert_eq!(widget.state(), InteractionState::Pressed);

        let moved = Rect::new(200.0, 200.0, 100.0, 40.0).unwrap();
        let update = widget.set_bounds(moved);

        assert_eq!(update.state, InteractionState::Normal);
        assert!(update.changed);

        let released = widget.pointer_up(220.0, 220.0);
        assert!(!released.activated);
        assert_eq!(released.state, InteractionState::Hovered);
    }

    #[test]
    fn disabled_widget_ignores_pointer_events() {
        let mut widget = interaction();

        assert_eq!(widget.set_disabled(true).state, InteractionState::Disabled);

        let pressed = widget.pointer_down(20.0, 20.0);
        let released = widget.pointer_up(20.0, 20.0);

        assert_eq!(pressed.state, InteractionState::Disabled);
        assert_eq!(released.state, InteractionState::Disabled);
        assert!(!released.activated);
    }

    #[test]
    fn re_enabling_widget_restores_normal_interaction() {
        let mut widget = interaction();

        widget.set_disabled(true);
        let enabled = widget.set_disabled(false);

        assert_eq!(enabled.state, InteractionState::Normal);
        assert!(enabled.changed);

        assert_eq!(
            widget.pointer_move(20.0, 20.0).state,
            InteractionState::Hovered
        );
    }
}
