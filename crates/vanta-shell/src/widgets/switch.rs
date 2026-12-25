use crate::render::primitives::Canvas;

/// Stateless switch renderer. The owning UI supplies the animated position
/// and colors; interaction and device state remain outside the widget.
pub struct Switch {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// 0.0 is off; 1.0 is on.
    pub position: f32,
    pub track_color: u32,
    pub thumb_color: u32,
}

impl Switch {
    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.position.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
            || self.width <= 0.0
            || self.height <= 4.0
            || !(self.x + self.width).is_finite()
            || !(self.y + self.height).is_finite()
        {
            return;
        }

        let position = self.position.clamp(0.0, 1.0);
        let thumb_size = (self.height - 4.0).max(0.0).min(self.width);
        let inset = (self.height - thumb_size) * 0.5;
        let travel = (self.width - thumb_size - inset * 2.0).max(0.0);

        canvas.rounded_rect_f(
            self.x,
            self.y,
            self.width,
            self.height,
            self.height * 0.5,
            self.track_color,
        );

        let thumb_x = self.x + inset + travel * position;
        canvas.rounded_rect_f(
            thumb_x,
            self.y + inset,
            thumb_size,
            thumb_size,
            thumb_size * 0.5,
            self.thumb_color,
        );
    }
}
