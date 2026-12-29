use super::{font::FontRenderer, primitives::Canvas, theme::Theme};
use crate::{
    world_clock_preferences::WorldClockCity, world_clock_search_worker::WorldClockSearchResult,
};

#[derive(Clone, Debug)]
pub struct WorldClockEntry {
    pub city: String,
    pub timezone: String,
    pub time: String,
    pub date: String,
    pub utc_offset: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldClockAction {
    TogglePicker,
    Add(usize),
    Remove(usize),
}

pub fn world_clock_action_hit_test(
    x: f64,
    y: f64,
    city_count: usize,
    available_count: usize,
    selected: usize,
    picker_open: bool,
) -> Option<WorldClockAction> {
    if (338.0..=422.0).contains(&x) && (172.0..=201.0).contains(&y) {
        return Some(WorldClockAction::TogglePicker);
    }

    if picker_open {
        if (22.0..=418.0).contains(&x) && y >= 232.0 {
            let relative_y = y - 232.0;
            let visible_count = available_count.min(5);
            let visible_start = selected
                .saturating_sub(visible_count / 2)
                .min(available_count.saturating_sub(visible_count));
            let row = (relative_y / 58.0) as usize;
            if row < visible_count && relative_y % 58.0 <= 52.0 {
                return Some(WorldClockAction::Add(visible_start + row));
            }
        }
    } else if (392.0..=422.0).contains(&x) && y >= 210.0 {
        let relative_y = y - 210.0;
        let row = (relative_y / 55.0) as usize;
        if row < city_count && relative_y % 55.0 <= 50.0 {
            return Some(WorldClockAction::Remove(row));
        }
    }

    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarTab {
    Calendar,
    WorldClock,
    Alarm,
    Timer,
    Weather,
}

impl CalendarTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Calendar => "Calendar",
            Self::WorldClock => "World",
            Self::Alarm => "Alarm",
            Self::Timer => "Timer",
            Self::Weather => "Weather",
        }
    }
}

