use crate::render::primitives::Canvas;

/// Rendering profile for the slider's visual treatment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliderStyle {
    /// Compact track and layered thumb used in the main quick-settings panel.
    Standard,
    /// Thicker track for the main output-volume control.
    OutputVolume,
    /// Taller track and larger layered thumb used by expanded brightness.
    Brightness,
    /// Five-pixel track with a single white thumb used by system master.
    Master,
    /// Five-pixel track with a compact white thumb used by audio devices.
    Device,
}

/// Stateless horizontal slider renderer. Value changes, pointer handling,
/// hit-testing, and accessibility remain the responsibility of the caller.
pub struct Slider {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub value: u32,
    pub max: u32,
    pub accent_color: u32,
    pub style: SliderStyle,
}

impl Slider {
    /// Returns the normalized slider position, clamped to the valid range.
    pub fn normalized_position(&self) -> f32 {
        if self.max == 0 {
            return 0.0;
        }

        self.value.min(self.max) as f32 / self.max as f32
    }

    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || self.width <= 0.0
            || self.max == 0
        {
            return;
        }

        let fraction = self.normalized_position();
        let thumb = self.x + self.width * fraction;

        match self.style {
            SliderStyle::Standard => {
                canvas.rounded_rect_f(self.x, self.y, self.width, 4.0, 2.0, 0xFF252D38);
                canvas.rounded_rect_f(self.x, self.y + 1.0, self.width, 1.0, 0.5, 0x35FFFFFF);
                canvas.rounded_rect_f(
                    self.x,
                    self.y,
                    self.width * fraction,
                    4.0,
                    2.0,
                    self.accent_color,
                );
                canvas.rounded_rect_f(thumb - 6.0, self.y - 5.0, 12.0, 14.0, 6.0, 0x604A91D0);
                canvas.rounded_rect_f(thumb - 4.0, self.y - 4.0, 8.0, 12.0, 4.0, 0xFFFFFFFF);
                canvas.rounded_rect_f(thumb - 3.0, self.y - 2.0, 6.0, 1.0, 0.5, 0x55FFFFFF);
            }
            SliderStyle::OutputVolume => {
                canvas.rounded_rect_f(self.x, self.y, self.width, 5.0, 2.5, 0xFF252D38);
                canvas.rounded_rect_f(
                    self.x,
                    self.y,
                    self.width * fraction,
                    5.0,
                    2.5,
                    self.accent_color,
                );
                canvas.rounded_rect_f(thumb - 5.0, self.y - 4.0, 10.0, 13.0, 5.0, 0x304A91D0);
                canvas.rounded_rect_f(thumb - 4.0, self.y - 3.0, 8.0, 11.0, 4.0, 0xFFFFFFFF);
            }
            SliderStyle::Brightness => {
                canvas.rounded_rect_f(self.x, self.y, self.width, 7.0, 3.5, 0xFF252D38);
                canvas.rounded_rect_f(self.x, self.y + 1.0, self.width, 1.0, 0.5, 0x35FFFFFF);
                canvas.rounded_rect_f(
                    self.x,
                    self.y,
                    self.width * fraction,
                    7.0,
                    3.5,
                    self.accent_color,
                );
                canvas.rounded_rect_f(thumb - 8.0, self.y - 6.0, 16.0, 19.0, 8.0, 0x604A91D0);
                canvas.rounded_rect_f(thumb - 6.0, self.y - 5.0, 12.0, 17.0, 6.0, 0xFFFFFFFF);
                canvas.rounded_rect_f(thumb - 4.0, self.y - 3.0, 8.0, 2.0, 1.0, 0x55FFFFFF);
            }
            SliderStyle::Master => {
                canvas.rounded_rect_f(self.x, self.y, self.width, 5.0, 2.5, 0xFF252D38);
                canvas.rounded_rect_f(
                    self.x,
                    self.y,
                    self.width * fraction,
                    5.0,
                    2.5,
                    self.accent_color,
                );
                canvas.rounded_rect_f(thumb - 6.0, self.y - 5.0, 12.0, 15.0, 6.0, 0xFFFFFFFF);
            }
            SliderStyle::Device => {
                canvas.rounded_rect_f(self.x, self.y, self.width, 5.0, 2.5, 0xFF252D38);
                canvas.rounded_rect_f(
                    self.x,
                    self.y,
                    self.width * fraction,
                    5.0,
                    2.5,
                    self.accent_color,
                );
                canvas.rounded_rect_f(thumb - 5.0, self.y - 5.0, 10.0, 15.0, 5.0, 0xFFFFFFFF);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slider(value: u32, max: u32) -> Slider {
        Slider {
            x: 44.0,
            y: 191.0,
            width: 288.0,
            value,
            max,
            accent_color: 0xFF4488CC,
            style: SliderStyle::Standard,
        }
    }

    #[test]
    fn normalized_position_handles_zero_midpoint_and_maximum() {
        assert_eq!(slider(0, 100).normalized_position(), 0.0);
        assert_eq!(slider(50, 100).normalized_position(), 0.5);
        assert_eq!(slider(100, 100).normalized_position(), 1.0);
    }

    #[test]
    fn normalized_position_clamps_values_above_maximum() {
        assert_eq!(slider(180, 150).normalized_position(), 1.0);
    }

    #[test]
    fn normalized_position_handles_zero_maximum() {
        assert_eq!(slider(50, 0).normalized_position(), 0.0);
    }
}
