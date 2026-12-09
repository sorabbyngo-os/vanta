use crate::render::{font::FontRenderer, primitives::Canvas};
use vanta_apps::Application;

const PANEL_BG: u32 = 0xD91A2030;
const PANEL_BORDER: u32 = 0x557D91B5;
const SEARCH_BG: u32 = 0x99434F65;
const CARD_BG: u32 = 0x66434F65;
const CARD_SELECTED: u32 = 0x9978A9FF;
const TEXT: u32 = 0xFFF2F5FC;
const MUTED: u32 = 0xFF9AA8BD;
const ACCENT: u32 = 0xFF78A9FF;
const PIN_BG: u32 = 0xCC78A9FF;
const PIN_TEXT: u32 = 0xFFEAF2FF;

const COLUMNS: usize = 4;
const MAX_VISIBLE: usize = 16;
const GAP: u32 = 12;
const CARD_HEIGHT: u32 = 104;

/// Cached rasterization of the app-grid's static glass panel.
/// The cache is independent of the dynamic header, cards, and footer.
pub struct AppGridBackgroundCache {
    surface_width: u32,
    surface_height: u32,
    panel_width: u32,
    panel_height: u32,
    pixels: Vec<u8>,
}

impl AppGridBackgroundCache {
    pub fn new(surface_width: u32, surface_height: u32) -> Self {
        let panel_width = surface_width.saturating_sub(48).min(820);
        let panel_height = surface_height.saturating_sub(48).min(650);
        let pixel_len = (panel_width as usize)
            .saturating_mul(panel_height as usize)
            .saturating_mul(4);

        let mut pixels = vec![0; pixel_len];

        {
            let mut canvas = Canvas::new(&mut pixels, panel_width, panel_height);
            canvas.clear(0x00000000);

            // Keep the original layer order, dimensions, radii, and colors.
            canvas.rounded_rect_f(
                0.0,
                0.0,
                panel_width as f32,
                panel_height as f32,
                26.0,
                PANEL_BG,
            );
            canvas.rounded_rect_f(
                1.0,
                1.0,
                panel_width.saturating_sub(2) as f32,
                panel_height.saturating_sub(2) as f32,
                25.0,
                PANEL_BORDER,
            );
            canvas.rounded_rect_f(
                2.0,
                2.0,
                panel_width.saturating_sub(4) as f32,
                panel_height.saturating_sub(4) as f32,
                24.0,
                PANEL_BG,
            );
        }

        Self {
            surface_width,
            surface_height,
            panel_width,
            panel_height,
            pixels,
        }
    }

    pub fn refresh_if_needed(&mut self, surface_width: u32, surface_height: u32) {
        if self.surface_width != surface_width || self.surface_height != surface_height {
            *self = Self::new(surface_width, surface_height);
        }
    }

    fn copy_to(&self, canvas: &mut Canvas<'_>, x: u32, y: u32) {
        canvas.copy_pixels(&self.pixels, self.panel_width, self.panel_height, x, y);
    }
}

/// Reusable rasterized backgrounds for normal and selected app cards.
pub struct AppGridCardBackgroundCache {
    card_width: u32,
    row_height: u32,
    normal_pixels: Vec<u8>,
    selected_pixels: Vec<u8>,
}

impl AppGridCardBackgroundCache {
    pub fn new(card_width: u32, row_height: u32) -> Self {
        let pixel_len = (card_width as usize)
            .saturating_mul(row_height as usize)
            .saturating_mul(4);

        let mut normal_pixels = vec![0; pixel_len];
        {
            let mut canvas = Canvas::new(&mut normal_pixels, card_width, row_height);
            canvas.clear(0);
            canvas.rounded_rect_f(
                0.0,
                0.0,
                card_width as f32,
                row_height as f32,
                15.0,
                CARD_BG,
            );
        }

        let mut selected_pixels = vec![0; pixel_len];
        {
            let mut canvas = Canvas::new(&mut selected_pixels, card_width, row_height);
            canvas.clear(0);
            canvas.rounded_rect_f(
                0.0,
                0.0,
                card_width as f32,
                row_height as f32,
                15.0,
                CARD_SELECTED,
            );
        }

        Self {
            card_width,
            row_height,
            normal_pixels,
            selected_pixels,
        }
    }

