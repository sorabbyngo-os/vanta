use crate::render::primitives::Canvas;

use super::{card::Card, geometry::Rect};

/// Reusable rounded panel surface with an inset content area.
///
/// The surface is rendered by `Card`; padding is layout metadata and does
/// not affect the surface drawing.
pub struct Panel {
    pub surface: Card,
    pub padding: f32,
}

impl Panel {
    /// Returns the usable content bounds after applying uniform padding.
    ///
    /// Returns `None` when padding is invalid or leaves no positive content
    /// area.
    pub fn content_bounds(&self) -> Option<Rect> {
        if !self.padding.is_finite() || self.padding < 0.0 {
            return None;
        }

        Rect::new(
            self.surface.x,
            self.surface.y,
            self.surface.width,
            self.surface.height,
        )?;

        let inset = self.padding * 2.0;
        if !inset.is_finite() {
            return None;
        }

        Rect::new(
            self.surface.x + self.padding,
            self.surface.y + self.padding,
            self.surface.width - inset,
            self.surface.height - inset,
        )
    }

    /// Draws the panel surface using the shared Card renderer.
    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        self.surface.draw(canvas);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::primitives::Canvas;

    fn panel() -> Panel {
        Panel {
            surface: Card {
                x: 10.0,
                y: 20.0,
                width: 120.0,
                height: 80.0,
                radius: 16.0,
                surface_color: 0xFF28313D,
                highlight: None,
                border_color: None,
            },
            padding: 12.0,
        }
    }

    #[test]
    fn calculates_content_bounds_with_uniform_padding() {
        let bounds = panel().content_bounds().unwrap();

        assert_eq!(
            bounds,
            Rect {
                x: 22.0,
                y: 32.0,
                width: 96.0,
                height: 56.0,
            }
        );
    }

    #[test]
    fn zero_padding_preserves_surface_bounds() {
        let mut value = panel();
        value.padding = 0.0;

        assert_eq!(value.content_bounds(), Rect::new(10.0, 20.0, 120.0, 80.0));
    }

    #[test]
    fn rejects_invalid_padding() {
        let mut value = panel();
        value.padding = -1.0;
        assert!(value.content_bounds().is_none());

        let mut value = panel();
        value.padding = f32::NAN;
        assert!(value.content_bounds().is_none());

        let mut value = panel();
        value.padding = f32::INFINITY;
        assert!(value.content_bounds().is_none());
    }

    #[test]
    fn rejects_padding_that_consumes_content_area() {
        let mut value = panel();
        value.padding = 40.0;
        assert!(value.content_bounds().is_none());

        let mut value = panel();
        value.padding = 60.0;
        assert!(value.content_bounds().is_none());
    }

    #[test]
    fn rejects_padding_arithmetic_overflow() {
        let mut value = panel();
        value.padding = f32::MAX;

        assert!(value.content_bounds().is_none());
    }

    #[test]
    fn draws_the_composed_card_surface() {
        let mut pixels = vec![0u8; 64 * 48 * 4];

        let value = Panel {
            surface: Card {
                x: 8.0,
                y: 8.0,
                width: 40.0,
                height: 24.0,
                radius: 2.0,
                surface_color: 0xFF112233,
                highlight: None,
                border_color: None,
            },
            padding: 4.0,
        };

        {
            let mut canvas = Canvas::new(&mut pixels, 64, 48);
            value.draw(&mut canvas);
        }

        let index = (20 * 64 + 20) * 4;
        assert_eq!(&pixels[index..index + 4], &[0x33, 0x22, 0x11, 0xFF]);
    }
}
