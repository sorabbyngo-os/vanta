use std::time::Instant;

pub struct Canvas<'a> {
    pixels: &'a mut [u8],
    width: u32,
    height: u32,
    profile_enabled: bool,
    primitive_profile: [u64; 6],
}

impl<'a> Canvas<'a> {
    pub fn new(pixels: &'a mut [u8], width: u32, height: u32) -> Self {
        Self {
            pixels,
            width,
            height,
            profile_enabled: false,
            primitive_profile: [0; 6],
        }
    }

    pub fn new_profiled(pixels: &'a mut [u8], width: u32, height: u32) -> Self {
        let mut canvas = Self::new(pixels, width, height);
        canvas.profile_enabled = true;
        canvas
    }

    pub fn take_profile(&mut self) -> [u64; 6] {
        std::mem::take(&mut self.primitive_profile)
    }

    /// Multiplies premultiplied BGRA color and alpha by a uniform opacity.
    pub fn multiply_opacity(&mut self, opacity: f32) {
        if !opacity.is_finite() || opacity >= 1.0 {
            return;
        }

        if opacity <= 0.0 {
            self.pixels.fill(0);
            return;
        }

        for pixel in self.pixels.chunks_exact_mut(4) {
            for channel in pixel {
                *channel = (*channel as f32 * opacity).round() as u8;
            }
        }
    }

    pub fn clear(&mut self, color: u32) {
        // Transparent clears are common for layer-shell surfaces. Use the
        // optimized slice fill instead of writing four bytes per pixel.
        if color == 0 {
            self.pixels.fill(0);
            return;
        }

        let alpha = ((color >> 24) & 0xFF) as u32;
        let red = ((color >> 16) & 0xFF) as u32;
        let green = ((color >> 8) & 0xFF) as u32;
        let blue = (color & 0xFF) as u32;

        let premultiply = |channel: u32| ((channel * alpha + 127) / 255) as u8;

        let pixel = [
            premultiply(blue),
            premultiply(green),
            premultiply(red),
            alpha as u8,
        ];

        for destination in self.pixels.chunks_exact_mut(4) {
            destination.copy_from_slice(&pixel);
        }
    }

    /// Copies premultiplied BGRA pixels without alpha compositing.
    /// Intended for cached pixels copied into a freshly cleared canvas.
    pub fn copy_pixels(
        &mut self,
        source: &[u8],
        source_width: u32,
        source_height: u32,
        x: u32,
        y: u32,
    ) {
        if source_width == 0 || source_height == 0 || x >= self.width || y >= self.height {
            return;
        }

        let Some(source_stride) = (source_width as usize).checked_mul(4) else {
            return;
        };
        let Some(source_len) = source_stride.checked_mul(source_height as usize) else {
            return;
        };

        if source.len() < source_len {
            return;
        }

        let copy_width = source_width.min(self.width - x) as usize;
        let copy_height = source_height.min(self.height - y) as usize;
        let Some(copy_bytes) = copy_width.checked_mul(4) else {
            return;
        };
        let destination_stride = (self.width as usize).saturating_mul(4);

        for row in 0..copy_height {
            let source_start = row * source_stride;
            let destination_start = (y as usize + row) * destination_stride + x as usize * 4;

            let source_end = source_start + copy_bytes;
            let destination_end = destination_start + copy_bytes;

            let Some(source_row) = source.get(source_start..source_end) else {
                return;
            };
            let Some(destination_row) = self.pixels.get_mut(destination_start..destination_end)
            else {
                return;
            };

            destination_row.copy_from_slice(source_row);
        }
    }

