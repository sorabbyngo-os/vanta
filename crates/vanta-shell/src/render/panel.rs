use super::{font::FontRenderer, primitives::Canvas, theme::Theme};

pub fn draw(
    canvas: &mut Canvas<'_>,
    font: &FontRenderer,
    width: u32,
    height: u32,
    workspace_count: u32,
    active_workspace: u32,
    controls_hovered: bool,
    date_hovered: bool,
    date_label: &str,
    colors: &Theme,
) {
    if width == 0 || height == 0 {
        return;
    }

    let w = width as f32;
    let h = height as f32;
    let center_y = h * 0.5;

    // Full-width glass surface with a subtle upper reflection.

    let control_y = ((h - 30.0) * 0.5).max(0.0);
    let control_h = 30.0_f32.min(h);
    let baseline = control_y + (control_h - 13.0) * 0.5 + 10.0;

    // Activities and workspace indicators share one glass pill.
    let count = workspace_count.clamp(1, 15);
    let active = active_workspace.min(count - 1);
    let dot_spacing = 10.0;
    let dots_width = count as f32 * dot_spacing - 4.0;
    let activities_width = 104.0 + dots_width + 18.0;

    canvas.rounded_rect_f(
        12.0,
        control_y,
        activities_width,
        control_h,
        10.0,
        colors.glass_surface,
    );

    font.draw_text(canvas, 25.0, baseline, "Activities", colors.text, 13.0);

    let dots_start = 25.0 + font.text_width("Activities", 13.0) + 15.0;

    for index in 0..count {
        let is_active = index == active;
        let dot_size = if is_active { 7.0 } else { 5.0 };
        let dot_x = dots_start + index as f32 * dot_spacing;
        let dot_y = center_y - dot_size * 0.5;

        canvas.rounded_rect_f(
            dot_x,
            dot_y,
            dot_size,
            dot_size,
            dot_size * 0.5,
            if is_active {
                colors.accent
            } else {
                colors.workspace_dot
            },
        );
    }

    // Keep the space after the Activities pill available for future widgets.
    let content_start = 12.0 + activities_width + 22.0;

    // Shared geometry keeps the workspace pill clear of Quick Settings.
    let (quick_x, quick_y, quick_width, quick_height) = quick_settings_bounds(width, height);

    let label = format!("WORKSPACE  {} / {}", active + 1, count);
    let label_width = font.text_width(&label, 10.5);
    let pill_width = label_width + 24.0;
    let pill_x = (quick_x - 10.0 - pill_width).max(content_start);

    if pill_x + pill_width <= w - 8.0 {
        canvas.rounded_rect_f(
            pill_x,
            control_y,
            pill_width,
            control_h,
            10.0,
            colors.glass_surface,
        );

        font.draw_text(
            canvas,
            pill_x + 12.0,
            baseline,
            &label,
            colors.text_muted,
            10.5,
        );
    }

    // Centered compact date and live clock trigger.
    let (date_x, date_y, date_width, date_height) = date_bounds(width, height, font, date_label);
    if date_width > 0.0 {
        canvas.rounded_rect_f(
            date_x,
            date_y,
            date_width,
            date_height,
            10.0,
            if date_hovered {
                colors.panel_accent
            } else {
                colors.glass_surface
            },
        );
        let date_text_width = font.text_width(date_label, 17.5);
        font.draw_text(
            canvas,
            date_x + (date_width - date_text_width) * 0.5,
            date_y + 20.0,
            date_label,
            colors.text,
            17.5,
        );
    }

    // Dedicated Quick Settings entry.
    canvas.rounded_rect_f(
        quick_x,
        quick_y,
        quick_width,
        quick_height,
        10.0,
        if controls_hovered {
            colors.panel_accent
        } else {
            colors.glass_surface
        },
    );
    font.draw_text(
        canvas,
        quick_x + 17.0,
        quick_y + 19.0,
        "Controls",
        colors.text,
        12.0,
    );
}

/// Panel-local geometry shared by rendering and pointer hit-testing.
pub fn quick_settings_bounds(width: u32, height: u32) -> (f32, f32, f32, f32) {
    let x = (width as f32 - 112.0).max(8.0);
    let y = ((height as f32 - 30.0) * 0.5).max(0.0);
    (
        x,
        y,
        100.0_f32.min((width as f32 - x).max(0.0)),
        30.0_f32.min(height as f32),
    )
}

pub fn quick_settings_hit_test(width: u32, height: u32, x: f64, y: f64) -> bool {
    let (left, top, button_width, button_height) = quick_settings_bounds(width, height);
    x >= left as f64
        && x < (left + button_width) as f64
        && y >= top as f64
        && y < (top + button_height) as f64
}

/// Centered date-trigger geometry, shared by rendering and pointer hit-testing.
pub fn date_bounds(
    width: u32,
    height: u32,
    font: &FontRenderer,
    label: &str,
) -> (f32, f32, f32, f32) {
    let (quick_x, _, _, _) = quick_settings_bounds(width, height);
    let label_width = font.text_width(label, 17.5);
    let button_width = (label_width + 28.0).min(width as f32);
    let x = (width as f32 - button_width) * 0.5;
    let y = ((height as f32 - 30.0) * 0.5).max(0.0);

    // Hide the date trigger rather than overlap either side's controls.
    let left_clear = x >= 12.0 + 150.0;
    let right_clear = x + button_width <= quick_x - 12.0;
    if left_clear && right_clear {
        (x, y, button_width, 30.0_f32.min(height as f32))
    } else {
        (0.0, 0.0, 0.0, 0.0)
    }
}

pub fn date_hit_test(
    width: u32,
    height: u32,
    font: &FontRenderer,
    label: &str,
    x: f64,
    y: f64,
) -> bool {
    let (left, top, button_width, button_height) = date_bounds(width, height, font, label);
    button_width > 0.0
        && x >= left as f64
        && x < (left + button_width) as f64
        && y >= top as f64
        && y < (top + button_height) as f64
}
