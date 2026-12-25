use super::{font::FontRenderer, primitives::Canvas, theme::Theme};
use crate::widgets::{card::Card, panel::Panel};
use vanta_notifications::NotificationData;

const BANNER_WIDTH: f32 = 380.0;
const BANNER_HEIGHT: f32 = 104.0;
const BANNER_MARGIN: f32 = 18.0;

pub fn banner_size() -> (u32, u32) {
    (BANNER_WIDTH as u32, BANNER_HEIGHT as u32)
}

pub fn draw_banner(
    canvas: &mut Canvas<'_>,
    font: &FontRenderer,
    width: u32,
    height: u32,
    notification: &NotificationData,
    theme: &Theme,
) {
    if width == 0 || height == 0 {
        return;
    }

    let w = width as f32;
    let h = height as f32;

    let panel = Panel {
        surface: Card {
            x: 0.0,
            y: 0.0,
            width: w,
            height: h,
            radius: 16.0,
            surface_color: theme.glass_surface,
            highlight: None,
            border_color: None,
        },
        padding: BANNER_MARGIN,
    };
    panel.draw(canvas);

    // Accent edge.
    canvas.rounded_rect_f(0.0, 18.0, 3.0, h - 36.0, 1.5, theme.accent);

    let (left, right) = panel
        .content_bounds()
        .map(|bounds| (bounds.x, bounds.x + bounds.width))
        .unwrap_or_else(|| {
            let left = BANNER_MARGIN;
            (left, (w - BANNER_MARGIN).max(left))
        });

    let app_name = if notification.app_name.trim().is_empty() {
        "Notification"
    } else {
        notification.app_name.as_str()
    };

    font.draw_text(canvas, left, 25.0, app_name, theme.text_muted, 10.5);

    let summary = truncate(&notification.summary, font, 14.0, right - left);

    font.draw_text(canvas, left, 49.0, &summary, theme.text, 14.0);

    if !notification.body.trim().is_empty() {
        let body = truncate(&notification.body, font, 11.5, right - left);

        font.draw_text(canvas, left, 72.0, &body, theme.text_muted, 11.5);
    }
}

fn truncate(text: &str, font: &FontRenderer, size: f32, max_width: f32) -> String {
    let text = text.replace('\n', " ");
    if font.text_width(&text, size) <= max_width {
        return text;
    }

    let mut result = String::new();

    for character in text.chars() {
        let mut candidate = result.clone();
        candidate.push(character);
        candidate.push('…');

        if font.text_width(&candidate, size) > max_width {
            break;
        }

        result.push(character);
    }

    result.push('…');
    result
}