    pub fn refresh_if_needed(&mut self, card_width: u32, row_height: u32) {
        if self.card_width != card_width || self.row_height != row_height {
            *self = Self::new(card_width, row_height);
        }
    }

    fn blit_to(&self, canvas: &mut Canvas<'_>, x: u32, y: u32, selected: bool) {
        let pixels = if selected {
            &self.selected_pixels
        } else {
            &self.normal_pixels
        };
        canvas.blit_premultiplied(pixels, self.card_width, self.row_height, x, y);
    }
}

pub fn draw(
    canvas: &mut Canvas<'_>,
    background_cache: &mut Option<AppGridBackgroundCache>,
    card_background_cache: &mut Option<AppGridCardBackgroundCache>,
    font: &FontRenderer,
    width: u32,
    height: u32,
    applications: &[Application],
    selected: usize,
    hovered: Option<usize>,
    keyboard_navigation: bool,
    running_ids: &[String],
    pinned_ids: &[String],
    query: &str,
    search_focused: bool,
) {
    let profile = std::env::var_os("VANTA_APP_GRID_PROFILE").is_some();
    let total_started = std::time::Instant::now();
    if width < 420 || height < 360 {
        return;
    }

    let panel_width = width.saturating_sub(48).min(820);
    let panel_height = height.saturating_sub(48).min(650);
    let panel_x = (width - panel_width) / 2;
    let panel_y = (height - panel_height) / 2;

    // Reuse the static glass panel rasterization across redraws.
    let panel_started = std::time::Instant::now();
    let cache = background_cache.get_or_insert_with(|| AppGridBackgroundCache::new(width, height));
    cache.refresh_if_needed(width, height);
    cache.copy_to(canvas, panel_x, panel_y);

    let panel_ms = panel_started.elapsed().as_secs_f64() * 1000.0;
    let header_started = std::time::Instant::now();

    font.draw_text(
        canvas,
        (panel_x + 28) as f32,
        (panel_y + 43) as f32,
        "Applications",
        TEXT,
        25.0,
    );

    font.draw_text(
        canvas,
        (panel_x + 29) as f32,
        (panel_y + 65) as f32,
        "Search and launch installed applications",
        MUTED,
        12.0,
    );

    let search_x = panel_x + 24;
    let search_y = panel_y + 82;
    let search_width = panel_width - 48;

    canvas.rounded_rect_f(
        search_x as f32,
        search_y as f32,
        search_width as f32,
        44.0,
        13.0,
        if search_focused {
            0xCC52698A
        } else {
            SEARCH_BG
        },
    );

    canvas.rounded_rect_f(
        (search_x + 12) as f32,
        (search_y + 12) as f32,
        18.0,
        18.0,
        9.0,
        ACCENT,
    );

    font.draw_text(
        canvas,
        (search_x + 42) as f32,
        (search_y + 28) as f32,
        if query.is_empty() && !search_focused {
            "Search applications..."
        } else {
            query
        },
        if query.is_empty() { MUTED } else { TEXT },
        14.0,
    );

    if search_focused {
        let caret_x = (search_x + 42) as f32 + font.text_width(query, 14.0) + 2.0;
        canvas.rounded_rect_f(caret_x, (search_y + 13) as f32, 2.0, 18.0, 1.0, ACCENT);
    }

    let header_ms = header_started.elapsed().as_secs_f64() * 1000.0;
    let cards_started = std::time::Instant::now();

    let grid_x = panel_x + 24;
    let grid_y = search_y + 62;
    let available_width = panel_width - 48;
    let card_width = (available_width - GAP * (COLUMNS as u32 - 1)) / COLUMNS as u32;

    let visible_count = applications.len().min(MAX_VISIBLE);
    let rows = visible_count.div_ceil(COLUMNS);
    let grid_bottom = panel_y + panel_height - 42;
    let available_height = grid_bottom.saturating_sub(grid_y);
    let row_height = CARD_HEIGHT.min(
        available_height.saturating_sub(GAP * rows.saturating_sub(1) as u32) / rows.max(1) as u32,
    );

    let card_cache = card_background_cache
        .get_or_insert_with(|| AppGridCardBackgroundCache::new(card_width, row_height));
    card_cache.refresh_if_needed(card_width, row_height);

    let mut lookup_ms = 0.0_f64;
    let mut card_bg_ms = 0.0_f64;
    let mut decoration_ms = 0.0_f64;
    let mut icon_ms = 0.0_f64;
    let mut text_ms = 0.0_f64;

    for (index, application) in applications.iter().take(visible_count).enumerate() {
        let column = index % COLUMNS;
        let row = index / COLUMNS;

        let x = grid_x + column as u32 * (card_width + GAP);
        let y = grid_y + row as u32 * (row_height + GAP);
        let selected_card = hovered == Some(index)
            || (keyboard_navigation && hovered.is_none() && index == selected);
        let lookup_started = std::time::Instant::now();
        let is_running = running_ids.iter().any(|id| id == &application.id);
        let is_pinned = pinned_ids.iter().any(|id| id == &application.id);
        lookup_ms += lookup_started.elapsed().as_secs_f64() * 1000.0;

        let card_bg_started = std::time::Instant::now();
        card_cache.blit_to(canvas, x, y, selected_card);
        card_bg_ms += card_bg_started.elapsed().as_secs_f64() * 1000.0;

        let decoration_started = std::time::Instant::now();
        if is_running {
            canvas.rounded_rect_f(
                (x + card_width - 18) as f32,
                (y + 9) as f32,
                9.0,
                9.0,
                5.0,
                0xFF72E0A0,
            );
            canvas.rounded_rect_f(
                (x + card_width - 20) as f32,
                (y + 7) as f32,
                13.0,
                13.0,
                7.0,
                0x4472E0A0,
            );
        }

        if is_pinned {
            canvas.rounded_rect_f((x + 8) as f32, (y + 8) as f32, 30.0, 17.0, 7.0, PIN_BG);
            let text_started = std::time::Instant::now();
            font.draw_text(
                canvas,
                (x + 12) as f32,
                (y + 20) as f32,
                "PIN",
                PIN_TEXT,
                9.0,
            );
            text_ms += text_started.elapsed().as_secs_f64() * 1000.0;
        }

        decoration_ms += decoration_started.elapsed().as_secs_f64() * 1000.0;

        let icon_size = 38.min(row_height.saturating_sub(32));
        let icon_x = x + (card_width.saturating_sub(icon_size)) / 2;
        let icon_y = y + 12;

        let icon_started = std::time::Instant::now();
        if let Some(icon) = super::icon_cache::get_icon(application.icon.as_deref()) {
            canvas.blit_premultiplied(icon.pixels.as_ref(), icon.size, icon.size, icon_x, icon_y);
            icon_ms += icon_started.elapsed().as_secs_f64() * 1000.0;
        } else {
            icon_ms += icon_started.elapsed().as_secs_f64() * 1000.0;
            let decoration_started = std::time::Instant::now();
            let initial = application
                .name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();

            canvas.rounded_rect_f(
                icon_x as f32,
                icon_y as f32,
                icon_size as f32,
                icon_size as f32,
                11.0,
                if selected_card {
                    0xCC243A60
                } else {
                    0x884D6385
                },
            );

            decoration_ms += decoration_started.elapsed().as_secs_f64() * 1000.0;
            let text_started = std::time::Instant::now();
            let initial_width = font.text_width(&initial, 21.0);
            font.draw_text(
                canvas,
                icon_x as f32 + (icon_size as f32 - initial_width) / 2.0,
                (icon_y + 27) as f32,
                &initial,
                TEXT,
                21.0,
            );
            text_ms += text_started.elapsed().as_secs_f64() * 1000.0;
        }

        let text_started = std::time::Instant::now();
        let name = truncate(&application.name, 20);
        let name_width = font.text_width(&name, 12.0);
        let name_x = x as f32 + (card_width as f32 - name_width) / 2.0;

        font.draw_text(
            canvas,
            name_x.max(x as f32 + 5.0),
            (y + row_height - 13) as f32,
            &name,
            TEXT,
            12.0,
        );
        text_ms += text_started.elapsed().as_secs_f64() * 1000.0;
    }

    let cards_ms = cards_started.elapsed().as_secs_f64() * 1000.0;
    let footer_started = std::time::Instant::now();

    if applications.is_empty() {
        font.draw_text(
            canvas,
            (panel_x + 32) as f32,
            (grid_y + 38) as f32,
            "No applications found",
            MUTED,
            15.0,
        );
    }

    font.draw_text(
        canvas,
        (panel_x + 26) as f32,
        (panel_y + panel_height - 17) as f32,
        "ESC Close   Arrows Navigate   ENTER Launch   CTRL+P Pin   CTRL+Left/Right Reorder",
        MUTED,
        11.0,
    );
    if profile {
        eprintln!(
            "VANTA_APP_GRID_CARDS lookup={lookup_ms:.2}ms background={card_bg_ms:.2}ms decoration={decoration_ms:.2}ms icons={icon_ms:.2}ms text={text_ms:.2}ms",
        );
        eprintln!(
            "VANTA_APP_GRID_DETAIL panel={panel_ms:.2}ms header={header_ms:.2}ms cards={cards_ms:.2}ms footer={:.2}ms total={:.2}ms",
            footer_started.elapsed().as_secs_f64() * 1000.0,
            total_started.elapsed().as_secs_f64() * 1000.0,
        );
    }
}

