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
    power_snapshot: Option<&vanta_system::power::PowerSnapshot>,
    battery_blink_visible: bool,
    colors: &Theme,
) {
    if width == 0 || height == 0 {
        return;
    }

    let h = height as f32;
    let center_y = h * 0.5;
    const CONTROL_HEIGHT: f32 = 28.0;
    let control_y = ((h - CONTROL_HEIGHT) * 0.5).max(0.0);
    let baseline = control_y + (CONTROL_HEIGHT - 13.0) * 0.5 + 10.0;

    // Single workspace tile at the far left.
    let count = workspace_count.clamp(1, 15);
    let active = active_workspace.min(count - 1);
    let workspace_label = format!("WORKSPACE  {} / {}", active + 1, count);
    let workspace_text_width = font.text_width(&workspace_label, 13.0);
    let dots_width = count as f32 * 10.0 - 4.0;
    let workspace_width = 24.0 + dots_width + 12.0 + workspace_text_width + 12.0;

    canvas.rounded_rect_f(
        12.0,
        control_y,
        workspace_width,
        CONTROL_HEIGHT,
        10.0,
        colors.glass_surface,
    );

    for index in 0..count {
        let is_active = index == active;
        let dot_size = if is_active { 7.0 } else { 5.0 };
        let dot_x = 24.0 + index as f32 * 10.0;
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

    font.draw_text(
        canvas,
        24.0 + dots_width + 12.0,
        baseline,
        &workspace_label,
        colors.text_muted,
        13.0,
    );

    // Battery status, immediately to the left of Controls.
    if let Some(snapshot) = power_snapshot {
        draw_battery(
            canvas,
            font,
            width,
            height,
            snapshot,
            battery_blink_visible,
            colors,
        );
    }

    // Centered date and clock trigger.
    let (date_x, date_y, date_width, date_height) = date_bounds(
        width,
        height,
        font,
        date_label,
        workspace_count,
        active_workspace,
        power_snapshot,
    );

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
            date_y + 19.0,
            date_label,
            colors.text,
            17.5,
        );
    }

    // Controls remains at the far right.
    let (quick_x, quick_y, quick_width, quick_height) = quick_settings_bounds(width, height);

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
        15.5,
    );
}

fn battery_status(snapshot: &vanta_system::power::PowerSnapshot) -> Option<(f64, bool)> {
    use vanta_system::power::BatteryState;

    let percentage = snapshot.battery_percentage()?;
    let charging = snapshot.batteries.iter().any(|battery| {
        battery.present
            && matches!(
                battery.state,
                BatteryState::Charging | BatteryState::PendingCharge
            )
    });

    Some((percentage, charging))
}

pub fn battery_bounds(
    width: u32,
    height: u32,
    font: &FontRenderer,
    snapshot: &vanta_system::power::PowerSnapshot,
) -> (f32, f32, f32, f32) {
    let Some((percentage, _)) = battery_status(snapshot) else {
        return (0.0, 0.0, 0.0, 0.0);
    };

    let label = format!("{percentage:.0}%");
    let tile_width = 45.0 + font.text_width(&label, 12.5);
    let (quick_x, quick_y, _, _) = quick_settings_bounds(width, height);
    let x = quick_x - 8.0 - tile_width;

    (x, quick_y, tile_width, 28.0_f32.min(height as f32))
}

fn draw_battery(
    canvas: &mut Canvas<'_>,
    font: &FontRenderer,
    width: u32,
    height: u32,
    snapshot: &vanta_system::power::PowerSnapshot,
    battery_blink_visible: bool,
    colors: &Theme,
) {
    let Some((percentage, charging)) = battery_status(snapshot) else {
        return;
    };

    let (x, y, tile_width, _) = battery_bounds(width, height, font, snapshot);
    let label = format!("{percentage:.0}%");
    const BATTERY_GREEN: u32 = 0xFF45C77A;
    const BATTERY_WHITE: u32 = 0xFFF2F5FC;
    const BATTERY_YELLOW: u32 = 0xFFFFD34E;
    const BATTERY_ORANGE: u32 = 0xFFFF9A3D;
    const BATTERY_RED: u32 = 0xFFFF4655;

    let tier_color = if charging || percentage > 80.0 {
        BATTERY_GREEN
    } else if percentage > 20.0 {
        BATTERY_WHITE
    } else if percentage > 10.0 {
        BATTERY_YELLOW
    } else if percentage > 5.0 {
        BATTERY_ORANGE
    } else {
        BATTERY_RED
    };

    // Blink using the same aggregate percentage as the warning logic.
    let discharging = snapshot.batteries.iter().any(|battery| {
        battery.present && battery.state == vanta_system::power::BatteryState::Discharging
    });
    let low_battery = snapshot.on_battery && discharging && percentage <= 10.0;
    let blink_off = low_battery && !battery_blink_visible;
    let icon_color = if blink_off {
        colors.glass_surface
    } else {
        tier_color
    };
    let label_color = icon_color;

    canvas.rounded_rect_f(x, y, tile_width, 28.0, 9.0, colors.glass_surface);

    let icon_x = x + 9.0;
    let icon_y = y + 8.0;

    canvas.rounded_rect_f(icon_x, icon_y, 19.0, 12.0, 3.0, icon_color);
    canvas.rounded_rect_f(
        icon_x + 2.0,
        icon_y + 2.0,
        15.0,
        8.0,
        2.0,
        colors.glass_surface,
    );
    canvas.rounded_rect_f(icon_x + 19.0, icon_y + 4.0, 2.5, 4.0, 1.0, icon_color);

    let fill_width = 13.0 * (percentage as f32 / 100.0);
    if fill_width > 0.0 {
        canvas.rounded_rect_f(icon_x + 3.0, icon_y + 3.0, fill_width, 6.0, 1.5, icon_color);
    }

    if charging {
        let mut bolt = tiny_skia::PathBuilder::new();
        bolt.move_to(icon_x + 11.5, icon_y + 0.5);
        bolt.line_to(icon_x + 7.5, icon_y + 6.5);
        bolt.line_to(icon_x + 10.0, icon_y + 6.5);
        bolt.line_to(icon_x + 8.5, icon_y + 12.0);
        bolt.line_to(icon_x + 14.0, icon_y + 5.0);
        bolt.line_to(icon_x + 11.0, icon_y + 5.0);
        bolt.close();

        if let Some(path) = bolt.finish() {
            canvas.draw_path(
                &path,
                0xFFFFD76A,
                None,
                (
                    (icon_x - 1.0).max(0.0) as u32,
                    (icon_y - 1.0).max(0.0) as u32,
                    22,
                    15,
                ),
            );
        }
    }

    font.draw_text(canvas, x + 36.0, y + 18.5, &label, label_color, 12.5);
}

