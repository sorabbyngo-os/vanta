/// Validated, axis-aligned widget bounds in shell logical coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Option<Self> {
        let rect = Self {
            x,
            y,
            width,
            height,
        };

        rect.is_valid().then_some(rect)
    }

    pub fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
            && (self.x + self.width).is_finite()
            && (self.y + self.height).is_finite()
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// Uses half-open bounds: left/top inclusive, right/bottom exclusive.
    pub fn contains(self, x: f32, y: f32) -> bool {
        self.is_valid()
            && x.is_finite()
            && y.is_finite()
            && x >= self.x
            && x < self.right()
            && y >= self.y
            && y < self.bottom()
    }

    pub fn intersects(self, other: Self) -> bool {
        self.is_valid()
            && other.is_valid()
            && self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_geometry() {
        assert!(Rect::new(0.0, 0.0, 0.0, 10.0).is_none());
        assert!(Rect::new(0.0, 0.0, -1.0, 10.0).is_none());
        assert!(Rect::new(f32::NAN, 0.0, 10.0, 10.0).is_none());
        assert!(Rect::new(0.0, 0.0, f32::INFINITY, 10.0).is_none());
    }

    #[test]
    fn contains_uses_half_open_boundaries() {
        let rect = Rect::new(10.0, 20.0, 30.0, 40.0).unwrap();

        assert!(rect.contains(10.0, 20.0));
        assert!(rect.contains(39.999, 59.999));
        assert!(!rect.contains(40.0, 30.0));
        assert!(!rect.contains(20.0, 60.0));
        assert!(!rect.contains(9.999, 30.0));
    }

    #[test]
    fn rejects_non_finite_pointer_coordinates() {
        let rect = Rect::new(0.0, 0.0, 20.0, 20.0).unwrap();

        assert!(!rect.contains(f32::NAN, 5.0));
        assert!(!rect.contains(5.0, f32::INFINITY));
    }

    #[test]
    fn detects_intersection_and_separation() {
        let first = Rect::new(0.0, 0.0, 20.0, 20.0).unwrap();
        let overlap = Rect::new(10.0, 10.0, 20.0, 20.0).unwrap();
        let edge_touch = Rect::new(20.0, 0.0, 10.0, 10.0).unwrap();

        assert!(first.intersects(overlap));
        assert!(!first.intersects(edge_touch));
    }
}