    /// Draw a clipped, antialiased tiny-skia path onto the premultiplied BGRA canvas.
    /// The temporary pixmap is limited to the supplied clip rectangle.
    pub fn draw_path(
        &mut self,
        path: &tiny_skia::Path,
        color: u32,
        stroke_width: Option<f32>,
        clip: (u32, u32, u32, u32),
    ) {
        let (x, y, width, height) = clip;
        if width == 0 || height == 0 || x >= self.width || y >= self.height {
            return;
        }

        let width = width.min(self.width - x);
        let height = height.min(self.height - y);

        let Some(mut pixmap) = tiny_skia::Pixmap::new(width, height) else {
            return;
        };

        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(
            ((color >> 16) & 0xFF) as u8,
            ((color >> 8) & 0xFF) as u8,
            (color & 0xFF) as u8,
            ((color >> 24) & 0xFF) as u8,
        );
        paint.anti_alias = true;

        let transform = tiny_skia::Transform::from_translate(-(x as f32), -(y as f32));

        if let Some(line_width) = stroke_width {
            let stroke = tiny_skia::Stroke {
                width: line_width.max(0.1),
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..tiny_skia::Stroke::default()
            };
            pixmap.stroke_path(path, &paint, &stroke, transform, None);
        } else {
            pixmap.fill_path(path, &paint, tiny_skia::FillRule::Winding, transform, None);
        }

        for (pixel_index, source) in pixmap.data().chunks_exact(4).enumerate() {
            let source_alpha = source[3] as u32;
            if source_alpha == 0 {
                continue;
            }

            let local_x = pixel_index as u32 % width;
            let local_y = pixel_index as u32 / width;
            let index = (((y + local_y) * self.width + x + local_x) * 4) as usize;
            if index + 3 >= self.pixels.len() {
                continue;
            }

            let inverse = 255 - source_alpha;
            self.pixels[index] = (source[2] as u32
                + (self.pixels[index] as u32 * inverse + 127) / 255)
                .min(255) as u8;
            self.pixels[index + 1] = (source[1] as u32
                + (self.pixels[index + 1] as u32 * inverse + 127) / 255)
                .min(255) as u8;
            self.pixels[index + 2] = (source[0] as u32
                + (self.pixels[index + 2] as u32 * inverse + 127) / 255)
                .min(255) as u8;
            self.pixels[index + 3] = (source_alpha
                + (self.pixels[index + 3] as u32 * inverse + 127) / 255)
                .min(255) as u8;
        }
    }

    pub fn fill_rect(&mut self, x: u32, y: u32, width: u32, height: u32, color: u32) {
        let right = x.saturating_add(width).min(self.width);
        let bottom = y.saturating_add(height).min(self.height);

        for py in y.min(self.height)..bottom {
            for px in x.min(self.width)..right {
                self.blend_pixel(px, py, color);
            }
        }
    }

    pub fn rounded_rect(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        radius: u32,
        color: u32,
    ) {
        if width == 0 || height == 0 || x >= self.width || y >= self.height {
            return;
        }

        let visible_width = width.min(self.width - x);
        let visible_height = height.min(self.height - y);

        if visible_width == 0 || visible_height == 0 {
            return;
        }

        let radius = radius.min(width / 2).min(height / 2);

        if radius == 0 {
            self.fill_rect(x, y, visible_width, visible_height, color);
            return;
        }

        let Some(mut pixmap) = tiny_skia::Pixmap::new(visible_width, visible_height) else {
            return;
        };

        let left = 0.0_f32;
        let top = 0.0_f32;
        let right = width as f32;
        let bottom = height as f32;
        let radius = radius as f32;
        let tangent = radius * 0.552_284_8;

        let mut builder = tiny_skia::PathBuilder::new();

        builder.move_to(left + radius, top);
        builder.line_to(right - radius, top);
        builder.cubic_to(
            right - radius + tangent,
            top,
            right,
            top + radius - tangent,
            right,
            top + radius,
        );
        builder.line_to(right, bottom - radius);
        builder.cubic_to(
            right,
            bottom - radius + tangent,
            right - radius + tangent,
            bottom,
            right - radius,
            bottom,
        );
        builder.line_to(left + radius, bottom);
        builder.cubic_to(
            left + radius - tangent,
            bottom,
            left,
            bottom - radius + tangent,
            left,
            bottom - radius,
        );
        builder.line_to(left, top + radius);
        builder.cubic_to(
            left,
            top + radius - tangent,
            left + radius - tangent,
            top,
            left + radius,
            top,
        );
        builder.close();

        let Some(path) = builder.finish() else {
            return;
        };

        let alpha = ((color >> 24) & 0xFF) as u8;
        let red = ((color >> 16) & 0xFF) as u8;
        let green = ((color >> 8) & 0xFF) as u8;
        let blue = (color & 0xFF) as u8;

        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(red, green, blue, alpha);
        paint.anti_alias = true;

        pixmap.fill_path(
            &path,
            &paint,
            tiny_skia::FillRule::Winding,
            tiny_skia::Transform::identity(),
            None,
        );

        for (pixel_index, source_pixel) in pixmap.data().chunks_exact(4).enumerate() {
            let source_red = source_pixel[0] as u32;
            let source_green = source_pixel[1] as u32;
            let source_blue = source_pixel[2] as u32;
            let source_alpha = source_pixel[3] as u32;

            if source_alpha == 0 {
                continue;
            }

            let local_x = pixel_index as u32 % visible_width;
            let local_y = pixel_index as u32 / visible_width;
            let destination_index = (((y + local_y) * self.width + (x + local_x)) * 4) as usize;

            if destination_index + 3 >= self.pixels.len() {
                continue;
            }

            let inverse = 255 - source_alpha;

            let destination_blue = self.pixels[destination_index] as u32;
            let destination_green = self.pixels[destination_index + 1] as u32;
            let destination_red = self.pixels[destination_index + 2] as u32;
            let destination_alpha = self.pixels[destination_index + 3] as u32;

            self.pixels[destination_index] =
                (source_blue + (destination_blue * inverse + 127) / 255).min(255) as u8;
            self.pixels[destination_index + 1] =
                (source_green + (destination_green * inverse + 127) / 255).min(255) as u8;
            self.pixels[destination_index + 2] =
                (source_red + (destination_red * inverse + 127) / 255).min(255) as u8;
            self.pixels[destination_index + 3] =
                (source_alpha + (destination_alpha * inverse + 127) / 255).min(255) as u8;
        }
    }