/// Panel-local geometry shared by rendering and pointer hit-testing.
pub fn workspace_bounds(
    width: u32,
    height: u32,
    font: &FontRenderer,
    workspace_count: u32,
    active_workspace: u32,
) -> (f32, f32, f32, f32) {
    let count = workspace_count.clamp(1, 15);
    let active = active_workspace.min(count - 1);
    let label = format!("WORKSPACE  {} / {}", active + 1, count);
    let dots_width = count as f32 * 10.0 - 4.0;
    let button_width = 24.0 + dots_width + 12.0 + font.text_width(&label, 13.0) + 12.0;
    let y = ((height as f32 - 28.0) * 0.5).max(0.0);

    (
        12.0,
        y,
        button_width.min((width as f32 - 12.0).max(0.0)),
        28.0_f32.min(height as f32),
    )
}

pub fn workspace_hit_test(
    width: u32,
    height: u32,
    font: &FontRenderer,
    workspace_count: u32,
    active_workspace: u32,
    x: f64,
    y: f64,
) -> bool {
    let (left, top, button_width, button_height) =
        workspace_bounds(width, height, font, workspace_count, active_workspace);

    x >= left as f64
        && x < (left + button_width) as f64
        && y >= top as f64
        && y < (top + button_height) as f64
}

pub fn quick_settings_bounds(width: u32, height: u32) -> (f32, f32, f32, f32) {
    let x = (width as f32 - 112.0).max(8.0);
    let y = ((height as f32 - 28.0) * 0.5).max(0.0);
    (
        x,
        y,
        100.0_f32.min((width as f32 - x).max(0.0)),
        28.0_f32.min(height as f32),
    )
}

pub fn quick_settings_hit_test(width: u32, height: u32, x: f64, y: f64) -> bool {
    let (left, top, button_width, button_height) = quick_settings_bounds(width, height);
    x >= left as f64
        && x < (left + button_width) as f64
        && y >= top as f64
        && y < (top + button_height) as f64
}

/// Centered date geometry, avoiding the workspace and right-side controls.
pub fn date_bounds(
    width: u32,
    height: u32,
    font: &FontRenderer,
    label: &str,
    workspace_count: u32,
    active_workspace: u32,
    power_snapshot: Option<&vanta_system::power::PowerSnapshot>,
) -> (f32, f32, f32, f32) {
    let (workspace_x, _, workspace_width, _) =
        workspace_bounds(width, height, font, workspace_count, active_workspace);
    let left_clearance = workspace_x + workspace_width + 8.0;

    let (quick_x, _, _, _) = quick_settings_bounds(width, height);
    let right_clearance = power_snapshot
        .filter(|snapshot| battery_status(snapshot).is_some())
        .map(|snapshot| {
            let (battery_x, _, _, _) = battery_bounds(width, height, font, snapshot);
            battery_x - 8.0
        })
        .unwrap_or(quick_x - 8.0);

    let label_width = font.text_width(label, 17.5);
    let button_width = label_width + 28.0;
    let x = (width as f32 - button_width) * 0.5;
    let y = ((height as f32 - 28.0) * 0.5).max(0.0);

    if x >= left_clearance && x + button_width <= right_clearance {
        (x, y, button_width, 28.0_f32.min(height as f32))
    } else {
        (0.0, 0.0, 0.0, 0.0)
    }
}

pub fn date_hit_test(
    width: u32,
    height: u32,
    font: &FontRenderer,
    label: &str,
    workspace_count: u32,
    active_workspace: u32,
    power_snapshot: Option<&vanta_system::power::PowerSnapshot>,
    x: f64,
    y: f64,
) -> bool {
    let (left, top, button_width, button_height) = date_bounds(
        width,
        height,
        font,
        label,
        workspace_count,
        active_workspace,
        power_snapshot,
    );

    button_width > 0.0
        && x >= left as f64
        && x < (left + button_width) as f64
        && y >= top as f64
        && y < (top + button_height) as f64
}
