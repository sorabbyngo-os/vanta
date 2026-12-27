use super::primitives::Canvas;
use ab_glyph::{point, Font, FontArc, ScaleFont};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const PRIMARY_FONT_PATH: &str = "/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf";
const GLYPH_CACHE_LIMIT: usize = 2048;
const UI_FONT_SCALE: f32 = 1.10;

type GlyphKey = (u16, u32, u32, u32);

struct GlyphBitmap {
    pixels: Vec<(i32, i32, f32)>,
}

struct GlyphCache {
    entries: HashMap<GlyphKey, Arc<GlyphBitmap>>,
    insertion_order: VecDeque<GlyphKey>,
}

impl GlyphCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            insertion_order: VecDeque::new(),
        }
    }

    fn get(&self, key: &GlyphKey) -> Option<Arc<GlyphBitmap>> {
        self.entries.get(key).cloned()
    }

    fn insert(&mut self, key: GlyphKey, bitmap: GlyphBitmap) -> Arc<GlyphBitmap> {
        if let Some(existing) = self.entries.get(&key) {
            return Arc::clone(existing);
        }

        while self.entries.len() >= GLYPH_CACHE_LIMIT {
            if let Some(oldest) = self.insertion_order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }

        let bitmap = Arc::new(bitmap);
        self.entries.insert(key, Arc::clone(&bitmap));
        self.insertion_order.push_back(key);
        bitmap
    }
}

/// Scalable system-font renderer for Vanta's software-composited surfaces.
pub struct FontRenderer {
    font: FontArc,
    glyph_cache: Mutex<GlyphCache>,
    draw_calls: AtomicU64,
    draw_time_ns: AtomicU64,
}

impl FontRenderer {
    /// Load the desktop's primary UI font once and retain it for subsequent frames.
    pub fn load() -> Result<Self, String> {
        let data = std::fs::read(PRIMARY_FONT_PATH)
            .map_err(|error| format!("failed to read {PRIMARY_FONT_PATH}: {error}"))?;
        let font = FontArc::try_from_vec(data)
            .map_err(|_| format!("invalid or unsupported font file: {PRIMARY_FONT_PATH}"))?;

        Ok(Self {
            font,
            glyph_cache: Mutex::new(GlyphCache::new()),
            draw_calls: AtomicU64::new(0),
            draw_time_ns: AtomicU64::new(0),
        })
    }

    /// Draw text at the supplied baseline using antialiased glyph coverage.
    /// Coordinates and font size are in logical surface pixels.
    /// Color format: 0xAARRGGBB.
    pub fn draw_text(
        &self,
        canvas: &mut Canvas<'_>,
        x: f32,
        baseline: f32,
        text: &str,
        color: u32,
        size: f32,
    ) {
        let started = Instant::now();

        let size = (size * UI_FONT_SCALE).max(1.0);
        let scaled = self.font.as_scaled(size);
        let mut cursor_x = x;
        let mut previous_glyph = None;

        for character in text.chars() {
            let glyph_id = scaled.glyph_id(character);

            if let Some(previous) = previous_glyph {
                cursor_x += scaled.kern(previous, glyph_id);
            }

            let base_x = cursor_x.floor() as i32;
            let base_y = baseline.floor() as i32;
            let key = (
                glyph_id.0,
                size.to_bits(),
                (cursor_x - base_x as f32).to_bits(),
                (baseline - base_y as f32).to_bits(),
            );

            let cached = {
                let cache = self
                    .glyph_cache
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                cache.get(&key)
            };

            let bitmap = if let Some(bitmap) = cached {
                Some(bitmap)
            } else {
                let glyph = glyph_id.with_scale_and_position(size, point(cursor_x, baseline));

                self.font.outline_glyph(glyph).map(|outlined| {
                    let bounds = outlined.px_bounds();
                    let origin_x = bounds.min.x.floor() as i32 - base_x;
                    let origin_y = bounds.min.y.floor() as i32 - base_y;
                    let mut pixels = Vec::new();

                    outlined.draw(|glyph_x, glyph_y, coverage| {
                        if coverage > 0.0 {
                            pixels.push((
                                origin_x + glyph_x as i32,
                                origin_y + glyph_y as i32,
                                coverage,
                            ));
                        }
                    });

                    let mut cache = self
                        .glyph_cache
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    cache.insert(key, GlyphBitmap { pixels })
                })
            };

            if let Some(bitmap) = bitmap {
                for &(pixel_x, pixel_y, coverage) in &bitmap.pixels {
                    canvas.blend_coverage(base_x + pixel_x, base_y + pixel_y, color, coverage);
                }
            }

            cursor_x += scaled.h_advance(glyph_id);
            previous_glyph = Some(glyph_id);
        }

        self.draw_calls.fetch_add(1, Ordering::Relaxed);
        self.draw_time_ns
            .fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }

    pub fn take_draw_metrics(&self) -> (u64, u64) {
        (
            self.draw_calls.swap(0, Ordering::Relaxed),
            self.draw_time_ns.swap(0, Ordering::Relaxed),
        )
    }

    /// Measure a single line with the same advances and kerning used to draw it.
    pub fn text_width(&self, text: &str, size: f32) -> f32 {
        let scaled = self.font.as_scaled((size * UI_FONT_SCALE).max(1.0));
        let mut width = 0.0;
        let mut previous_glyph = None;

        for character in text.chars() {
            let glyph_id = scaled.glyph_id(character);

            if let Some(previous) = previous_glyph {
                width += scaled.kern(previous, glyph_id);
            }

            width += scaled.h_advance(glyph_id);
            previous_glyph = Some(glyph_id);
        }

        width
    }
}
