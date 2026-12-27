use super::{font::FontRenderer, primitives::Canvas, theme::Theme};

#[derive(Clone, Copy, Debug)]
pub struct LocalDateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub weekday: usize,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

pub fn now() -> Option<LocalDateTime> {
    let timestamp = unsafe { libc::time(std::ptr::null_mut()) };
    let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
    let result = unsafe { libc::localtime_r(&timestamp, local.as_mut_ptr()) };
    if result.is_null() {
        return None;
    }
    let local = unsafe { local.assume_init() };
    Some(LocalDateTime {
        year: local.tm_year + 1900,
        month: (local.tm_mon + 1) as u32,
        day: local.tm_mday as u32,
        weekday: local.tm_wday as usize,
        hour: local.tm_hour as u32,
        minute: local.tm_min as u32,
        second: local.tm_sec as u32,
    })
}

pub fn date_label() -> String {
    let Some(date) = now() else {
        return "Date unavailable".to_owned();
    };

    const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];

    format!(
        "{}, {} {} {} · {:02}:{:02}:{:02}",
        WEEKDAYS[date.weekday.min(6)],
        date.day,
        MONTHS[(date.month.saturating_sub(1) as usize).min(11)],
        date.year,
        date.hour,
        date.minute,
        date.second
    )
}

pub fn month_name(month: u32) -> &'static str {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    MONTHS[(month.saturating_sub(1) as usize).min(11)]
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 30,
    }
}

// Monday-first calendar offset.
pub fn month_offset(year: i32, month: u32) -> usize {
    let mut y = year;
    let mut m = month as i32;
    if m < 3 {
        y -= 1;
        m += 12;
    }
    let k = y % 100;
    let j = y / 100;
    let h = (1 + (13 * (m + 1)) / 5 + k + k / 4 + j / 4 + 5 * j) % 7;
    ((h + 5) % 7) as usize
}

pub fn month_hit_test(x: f64, y: f64) -> Option<i32> {
    // Match the rendered arrow row (baseline Y=145).
    if (120.0..=160.0).contains(&y) && (18.0..=62.0).contains(&x) {
        Some(-1)
    } else if (120.0..=160.0).contains(&y) && (378.0..=422.0).contains(&x) {
        Some(1)
    } else {
        None
    }
}

pub fn day_hit_test(x: f64, y: f64, year: i32, month: u32) -> Option<u32> {
    const LEFT: f64 = 28.0;
    const TOP: f64 = 225.0;
    const CELL_W: f64 = 55.0;
    const CELL_H: f64 = 39.0;
    if x < LEFT || x >= LEFT + CELL_W * 7.0 || y < TOP || y >= TOP + CELL_H * 6.0 {
        return None;
    }
    let col = ((x - LEFT) / CELL_W) as usize;
    let row = ((y - TOP) / CELL_H) as usize;
    let day = row * 7 + col + 1;
    let day = day as i32 - month_offset(year, month) as i32;
    (day > 0 && day <= days_in_month(year, month) as i32).then_some(day as u32)
}

pub fn draw(
    canvas: &mut Canvas<'_>,
    font: &FontRenderer,
    width: u32,
    height: u32,
    date: LocalDateTime,
    year: i32,
    month: u32,
    selected_day: u32,
    entrance: f32,
    notifications: &[vanta_notifications::NotificationData],
    colors: &Theme,
) {
    if width == 0 || height == 0 {
        return;
    }
    canvas.multiply_opacity(entrance.clamp(0.0, 1.0));
    canvas.rounded_rect_f(
        0.0,
        0.0,
        width as f32,
        height as f32,
        22.0,
        colors.quick_panel,
    );
    canvas.rounded_rect_f(
        1.0,
        1.0,
        width as f32 - 2.0,
        height as f32 - 2.0,
        21.0,
        colors.glass_surface,
    );

    let time = format!("{:02}:{:02}", date.hour, date.minute);
    font.draw_text(canvas, 28.0, 48.0, &time, colors.text, 31.0);
    let date_line = format!("{} {}, {}", month_name(date.month), date.day, date.year);
    font.draw_text(canvas, 30.0, 72.0, &date_line, colors.text_muted, 12.0);

    font.draw_text(
        canvas,
        28.0,
        112.0,
        &format!("{} {}", month_name(month), year),
        colors.text,
        17.0,
    );
    font.draw_text(canvas, 30.0, 145.0, "‹", colors.text, 25.0);
    font.draw_text(canvas, 390.0, 145.0, "›", colors.text, 25.0);

    let weekdays = ["M", "T", "W", "T", "F", "S", "S"];
    for (i, label) in weekdays.iter().enumerate() {
        font.draw_text(
            canvas,
            46.0 + i as f32 * 55.0,
            204.0,
            label,
            colors.text_muted,
            10.0,
        );
    }

    let offset = month_offset(year, month);
    let total = days_in_month(year, month);
    for day in 1..=total {
        let index = offset + day as usize - 1;
        let col = index % 7;
        let row = index / 7;
        let x = 28.0 + col as f32 * 55.0;
        let y = 225.0 + row as f32 * 39.0;
        let today = year == date.year && month == date.month && day == date.day;
        let selected = day == selected_day;
        if selected || today {
            canvas.rounded_rect_f(
                x + 7.0,
                y + 2.0,
                34.0,
                32.0,
                12.0,
                if selected {
                    colors.accent
                } else {
                    colors.quick_active
                },
            );
        }
        let label = day.to_string();
        let color = if selected {
            colors.text
        } else {
            colors.text_muted
        };
        font.draw_text(canvas, x + 18.0, y + 23.0, &label, color, 11.0);
    }

    canvas.rounded_rect_f(
        20.0,
        470.0,
        width as f32 - 40.0,
        1.0,
        0.5,
        colors.glass_edge,
    );
    font.draw_text(canvas, 28.0, 496.0, "Notifications", colors.text, 14.0);

    if notifications.is_empty() {
        font.draw_text(
            canvas,
            28.0,
            530.0,
            "No recent notifications",
            colors.text_muted,
            11.0,
        );
    } else {
        let mut y = 526.0;
        for notification in notifications.iter().rev().take(2) {
            font.draw_text(canvas, 28.0, y, &notification.app_name, colors.accent, 10.0);
            let summary: String = notification.summary.chars().take(48).collect();
            font.draw_text(canvas, 28.0, y + 18.0, &summary, colors.text, 11.0);
            y += 42.0;
        }
    }
}