pub fn tab_hit_test(x: f64, y: f64) -> Option<CalendarTab> {
    if !(24.0..=66.0).contains(&y) || !(174.0..=424.0).contains(&x) {
        return None;
    }
    match ((x - 176.0) / 49.6) as usize {
        0 => Some(CalendarTab::Calendar),
        1 => Some(CalendarTab::WorldClock),
        2 => Some(CalendarTab::Alarm),
        3 => Some(CalendarTab::Timer),
        4 => Some(CalendarTab::Weather),
        _ => None,
    }
}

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
    active_tab: CalendarTab,
    year: i32,
    month: u32,
    selected_day: u32,
    entrance: f32,
    notifications: &[vanta_notifications::NotificationData],
    world_clocks: &[WorldClockEntry],
    world_clock_cities: &[WorldClockCity],
    world_clock_picker_open: bool,
    world_clock_picker_query: &str,
    world_clock_picker_cursor: usize,
    world_clock_picker_all_selected: bool,
    world_clock_picker_caret_visible: bool,
    world_clock_picker_selected: usize,
    world_clock_search_results: &[WorldClockSearchResult],
    world_clock_search_status: &str,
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

    let tabs = [
        CalendarTab::Calendar,
        CalendarTab::WorldClock,
        CalendarTab::Alarm,
        CalendarTab::Timer,
        CalendarTab::Weather,
    ];
    // Keep navigation in the unused right side of the clock header.
    for (i, tab) in tabs.iter().enumerate() {
        let x = 176.0 + i as f32 * 49.6;
        if *tab == active_tab {
            canvas.rounded_rect_f(x, 29.0, 46.0, 29.0, 10.0, colors.quick_active);
        }
        let label = tab.label();
        let label_width = font.text_width(label, 9.5);
        let label_x = x + (46.0 - label_width) * 0.5;

        font.draw_text(
            canvas,
            label_x,
            48.0,
            label,
            if *tab == active_tab {
                colors.text
            } else {
                colors.text_muted
            },
            9.5,
        );
    }

    let time = format!("{:02}:{:02}", date.hour, date.minute);
    font.draw_text(canvas, 28.0, 48.0, &time, colors.text, 31.0);
    let date_line = format!("{} {}, {}", month_name(date.month), date.day, date.year);
    font.draw_text(canvas, 30.0, 72.0, &date_line, colors.text_muted, 12.0);

    if active_tab != CalendarTab::Calendar {
        let description = match active_tab {
            CalendarTab::WorldClock => "World time zones",
            CalendarTab::Alarm => "Manage your alarms",
            CalendarTab::Timer => "Countdown timer",
            CalendarTab::Weather => "Local weather",
            CalendarTab::Calendar => "",
        };
        font.draw_text(canvas, 28.0, 139.0, active_tab.label(), colors.text, 22.0);
        font.draw_text(canvas, 28.0, 164.0, description, colors.text_muted, 12.0);
        if active_tab == CalendarTab::WorldClock {
            if world_clock_picker_open {
                canvas.rounded_rect_f(22.0, 174.0, 306.0, 27.0, 9.0, colors.glass_surface);
                if world_clock_picker_all_selected && !world_clock_picker_query.is_empty() {
                    canvas.rounded_rect_f(
                        33.0,
                        179.0,
                        (world_clock_picker_query.chars().count() as f32 * 6.0).min(292.0),
                        16.0,
                        2.0,
                        colors.accent,
                    );
                }
                font.draw_text(
                    canvas,
                    34.0,
                    192.0,
                    if world_clock_picker_query.is_empty() {
                        "Search cities or countries..."
                    } else {
                        world_clock_picker_query
                    },
                    if world_clock_picker_query.is_empty() {
                        colors.text_muted
                    } else {
                        colors.text
                    },
                    10.0,
                );
                if world_clock_picker_caret_visible {
                    let cursor_x = if world_clock_picker_query.is_empty() {
                        34.0
                    } else {
                        34.0 + world_clock_picker_cursor as f32 * 6.0
                    };
                    canvas.rounded_rect_f(cursor_x.min(326.0), 181.0, 1.4, 13.0, 0.7, colors.text);
                }
            } else {
                font.draw_text(
                    canvas,
                    28.0,
                    190.0,
                    "Clocks around the world",
                    colors.text,
                    13.0,
                );
            }

            canvas.rounded_rect_f(342.0, 174.0, 78.0, 27.0, 9.0, colors.quick_active);
            font.draw_text(
                canvas,
                352.0,
                192.0,
                if world_clock_picker_open {
                    "Done"
                } else {
                    "+ Add city"
                },
                colors.text,
                10.0,
            );

            if world_clock_picker_open {
                if world_clock_search_results.is_empty() {
                    let status = if world_clock_search_status.is_empty() {
                        "Start typing a city or country..."
                    } else {
                        world_clock_search_status
                    };
                    font.draw_text(canvas, 28.0, 244.0, status, colors.text_muted, 10.0);
                } else {
                    let count_label = format!(
                        "{} {}",
                        world_clock_search_results.len(),
                        if world_clock_search_results.len() == 1 {
                            "MATCH"
                        } else {
                            "MATCHES"
                        }
                    );
                    font.draw_text(canvas, 28.0, 222.0, &count_label, colors.text_muted, 8.0);
                    font.draw_text(
                        canvas,
                        340.0,
                        222.0,
                        "↑ ↓  ENTER TO ADD",
                        colors.text_muted,
                        7.0,
                    );
                }

                let visible_count = world_clock_search_results.len().min(5);
                let visible_start = world_clock_picker_selected
                    .saturating_sub(visible_count / 2)
                    .min(
                        world_clock_search_results
                            .len()
                            .saturating_sub(visible_count),
                    );
                for (index, result) in world_clock_search_results
                    .iter()
                    .enumerate()
                    .skip(visible_start)
                    .take(5)
                {
                    let row = index - visible_start;
                    let y = 232.0 + row as f32 * 58.0;
                    let selected = index == world_clock_picker_selected;

                    canvas.rounded_rect_f(
                        22.0,
                        y,
                        width as f32 - 44.0,
                        52.0,
                        11.0,
                        if selected {
                            colors.quick_active
                        } else {
                            colors.glass_surface
                        },
                    );

                    if selected {
                        canvas.rounded_rect_f(22.0, y + 10.0, 3.0, 32.0, 1.5, colors.accent);
                    }

                    font.draw_text(canvas, 36.0, y + 22.0, &result.city, colors.text, 11.0);
                    font.draw_text(
                        canvas,
                        36.0,
                        y + 40.0,
                        &result.details(),
                        colors.text_muted,
                        8.0,
                    );

                    canvas.rounded_rect_f(
                        382.0,
                        y + 14.0,
                        26.0,
                        24.0,
                        8.0,
                        if selected {
                            colors.panel_accent
                        } else {
                            colors.glass_highlight
                        },
                    );
                    font.draw_text(
                        canvas,
                        390.0,
                        y + 32.0,
                        "+",
                        if selected { colors.text } else { colors.accent },
                        13.0,
                    );
                }
            } else {
                if world_clocks.is_empty() {
                    font.draw_text(
                        canvas,
                        28.0,
                        235.0,
                        "Waiting for city times...",
                        colors.text_muted,
                        12.0,
                    );
                }

                for (index, clock) in world_clocks.iter().take(6).enumerate() {
                    let y = 210.0 + index as f32 * 55.0;

                    canvas.rounded_rect_f(
                        22.0,
                        y,
                        width as f32 - 44.0,
                        50.0,
                        12.0,
                        colors.glass_surface,
                    );

                    font.draw_text(canvas, 36.0, y + 17.0, &clock.city, colors.text, 11.0);
                    font.draw_text(
                        canvas,
                        36.0,
                        y + 32.0,
                        &clock.timezone,
                        colors.text_muted,
                        8.0,
                    );
                    font.draw_text(canvas, 36.0, y + 44.0, &clock.date, colors.text_muted, 8.0);
                    font.draw_text(canvas, 275.0, y + 23.0, &clock.time, colors.text, 17.0);
                    font.draw_text(
                        canvas,
                        275.0,
                        y + 40.0,
                        &clock.utc_offset,
                        colors.text_muted,
                        8.0,
                    );
                    font.draw_text(canvas, 401.0, y + 30.0, "×", colors.text_muted, 13.0);
                }
            }

            return;
        }

        font.draw_text(
            canvas,
            28.0,
            245.0,
            "This view is being implemented.",
            colors.text_muted,
            11.0,
        );
        return;
    }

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
