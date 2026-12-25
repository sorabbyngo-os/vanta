use crate::render::primitives::Canvas;

/// Optional inset highlight drawn above a card's surface.
pub struct CardHighlight {
    pub inset: f32,
    pub height: f32,
    pub radius: f32,
    pub color: u32,
}

/// Stateless rounded surface for cards, tiles, and grouped shell content.
///
/// Drawing order is background, optional highlight, then optional border.
pub struct Card {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub surface_color: u32,
    pub highlight: Option<CardHighlight>,
    pub border_color: Option<u32>,
}

impl Card {
    fn is_valid(&self) -> bool {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
            || !self.radius.is_finite()
            || self.width <= 0.0
            || self.height <= 0.0
            || self.radius < 0.0
            || !(self.x + self.width).is_finite()
            || !(self.y + self.height).is_finite()
        {
            return false;
        }

        if let Some(highlight) = &self.highlight {
            if !highlight.inset.is_finite()
                || !highlight.height.is_finite()
                || !highlight.radius.is_finite()
                || highlight.inset < 0.0
                || highlight.height <= 0.0
                || highlight.radius < 0.0
                || highlight.inset * 2.0 >= self.width
                || highlight.inset + highlight.height > self.height
                || !(self.x + highlight.inset).is_finite()
                || !(self.y + highlight.inset).is_finite()
            {
                return false;
            }
        }

        true
    }

    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        if !self.is_valid() {
            return;
        }

        canvas.rounded_rect_f(
            self.x,
            self.y,
            self.width,
            self.height,
            self.radius,
            self.surface_color,
        );

        if let Some(highlight) = &self.highlight {
            canvas.rounded_rect_f(
                self.x + highlight.inset,
                self.y + highlight.inset,
                self.width - highlight.inset * 2.0,
                highlight.height,
                highlight.radius,
                highlight.color,
            );
        }

        if let Some(color) = self.border_color {
            canvas.rounded_rect_f(self.x, self.y, self.width, self.height, self.radius, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> Card {
        Card {
            x: 10.0,
            y: 20.0,
            width: 120.0,
            height: 60.0,
            radius: 14.0,
            surface_color: 0xB8323944,
            highlight: Some(CardHighlight {
                inset: 1.0,
                height: 1.2,
                radius: 0.6,
                color: 0x35FFFFFF,
            }),
            border_color: Some(0x557F8B9C),
        }
    }

    #[test]
    fn accepts_valid_geometry() {
        assert!(card().is_valid());
    }

    #[test]
    fn rejects_non_finite_geometry() {
        let mut value = card();
        value.x = f32::NAN;
        assert!(!value.is_valid());

        let mut value = card();
        value.y = f32::INFINITY;
        assert!(!value.is_valid());

        let mut value = card();
        value.radius = f32::NAN;
        assert!(!value.is_valid());
    }

    #[test]
    fn rejects_invalid_dimensions_and_radius() {
        let mut value = card();
        value.width = 0.0;
        assert!(!value.is_valid());

        let mut value = card();
        value.height = -1.0;
        assert!(!value.is_valid());

        let mut value = card();
        value.radius = -1.0;
        assert!(!value.is_valid());
    }

    #[test]
    fn rejects_coordinate_overflow() {
        let mut value = card();
        value.x = f32::MAX;
        value.width = f32::MAX;
        assert!(!value.is_valid());
    }

    #[test]
    fn rejects_invalid_highlight_geometry() {
        let mut value = card();
        value.highlight.as_mut().unwrap().inset = f32::NAN;
        assert!(!value.is_valid());

        let mut value = card();
        value.highlight.as_mut().unwrap().height = 0.0;
        assert!(!value.is_valid());

        let mut value = card();
        value.highlight.as_mut().unwrap().inset = 61.0;
        assert!(!value.is_valid());

        let mut value = card();
        value.highlight.as_mut().unwrap().height = 61.0;
        assert!(!value.is_valid());
    }

    #[test]
    fn draws_surface_and_highlight_into_bgra_buffer() {
        let mut pixels = vec![0u8; 64 * 48 * 4];

        let value = Card {
            x: 8.0,
            y: 8.0,
            width: 40.0,
            height: 24.0,
            radius: 3.0,
            surface_color: 0xFF112233,
            highlight: Some(CardHighlight {
                inset: 1.0,
                height: 2.0,
                radius: 0.0,
                color: 0xFFFFFFFF,
            }),
            border_color: None,
        };

        {
            let mut canvas = Canvas::new(&mut pixels, 64, 48);
            value.draw(&mut canvas);
        }

        let pixel = |x: usize, y: usize| {
            let index = (y * 64 + x) * 4;
            &pixels[index..index + 4]
        };

        assert_eq!(pixel(20, 20), &[0x33, 0x22, 0x11, 0xFF]);
        assert_eq!(pixel(20, 9), &[0xFF, 0xFF, 0xFF, 0xFF]);
        assert_eq!(pixel(2, 2), &[0, 0, 0, 0]);
    }

    #[test]
    fn draws_surface_without_optional_decoration() {
        let mut pixels = vec![0u8; 32 * 32 * 4];

        let value = Card {
            x: 4.0,
            y: 4.0,
            width: 24.0,
            height: 24.0,
            radius: 2.0,
            surface_color: 0xFF445566,
            highlight: None,
            border_color: None,
        };

        {
            let mut canvas = Canvas::new(&mut pixels, 32, 32);
            value.draw(&mut canvas);
        }

        let index = (16 * 32 + 16) * 4;
        assert_eq!(&pixels[index..index + 4], &[0x66, 0x55, 0x44, 0xFF]);
    }
}
