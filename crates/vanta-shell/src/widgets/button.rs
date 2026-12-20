use crate::render::primitives::Canvas;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonState {
    Normal,
    Hovered,
    Pressed,
    Active,
    Disabled,
}

/// Stateless rounded button surface. Text and interaction remain the
/// responsibility of the caller.
pub struct Button {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub state: ButtonState,
    pub normal_color: u32,
    pub hovered_color: u32,
    pub pressed_color: u32,
    pub active_color: u32,
    pub disabled_color: u32,
}

impl Button {
    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
            || !self.radius.is_finite()
            || self.width <= 0.0
            || self.height <= 0.0
            || self.radius < 0.0
        {
            return;
        }

        canvas.rounded_rect_f(
            self.x,
            self.y,
            self.width,
            self.height,
            self.radius,
            self.surface_color(),
        );
    }

    pub fn surface_color(&self) -> u32 {
        match self.state {
            ButtonState::Normal => self.normal_color,
            ButtonState::Hovered => self.hovered_color,
            ButtonState::Pressed => self.pressed_color,
            ButtonState::Active => self.active_color,
            ButtonState::Disabled => self.disabled_color,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(state: ButtonState) -> Button {
        Button {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 40.0,
            radius: 12.0,
            state,
            normal_color: 1,
            hovered_color: 2,
            pressed_color: 3,
            active_color: 4,
            disabled_color: 5,
        }
    }

    #[test]
    fn selects_surface_color_for_each_state() {
        for (state, expected) in [
            (ButtonState::Normal, 1),
            (ButtonState::Hovered, 2),
            (ButtonState::Pressed, 3),
            (ButtonState::Active, 4),
            (ButtonState::Disabled, 5),
        ] {
            assert_eq!(button(state).surface_color(), expected);
        }
    }
}