fn truncate(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();

    let result: String = chars.by_ref().take(max_chars).collect();

    if chars.next().is_some() {
        format!("{result}…")
    } else {
        result
    }
}

/// Geometry shared by rendering and pointer hit-testing.
#[derive(Clone, Copy, Debug)]
pub struct GridPanel {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub search_x: u32,
    pub search_y: u32,
    pub search_width: u32,
    pub grid_x: u32,
    pub grid_y: u32,
    pub card_width: u32,
    pub row_height: u32,
}

pub fn panel_geometry(width: u32, height: u32, application_count: usize) -> Option<GridPanel> {
    if width < 420 || height < 360 {
        return None;
    }

    let panel_width = width.saturating_sub(48).min(820);
    let panel_height = height.saturating_sub(48).min(650);
    let panel_x = (width - panel_width) / 2;
    let panel_y = (height - panel_height) / 2;

    let search_x = panel_x + 24;
    let search_y = panel_y + 82;
    let search_width = panel_width - 48;
    let grid_x = panel_x + 24;
    let grid_y = search_y + 62;
    let available_width = panel_width - 48;
    let card_width = (available_width - GAP * (COLUMNS as u32 - 1)) / COLUMNS as u32;

    let visible_count = application_count.min(MAX_VISIBLE);
    let rows = visible_count.div_ceil(COLUMNS);
    let grid_bottom = panel_y + panel_height - 42;
    let available_height = grid_bottom.saturating_sub(grid_y);
    let row_height = CARD_HEIGHT.min(
        available_height.saturating_sub(GAP * rows.saturating_sub(1) as u32) / rows.max(1) as u32,
    );

    Some(GridPanel {
        x: panel_x,
        y: panel_y,
        width: panel_width,
        height: panel_height,
        search_x,
        search_y,
        search_width,
        grid_x,
        grid_y,
        card_width,
        row_height,
    })
}

/// Returns the visible filtered-application index under the pointer.
pub fn application_at(
    width: u32,
    height: u32,
    application_count: usize,
    x: f64,
    y: f64,
) -> Option<usize> {
    let panel = panel_geometry(width, height, application_count)?;
    let visible_count = application_count.min(MAX_VISIBLE);

    for index in 0..visible_count {
        let column = index % COLUMNS;
        let row = index / COLUMNS;
        let card_x = panel.grid_x + column as u32 * (panel.card_width + GAP);
        let card_y = panel.grid_y + row as u32 * (panel.row_height + GAP);

        if x >= card_x as f64
            && x < (card_x + panel.card_width) as f64
            && y >= card_y as f64
            && y < (card_y + panel.row_height) as f64
        {
            return Some(index);
        }
    }

    None
}

pub fn point_inside_panel(width: u32, height: u32, x: f64, y: f64) -> bool {
    let Some(panel) = panel_geometry(width, height, 0) else {
        return false;
    };

    x >= panel.x as f64
        && x < (panel.x + panel.width) as f64
        && y >= panel.y as f64
        && y < (panel.y + panel.height) as f64
}