    /// Blend an antialiased coverage sample into the premultiplied BGRA canvas.
    pub fn blend_coverage(&mut self, x: i32, y: i32, color: u32, coverage: f32) {
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return;
        }

        let coverage = coverage.clamp(0.0, 1.0);
        if coverage <= 0.0 {
            return;
        }

        let alpha = ((color >> 24) & 0xFF) as f32;
        let effective_alpha = (alpha * coverage).round() as u32;

        if effective_alpha == 0 {
            return;
        }

        let covered_color = (color & 0x00FF_FFFF) | (effective_alpha << 24);
        self.blend_pixel(x as u32, y as u32, covered_color);
    }

    /// Draw an axis-aligned rectangle with fractional coordinates.
    /// Coverage is calculated per pixel, preserving antialiased edges.
    pub fn fill_rect_f(&mut self, x: f32, y: f32, width: f32, height: f32, color: u32) {
        if !self.profile_enabled {
            return self.fill_rect_f_impl(x, y, width, height, color);
        }
        let started = Instant::now();
        self.fill_rect_f_impl(x, y, width, height, color);
        self.primitive_profile[0] += 1;
        self.primitive_profile[1] += started.elapsed().as_nanos() as u64;
    }

    fn fill_rect_f_impl(&mut self, x: f32, y: f32, width: f32, height: f32, color: u32) {
        if !x.is_finite()
            || !y.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
        {
            return;
        }

        let right = x + width;
        let bottom = y + height;

        if right <= 0.0 || bottom <= 0.0 || x >= self.width as f32 || y >= self.height as f32 {
            return;
        }

        let start_x = x.floor().max(0.0) as u32;
        let start_y = y.floor().max(0.0) as u32;
        let end_x = right.ceil().min(self.width as f32) as u32;
        let end_y = bottom.ceil().min(self.height as f32) as u32;

        for py in start_y..end_y {
            let coverage_y = (bottom.min(py as f32 + 1.0) - y.max(py as f32)).clamp(0.0, 1.0);

            for px in start_x..end_x {
                let coverage_x = (right.min(px as f32 + 1.0) - x.max(px as f32)).clamp(0.0, 1.0);

                self.blend_coverage(px as i32, py as i32, color, coverage_x * coverage_y);
            }
        }
    }

    /// Draw a rounded rectangle using fractional geometry and 4x4 coverage
    /// sampling. This avoids temporary pixmap allocations for individual shapes.
    /// Draw a rounded rectangle using fast interior blending and 4x4
    /// coverage sampling only for boundary pixels.
    pub fn rounded_rect_f(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        radius: f32,
        color: u32,
    ) {
        if !self.profile_enabled {
            return self.rounded_rect_f_impl(x, y, width, height, radius, color);
        }
        let started = Instant::now();
        self.rounded_rect_f_impl(x, y, width, height, radius, color);
        self.primitive_profile[2] += 1;
        self.primitive_profile[3] += started.elapsed().as_nanos() as u64;
    }

    fn rounded_rect_f_impl(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        radius: f32,
        color: u32,
    ) {
        if !x.is_finite()
            || !y.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || !radius.is_finite()
            || width <= 0.0
            || height <= 0.0
        {
            return;
        }

        let right = x + width;
        let bottom = y + height;

        if right <= 0.0 || bottom <= 0.0 || x >= self.width as f32 || y >= self.height as f32 {
            return;
        }

        let radius = radius.max(0.0).min(width * 0.5).min(height * 0.5);

        if radius <= f32::EPSILON {
            self.fill_rect_f(x, y, width, height, color);
            return;
        }

        let start_x = x.floor().max(0.0) as u32;
        let start_y = y.floor().max(0.0) as u32;
        let end_x = right.ceil().min(self.width as f32) as u32;
        let end_y = bottom.ceil().min(self.height as f32) as u32;

        const SAMPLE_OFFSETS: [f32; 4] = [0.125, 0.375, 0.625, 0.875];

        let alpha = (color >> 24) & 0xFF;
        let red = (color >> 16) & 0xFF;
        let green = (color >> 8) & 0xFF;
        let blue = color & 0xFF;

        let inner_left = x + radius;
        let inner_right = right - radius;
        let inner_top = y + radius;
        let inner_bottom = bottom - radius;
        let radius_squared = radius * radius;

        for py in start_y..end_y {
            let pixel_top = py as f32;
            let pixel_bottom = pixel_top + 1.0;

            let inside_vertical_bounds = pixel_top >= y && pixel_bottom <= bottom;
            let inside_vertical_center = pixel_top >= inner_top && pixel_bottom <= inner_bottom;

            // Find the fully covered horizontal span for this row.
            // Central rows are full-width; corner rows are full-width only
            // between the rounded corners.
            let (span_start, span_end) = if inside_vertical_bounds {
                let (left, right) = if inside_vertical_center {
                    (x, right)
                } else {
                    (inner_left, inner_right)
                };

                (
                    left.ceil().max(start_x as f32) as u32,
                    right.floor().min(end_x as f32) as u32,
                )
            } else {
                (start_x, start_x)
            };

            if span_start < span_end {
                self.blend_span(py, span_start, span_end, color);
            }

            let (left_edge_end, right_edge_start) = if span_start < span_end {
                (span_start, span_end)
            } else {
                (end_x, end_x)
            };

            for px in (start_x..left_edge_end).chain(right_edge_start..end_x) {
                let pixel_left = px as f32;
                let pixel_right = pixel_left + 1.0;

                let mut covered = 0_u32;

                for offset_y in SAMPLE_OFFSETS {
                    let sample_y = pixel_top + offset_y;

                    if sample_y < y || sample_y > bottom {
                        continue;
                    }

                    let dy = if sample_y < inner_top {
                        inner_top - sample_y
                    } else if sample_y > inner_bottom {
                        sample_y - inner_bottom
                    } else {
                        0.0
                    };

                    for offset_x in SAMPLE_OFFSETS {
                        let sample_x = pixel_left + offset_x;

                        if sample_x < x || sample_x > right {
                            continue;
                        }

                        let dx = if sample_x < inner_left {
                            inner_left - sample_x
                        } else if sample_x > inner_right {
                            sample_x - inner_right
                        } else {
                            0.0
                        };

                        if dx * dx + dy * dy <= radius_squared {
                            covered += 1;
                        }
                    }
                }

                if covered != 0 {
                    self.blend_coverage_clipped(px, py, red, green, blue, alpha, covered);
                }
            }
        }
    }

    /// Composite a premultiplied BGRA image onto this canvas.
    ///
    /// Source and destination use the same pixel representation as
    /// wl_shm ARGB8888 on this renderer.
    pub fn blit_premultiplied(
        &mut self,
        source: &[u8],
        source_width: u32,
        source_height: u32,
        x: u32,
        y: u32,
    ) {
        if !self.profile_enabled {
            return self.blit_premultiplied_impl(source, source_width, source_height, x, y);
        }
        let started = Instant::now();
        self.blit_premultiplied_impl(source, source_width, source_height, x, y);
        self.primitive_profile[4] += 1;
        self.primitive_profile[5] += started.elapsed().as_nanos() as u64;
    }

    fn blit_premultiplied_impl(
        &mut self,
        source: &[u8],
        source_width: u32,
        source_height: u32,
        x: u32,
        y: u32,
    ) {
        if source_width == 0 || source_height == 0 || x >= self.width || y >= self.height {
            return;
        }

        let Some(source_stride) = (source_width as usize).checked_mul(4) else {
            return;
        };
        let Some(source_len) = source_stride.checked_mul(source_height as usize) else {
            return;
        };
        let Some(destination_stride) = (self.width as usize).checked_mul(4) else {
            return;
        };

        if source.len() < source_len {
            return;
        }

        let copy_width = source_width.min(self.width - x) as usize;
        let copy_height = source_height.min(self.height - y) as usize;
        let Some(row_bytes) = copy_width.checked_mul(4) else {
            return;
        };

        let destination_x = x as usize * 4;

        for row in 0..copy_height {
            let source_start = row * source_stride;
            let destination_start = (y as usize + row) * destination_stride + destination_x;

            let Some(source_row) = source.get(source_start..source_start + row_bytes) else {
                return;
            };
            let Some(destination_row) = self
                .pixels
                .get_mut(destination_start..destination_start + row_bytes)
            else {
                return;
            };

            for (src, dst) in source_row
                .chunks_exact(4)
                .zip(destination_row.chunks_exact_mut(4))
            {
                let alpha = src[3] as u32;

                if alpha == 0 {
                    continue;
                }

                if alpha == 255 {
                    dst.copy_from_slice(src);
                    continue;
                }

                let inverse = 255 - alpha;

                let dst_blue = dst[0] as u32;
                let dst_green = dst[1] as u32;
                let dst_red = dst[2] as u32;
                let dst_alpha = dst[3] as u32;

                dst[0] = (src[0] as u32 + (dst_blue * inverse + 127) / 255).min(255) as u8;
                dst[1] = (src[1] as u32 + (dst_green * inverse + 127) / 255).min(255) as u8;
                dst[2] = (src[2] as u32 + (dst_red * inverse + 127) / 255).min(255) as u8;
                dst[3] = (alpha + (dst_alpha * inverse + 127) / 255).min(255) as u8;
            }
        }
    }

    pub fn horizontal_line(&mut self, x: u32, y: u32, width: u32, color: u32) {
        self.fill_rect(x, y, width, 1, color);
    }

    // Coordinates are already clipped by rounded_rect_f().
    // Keep this path free of repeated bounds checks and colour unpacking.
    fn blend_coverage_clipped(
        &mut self,
        x: u32,
        y: u32,
        red: u32,
        green: u32,
        blue: u32,
        alpha: u32,
        covered_samples: u32,
    ) {
        let effective_alpha = (alpha * covered_samples + 8) / 16;
        if effective_alpha == 0 {
            return;
        }

        let inverse = 255 - effective_alpha;
        let source_red = (red * effective_alpha + 127) / 255;
        let source_green = (green * effective_alpha + 127) / 255;
        let source_blue = (blue * effective_alpha + 127) / 255;

        let index = ((y * self.width + x) * 4) as usize;
        let destination_blue = self.pixels[index] as u32;
        let destination_green = self.pixels[index + 1] as u32;
        let destination_red = self.pixels[index + 2] as u32;
        let destination_alpha = self.pixels[index + 3] as u32;

        self.pixels[index] =
            (source_blue + (destination_blue * inverse + 127) / 255).min(255) as u8;
        self.pixels[index + 1] =
            (source_green + (destination_green * inverse + 127) / 255).min(255) as u8;
        self.pixels[index + 2] =
            (source_red + (destination_red * inverse + 127) / 255).min(255) as u8;
        self.pixels[index + 3] =
            (effective_alpha + (destination_alpha * inverse + 127) / 255).min(255) as u8;
    }

    fn blend_span(&mut self, y: u32, start_x: u32, end_x: u32, color: u32) {
        if y >= self.height || start_x >= end_x || end_x > self.width {
            return;
        }

        let alpha = (color >> 24) & 0xFF;
        if alpha == 0 {
            return;
        }

        let inverse = 255 - alpha;
        let red = (color >> 16) & 0xFF;
        let green = (color >> 8) & 0xFF;
        let blue = color & 0xFF;

        let source_blue = (blue * alpha + 127) / 255;
        let source_green = (green * alpha + 127) / 255;
        let source_red = (red * alpha + 127) / 255;

        let row_offset = y as usize * self.width as usize;
        let start = (row_offset + start_x as usize) * 4;
        let end = (row_offset + end_x as usize) * 4;

        for pixel in self.pixels[start..end].chunks_exact_mut(4) {
            pixel[0] = (source_blue + (pixel[0] as u32 * inverse + 127) / 255).min(255) as u8;
            pixel[1] = (source_green + (pixel[1] as u32 * inverse + 127) / 255).min(255) as u8;
            pixel[2] = (source_red + (pixel[2] as u32 * inverse + 127) / 255).min(255) as u8;
            pixel[3] = (alpha + (pixel[3] as u32 * inverse + 127) / 255).min(255) as u8;
        }
    }

    fn blend_pixel(&mut self, x: u32, y: u32, color: u32) {
        if x >= self.width || y >= self.height {
            return;
        }

        let index = ((y * self.width + x) * 4) as usize;
        if index + 3 >= self.pixels.len() {
            return;
        }

        let alpha = ((color >> 24) & 0xFF) as u32;
        let inverse = 255 - alpha;

        let red = ((color >> 16) & 0xFF) as u32;
        let green = ((color >> 8) & 0xFF) as u32;
        let blue = (color & 0xFF) as u32;

        let source_red = (red * alpha + 127) / 255;
        let source_green = (green * alpha + 127) / 255;
        let source_blue = (blue * alpha + 127) / 255;

        let destination_blue = self.pixels[index] as u32;
        let destination_green = self.pixels[index + 1] as u32;
        let destination_red = self.pixels[index + 2] as u32;
        let destination_alpha = self.pixels[index + 3] as u32;

        self.pixels[index] =
            (source_blue + (destination_blue * inverse + 127) / 255).min(255) as u8;
        self.pixels[index + 1] =
            (source_green + (destination_green * inverse + 127) / 255).min(255) as u8;
        self.pixels[index + 2] =
            (source_red + (destination_red * inverse + 127) / 255).min(255) as u8;
        self.pixels[index + 3] = (alpha + (destination_alpha * inverse + 127) / 255).min(255) as u8;
    }
}

#[cfg(test)]
mod opacity_tests {
    use super::Canvas;

    #[test]
    fn opacity_scales_all_premultiplied_bgra_channels() {
        let mut pixels = [100, 80, 60, 200];
        {
            let mut canvas = Canvas::new(&mut pixels, 1, 1);
            canvas.multiply_opacity(0.5);
        }
        assert_eq!(pixels, [50, 40, 30, 100]);
    }

    #[test]
    fn zero_opacity_clears_pixels() {
        let mut pixels = [100, 80, 60, 200];
        {
            let mut canvas = Canvas::new(&mut pixels, 1, 1);
            canvas.multiply_opacity(0.0);
        }
        assert_eq!(pixels, [0, 0, 0, 0]);
    }

    #[test]
    fn full_opacity_preserves_pixels() {
        let mut pixels = [100, 80, 60, 200];
        {
            let mut canvas = Canvas::new(&mut pixels, 1, 1);
            canvas.multiply_opacity(1.0);
        }
        assert_eq!(pixels, [100, 80, 60, 200]);
    }
}
