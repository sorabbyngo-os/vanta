use super::{font::FontRenderer, primitives::Canvas, theme::Theme};
use crate::{
    alarm_preferences::Alarm, weather_preferences::WeatherSnapshot,
    weather_worker::WeatherSearchResult, world_clock_preferences::WorldClockCity,
    world_clock_search_worker::WorldClockSearchResult,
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
pub enum WeatherAction {
    TogglePicker,
    Select(usize),
    Refresh,
}

pub fn weather_timeline_contains(x: f64, y: f64) -> bool {
    (22.0..=418.0).contains(&x) && (214.0..=421.0).contains(&y)
}

pub fn weather_action_hit_test(
    x: f64,
    y: f64,
    available_count: usize,
    selected: usize,
    picker_open: bool,
) -> Option<WeatherAction> {
    if (342.0..=422.0).contains(&x) && (172.0..=201.0).contains(&y) {
        if picker_open {
            return Some(WeatherAction::TogglePicker);
        }
        if x <= 380.0 {
            return Some(WeatherAction::Refresh);
        }
        return Some(WeatherAction::TogglePicker);
    }

    if picker_open {
        if (22.0..=418.0).contains(&x) && y >= 232.0 {
            let visible_count = available_count.min(4);
            let visible_start = selected
                .saturating_sub(visible_count / 2)
                .min(available_count.saturating_sub(visible_count));
            let relative_y = y - 232.0;
            let row = (relative_y / 55.0) as usize;
            if row < visible_count && relative_y % 55.0 <= 50.0 {
                return Some(WeatherAction::Select(visible_start + row));
            }
        }
    }

    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlarmAction {
    Add,
    Toggle(usize),
    Remove(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlarmEditorAction {
    FocusTime,
    FocusLabel,
    ToggleDay(usize),
    Save,
    Cancel,
}

pub fn alarm_editor_action_hit_test(x: f64, y: f64) -> Option<AlarmEditorAction> {
    if (75.0..=365.0).contains(&x) && (265.0..=315.0).contains(&y) {
        return Some(AlarmEditorAction::FocusTime);
    }
    if (75.0..=365.0).contains(&x) && (335.0..=385.0).contains(&y) {
        return Some(AlarmEditorAction::FocusLabel);
    }
    if (395.0..=430.0).contains(&y) && (75.0..=357.0).contains(&x) {
        let index = ((x - 75.0) / 41.0) as usize;
        if index < 7 && x <= 111.0 + index as f64 * 41.0 {
            return Some(AlarmEditorAction::ToggleDay(index));
        }
    }
    if (245.0..=350.0).contains(&x) && (450.0..=490.0).contains(&y) {
        return Some(AlarmEditorAction::Save);
    }
    if (125.0..=230.0).contains(&x) && (450.0..=490.0).contains(&y) {
        return Some(AlarmEditorAction::Cancel);
    }
    None
}

pub fn alarm_action_hit_test(x: f64, y: f64, alarm_count: usize) -> Option<AlarmAction> {
    if (338.0..=422.0).contains(&x) && (172.0..=201.0).contains(&y) {
        return Some(AlarmAction::Add);
    }

    if y >= 210.0 {
        let relative_y = y - 210.0;
        let row = (relative_y / 55.0) as usize;

        if row < alarm_count && relative_y % 55.0 <= 50.0 {
            if (322.0..=382.0).contains(&x) {
                return Some(AlarmAction::Toggle(row));
            }
            if (390.0..=422.0).contains(&x) {
                return Some(AlarmAction::Remove(row));
            }
        }
    }

    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerMode {
    Countdown,
    Stopwatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerAction {
    AdjustHours(i64),
    AdjustMinutes(i64),
    AdjustSeconds(i64),
    StartPause,
    Reset,
    SwitchMode(TimerMode),
    StopwatchStartPause,
    StopwatchLap,
    StopwatchReset,
}

pub fn timer_action_hit_test(x: f64, y: f64, mode: TimerMode) -> Option<TimerAction> {
    if (178.0..=204.0).contains(&y) {
        if (28.0..=212.0).contains(&x) {
            return Some(TimerAction::SwitchMode(TimerMode::Countdown));
        }
        if (228.0..=412.0).contains(&x) {
            return Some(TimerAction::SwitchMode(TimerMode::Stopwatch));
        }
        return None;
    }

    if mode == TimerMode::Stopwatch {
        if (28.0..=150.0).contains(&x) && (390.0..=440.0).contains(&y) {
            return Some(TimerAction::StopwatchStartPause);
        }
        if (164.0..=286.0).contains(&x) && (390.0..=440.0).contains(&y) {
            return Some(TimerAction::StopwatchLap);
        }
        if (300.0..=412.0).contains(&x) && (390.0..=440.0).contains(&y) {
            return Some(TimerAction::StopwatchReset);
        }
        return None;
    }
    if (316.0..=356.0).contains(&y) {
        let unit = if (28.0..=151.0).contains(&x) {
            0
        } else if (158.0..=282.0).contains(&x) {
            1
        } else if (289.0..=412.0).contains(&x) {
            2
        } else {
            return None;
        };

        let increase = x > match unit {
            0 => 89.0,
            1 => 220.0,
            _ => 350.0,
        };

        return Some(match (unit, increase) {
            (0, false) => TimerAction::AdjustHours(-1),
            (0, true) => TimerAction::AdjustHours(1),
            (1, false) => TimerAction::AdjustMinutes(-1),
            (1, true) => TimerAction::AdjustMinutes(1),
            (2, false) => TimerAction::AdjustSeconds(-1),
            _ => TimerAction::AdjustSeconds(1),
        });
    }

    if (48.0..=218.0).contains(&x) && (390.0..=440.0).contains(&y) {
        return Some(TimerAction::StartPause);
    }
    if (238.0..=392.0).contains(&x) && (390.0..=440.0).contains(&y) {
        return Some(TimerAction::Reset);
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
    alarms: &[Alarm],
    alarm_editor_open: bool,
    alarm_editor_time: &str,
    alarm_editor_label: &str,
    alarm_editor_label_focused: bool,
    alarm_editor_days: u8,
    alarm_editor_caret_visible: bool,
    alarm_editor_error: &str,
    world_clock_cities: &[WorldClockCity],
    world_clock_picker_open: bool,
    world_clock_picker_query: &str,
    world_clock_picker_cursor: usize,
    world_clock_picker_all_selected: bool,
    world_clock_picker_caret_visible: bool,
    world_clock_picker_selected: usize,
    world_clock_search_results: &[WorldClockSearchResult],
    world_clock_search_status: &str,
    weather_snapshot: Option<&WeatherSnapshot>,
    weather_scroll_offset: f64,
    weather_status: &str,
    weather_search_open: bool,
    weather_search_query: &str,
    weather_search_cursor: usize,
    weather_search_all_selected: bool,
    weather_search_caret_visible: bool,
    weather_search_selected: usize,
    weather_search_results: &[WeatherSearchResult],
    weather_search_status: &str,
    timer_mode: TimerMode,
    stopwatch_elapsed_ms: u64,
    stopwatch_running: bool,
    stopwatch_laps_ms: &[u64],
    timer_duration_seconds: u64,
    timer_remaining_seconds: u64,
    timer_running: bool,
    timer_paused: bool,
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

        if active_tab == CalendarTab::Alarm {
            canvas.rounded_rect_f(338.0, 172.0, 84.0, 29.0, 10.0, colors.quick_active);
            font.draw_text(canvas, 357.0, 191.0, "+ Add", colors.text, 10.0);

            if alarms.is_empty() {
                font.draw_text(
                    canvas,
                    28.0,
                    245.0,
                    "No alarms yet. Add one to get started.",
                    colors.text_muted,
                    11.0,
                );
            }

            for (index, alarm) in alarms.iter().take(6).enumerate() {
                let y = 210.0 + index as f32 * 55.0;

                canvas.rounded_rect_f(
                    22.0,
                    y,
                    width as f32 - 44.0,
                    50.0,
                    12.0,
                    colors.glass_surface,
                );

                font.draw_text(
                    canvas,
                    36.0,
                    y + 24.0,
                    &alarm.time_text(),
                    colors.text,
                    19.0,
                );
                font.draw_text(canvas, 119.0, y + 20.0, &alarm.label, colors.text, 10.0);
                font.draw_text(
                    canvas,
                    119.0,
                    y + 36.0,
                    &alarm.days_text(),
                    colors.text_muted,
                    8.0,
                );

                canvas.rounded_rect_f(
                    326.0,
                    y + 13.0,
                    54.0,
                    25.0,
                    12.0,
                    if alarm.enabled {
                        colors.quick_active
                    } else {
                        colors.glass_highlight
                    },
                );
                canvas.rounded_rect_f(
                    if alarm.enabled { 355.0 } else { 329.0 },
                    y + 16.0,
                    19.0,
                    19.0,
                    9.5,
                    if alarm.enabled {
                        colors.accent
                    } else {
                        colors.text_muted
                    },
                );

                font.draw_text(canvas, 395.0, y + 32.0, "×", colors.text_muted, 15.0);
            }

            if alarms.len() > 6 {
                font.draw_text(
                    canvas,
                    28.0,
                    555.0,
                    &format!("{} more alarms", alarms.len() - 6),
                    colors.text_muted,
                    9.0,
                );
            }

            if alarm_editor_open {
                canvas.rounded_rect_f(
                    0.0,
                    0.0,
                    width as f32,
                    height as f32,
                    20.0,
                    colors.quick_panel,
                );
                canvas.rounded_rect_f(45.0, 205.0, 350.0, 305.0, 20.0, colors.glass_surface);
                font.draw_text(canvas, 75.0, 239.0, "New daily alarm", colors.text, 19.0);

                font.draw_text(
                    canvas,
                    76.0,
                    258.0,
                    "TIME (24-HOUR)",
                    colors.text_muted,
                    9.0,
                );
                canvas.rounded_rect_f(
                    75.0,
                    265.0,
                    290.0,
                    50.0,
                    11.0,
                    if !alarm_editor_label_focused {
                        colors.quick_active
                    } else {
                        colors.glass_highlight
                    },
                );
                let time_placeholder = alarm_editor_time.is_empty();
                font.draw_text(
                    canvas,
                    91.0,
                    296.0,
                    if time_placeholder {
                        "HH:MM"
                    } else {
                        alarm_editor_time
                    },
                    if time_placeholder {
                        colors.text_muted
                    } else {
                        colors.text
                    },
                    17.0,
                );
                if !alarm_editor_label_focused && alarm_editor_caret_visible {
                    let caret_x = if time_placeholder {
                        91.0
                    } else {
                        93.0 + font.text_width(alarm_editor_time, 17.0)
                    };
                    canvas.rounded_rect_f(caret_x.min(354.0), 276.0, 1.6, 22.0, 0.8, colors.text);
                }

                font.draw_text(canvas, 76.0, 328.0, "LABEL", colors.text_muted, 9.0);
                canvas.rounded_rect_f(
                    75.0,
                    335.0,
                    290.0,
                    50.0,
                    11.0,
                    if alarm_editor_label_focused {
                        colors.quick_active
                    } else {
                        colors.glass_highlight
                    },
                );
                let label_placeholder = alarm_editor_label.is_empty();
                font.draw_text(
                    canvas,
                    91.0,
                    366.0,
                    if label_placeholder {
                        "Alarm name..."
                    } else {
                        alarm_editor_label
                    },
                    if label_placeholder {
                        colors.text_muted
                    } else {
                        colors.text
                    },
                    12.0,
                );
                if alarm_editor_label_focused && alarm_editor_caret_visible {
                    let caret_x = if label_placeholder {
                        91.0
                    } else {
                        93.0 + font.text_width(alarm_editor_label, 12.0)
                    };
                    canvas.rounded_rect_f(caret_x.min(354.0), 347.0, 1.5, 16.0, 0.7, colors.text);
                }

                font.draw_text(canvas, 76.0, 393.0, "REPEAT", colors.text_muted, 9.0);
                let day_names = ["M", "T", "W", "T", "F", "S", "S"];
                for (index, day) in day_names.iter().enumerate() {
                    let x = 75.0 + index as f32 * 41.0;
                    let selected = alarm_editor_days & (1 << index) != 0;
                    canvas.rounded_rect_f(
                        x,
                        399.0,
                        36.0,
                        30.0,
                        9.0,
                        if selected {
                            colors.quick_active
                        } else {
                            colors.glass_highlight
                        },
                    );
                    let text_width = font.text_width(day, 10.0);
                    font.draw_text(
                        canvas,
                        x + (36.0 - text_width) * 0.5,
                        419.0,
                        day,
                        if selected {
                            colors.text
                        } else {
                            colors.text_muted
                        },
                        10.0,
                    );
                }

                if !alarm_editor_error.is_empty() {
                    font.draw_text(canvas, 76.0, 445.0, alarm_editor_error, colors.accent, 9.0);
                }

                canvas.rounded_rect_f(125.0, 450.0, 105.0, 40.0, 10.0, colors.glass_highlight);
                font.draw_text(canvas, 157.0, 475.0, "Cancel", colors.text, 10.0);
                canvas.rounded_rect_f(245.0, 450.0, 105.0, 40.0, 10.0, colors.quick_active);
                font.draw_text(canvas, 279.0, 475.0, "Save", colors.text, 10.0);
            }

            return;
        }

        if active_tab == CalendarTab::Weather {
            if weather_search_open {
                canvas.rounded_rect_f(22.0, 174.0, 306.0, 27.0, 9.0, colors.glass_surface);
                if weather_search_all_selected && !weather_search_query.is_empty() {
                    canvas.rounded_rect_f(
                        33.0,
                        179.0,
                        (weather_search_query.chars().count() as f32 * 6.0).min(292.0),
                        16.0,
                        2.0,
                        colors.accent,
                    );
                }
                font.draw_text(
                    canvas,
                    34.0,
                    192.0,
                    if weather_search_query.is_empty() {
                        "Search city or country..."
                    } else {
                        weather_search_query
                    },
                    if weather_search_query.is_empty() {
                        colors.text_muted
                    } else {
                        colors.text
                    },
                    10.0,
                );
                if weather_search_caret_visible {
                    let cursor_x = 34.0
                        + weather_search_query
                            .chars()
                            .take(weather_search_cursor)
                            .count() as f32
                            * 6.0;
                    canvas.rounded_rect_f(cursor_x.min(326.0), 181.0, 1.4, 13.0, 0.7, colors.text);
                }
            } else if let Some(snapshot) = weather_snapshot {
                font.draw_text(
                    canvas,
                    28.0,
                    190.0,
                    &snapshot.location.display_name(),
                    colors.text,
                    12.0,
                );
            } else {
                font.draw_text(
                    canvas,
                    28.0,
                    190.0,
                    "Choose a city to get a forecast",
                    colors.text_muted,
                    10.0,
                );
            }

            if weather_search_open {
                canvas.rounded_rect_f(342.0, 174.0, 78.0, 27.0, 9.0, colors.quick_active);
                font.draw_text(canvas, 368.0, 192.0, "Done", colors.text, 10.0);
            } else {
                canvas.rounded_rect_f(342.0, 174.0, 38.0, 27.0, 9.0, colors.quick_active);
                canvas.rounded_rect_f(384.0, 174.0, 36.0, 27.0, 9.0, colors.quick_active);
                font.draw_text(canvas, 346.0, 192.0, "Update", colors.text, 8.0);
                font.draw_text(canvas, 389.0, 192.0, "City", colors.text, 8.0);
            }

            if weather_search_open {
                if weather_search_results.is_empty() {
                    let status = if weather_search_status.is_empty() {
                        "Start typing a city or country..."
                    } else {
                        weather_search_status
                    };
                    font.draw_text(canvas, 28.0, 244.0, status, colors.text_muted, 10.0);
                } else {
                    font.draw_text(
                        canvas,
                        28.0,
                        222.0,
                        &format!("{} LOCATIONS", weather_search_results.len()),
                        colors.text_muted,
                        8.0,
                    );
                    font.draw_text(canvas, 335.0, 222.0, "↑ ↓  ENTER", colors.text_muted, 8.0);
                }

                let count = weather_search_results.len().min(4);
                let start = weather_search_selected
                    .saturating_sub(count / 2)
                    .min(weather_search_results.len().saturating_sub(count));
                for (index, result) in weather_search_results
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take(4)
                {
                    let y = 232.0 + (index - start) as f32 * 55.0;
                    let selected = index == weather_search_selected;
                    canvas.rounded_rect_f(
                        22.0,
                        y,
                        width as f32 - 44.0,
                        50.0,
                        10.0,
                        if selected {
                            colors.quick_active
                        } else {
                            colors.glass_surface
                        },
                    );
                    font.draw_text(
                        canvas,
                        36.0,
                        y + 21.0,
                        &result.location.name,
                        colors.text,
                        11.0,
                    );
                    font.draw_text(
                        canvas,
                        36.0,
                        y + 39.0,
                        &result.details(),
                        colors.text_muted,
                        8.0,
                    );
                }
                return;
            }

            if let Some(snapshot) = weather_snapshot {
                let current = &snapshot.current;

                // Compact current conditions; the hourly timeline is the main view.
                canvas.rounded_rect_f(22.0, 214.0, 396.0, 207.0, 15.0, colors.glass_surface);
                font.draw_text(
                    canvas,
                    36.0,
                    235.0,
                    "NEXT 7 DAYS · HOURLY",
                    colors.text_muted,
                    8.0,
                );
                font.draw_text(
                    canvas,
                    310.0,
                    235.0,
                    &format!("NOW  {:.0}°", current.temperature),
                    colors.text,
                    9.0,
                );

                if snapshot.hours.is_empty() {
                    font.draw_text(
                        canvas,
                        38.0,
                        285.0,
                        "Hourly forecast is not in this saved copy.",
                        colors.text,
                        10.0,
                    );
                    font.draw_text(
                        canvas,
                        38.0,
                        305.0,
                        "Refresh while online to load the 7-day timeline.",
                        colors.text_muted,
                        8.0,
                    );
                } else {
                    const CARD_WIDTH: f32 = 86.0;
                    const CARD_GAP: f32 = 8.0;
                    const CARD_STEP: f64 = (CARD_WIDTH + CARD_GAP) as f64;
                    const VIEW_LEFT: f32 = 28.0;
                    const VIEW_RIGHT: f32 = 412.0;
                    const VIEW_WIDTH: f64 = (VIEW_RIGHT - VIEW_LEFT) as f64;

                    let start_index = snapshot.current_hour_index();
                    let visible_hours = &snapshot.hours[start_index..];
                    let max_scroll = (visible_hours.len() as f64 * CARD_STEP - VIEW_WIDTH).max(0.0);
                    let scroll = weather_scroll_offset.clamp(0.0, max_scroll);

                    for (index, hour) in visible_hours.iter().enumerate() {
                        let x = VIEW_LEFT + index as f32 * CARD_STEP as f32 - scroll as f32;

                        // Draw complete cards only; no content leaks outside the timeline.
                        if x < VIEW_LEFT || x + CARD_WIDTH > VIEW_RIGHT {
                            continue;
                        }

                        let date = hour.time.split('T').next().unwrap_or(&hour.time);
                        let time = hour.time.split('T').nth(1).unwrap_or("");
                        let date_label = date.get(5..).unwrap_or(date).replace('-', "/");
                        let hour_label = time.get(..5).unwrap_or(time);

                        canvas.rounded_rect_f(
                            x,
                            246.0,
                            CARD_WIDTH,
                            164.0,
                            10.0,
                            colors.glass_highlight,
                        );

                        font.draw_text(canvas, x + 7.0, 262.0, &date_label, colors.text_muted, 7.0);
                        font.draw_text(canvas, x + 7.0, 278.0, hour_label, colors.text, 9.0);

                        draw_weather_icon(
                            canvas,
                            x + CARD_WIDTH * 0.5,
                            307.0,
                            hour.weather_code,
                            hour.is_day,
                        );

                        // Sunrise and sunset belong inside the matching hourly card.
                        if let Some(day) = snapshot.days.iter().find(|day| day.date == date) {
                            let hour_of_day = time.get(..2).unwrap_or("");

                            let sunrise = day
                                .sunrise
                                .split('T')
                                .nth(1)
                                .filter(|event| event.get(..2) == Some(hour_of_day));

                            let sunset = day
                                .sunset
                                .split('T')
                                .nth(1)
                                .filter(|event| event.get(..2) == Some(hour_of_day));

                            if let Some(event_time) = sunrise {
                                draw_sun_horizon(canvas, x + 14.0, 329.0, true, 0xFFFFD447);
                                font.draw_text(
                                    canvas,
                                    x + 27.0,
                                    333.0,
                                    event_time.get(..5).unwrap_or(event_time),
                                    0xFFFFE38A,
                                    7.0,
                                );
                            } else if let Some(event_time) = sunset {
                                draw_sun_horizon(canvas, x + 14.0, 329.0, false, 0xFFFF5555);
                                font.draw_text(
                                    canvas,
                                    x + 27.0,
                                    333.0,
                                    event_time.get(..5).unwrap_or(event_time),
                                    0xFFFF8585,
                                    7.0,
                                );
                            }
                        }

                        font.draw_text(
                            canvas,
                            x + 7.0,
                            350.0,
                            &format!("{:.0}°C", hour.temperature),
                            colors.text,
                            12.0,
                        );

                        // Rain is the primary hourly metric.
                        canvas.rounded_rect_f(
                            x + 5.0,
                            359.0,
                            CARD_WIDTH - 10.0,
                            29.0,
                            7.0,
                            0x443D83B8,
                        );
                        canvas.rounded_rect_f(x + 10.0, 366.0, 4.0, 10.0, 2.0, 0xFF78A9FF);
                        font.draw_text(
                            canvas,
                            x + 19.0,
                            372.0,
                            &format!("{}%", hour.precipitation_probability),
                            0xFFDCEBFF,
                            10.0,
                        );
                        font.draw_text(
                            canvas,
                            x + 7.0,
                            402.0,
                            &format!("{:.1} mm", hour.precipitation),
                            colors.text_muted,
                            8.0,
                        );

                        // Cloud cover indicator.
                        canvas.rounded_rect_f(x + 53.0, 392.0, 5.0, 5.0, 2.5, 0xFFE0E9F5);
                        font.draw_text(
                            canvas,
                            x + 61.0,
                            402.0,
                            &format!("{}%", hour.cloud_cover),
                            colors.text_muted,
                            7.0,
                        );
                    }

                    // Timeline position indicator.
                    let track_x = 36.0_f32;
                    let track_width = 368.0_f32;
                    canvas.rounded_rect_f(track_x, 414.0, track_width, 2.0, 1.0, colors.glass_edge);
                    let thumb_width = (track_width
                        * (VIEW_WIDTH / (snapshot.hours.len() as f64 * CARD_STEP).max(1.0)) as f32)
                        .clamp(12.0, track_width);
                    let thumb_x = track_x
                        + (track_width - thumb_width) * (scroll / max_scroll.max(1.0)) as f32;
                    canvas.rounded_rect_f(thumb_x, 413.0, thumb_width, 4.0, 2.0, colors.accent);
                }

                // Temperature columns and a distinct humidity curve.
                canvas.rounded_rect_f(22.0, 432.0, 396.0, 108.0, 14.0, colors.glass_surface);
                font.draw_text(
                    canvas,
                    36.0,
                    450.0,
                    "TEMPERATURE & HUMIDITY · HOURLY",
                    colors.text_muted,
                    8.0,
                );

                canvas.rounded_rect_f(272.0, 442.0, 7.0, 7.0, 2.0, 0xFF78A9FF);
                font.draw_text(canvas, 283.0, 449.0, "Temp °C", colors.text_muted, 7.0);
                canvas.rounded_rect_f(350.0, 444.0, 13.0, 3.0, 1.5, 0xFF62D6BD);
                font.draw_text(canvas, 368.0, 449.0, "Humidity", colors.text_muted, 7.0);

                if !snapshot.hours.is_empty() {
                    let left = 40.0_f32;
                    let right = 400.0_f32;
                    let top = 466.0_f32;
                    let bottom = 522.0_f32;
                    let count = snapshot.hours.len();

                    let minimum = snapshot
                        .hours
                        .iter()
                        .map(|hour| hour.temperature)
                        .fold(f64::INFINITY, f64::min);
                    let maximum = snapshot
                        .hours
                        .iter()
                        .map(|hour| hour.temperature)
                        .fold(f64::NEG_INFINITY, f64::max);
                    let span = (maximum - minimum).max(3.0);
                    let step = if count > 1 {
                        (right - left) / (count - 1) as f32
                    } else {
                        0.0
                    };

                    // Quiet horizontal guides make changes easier to read.
                    for grid in 0..4 {
                        let y = top + grid as f32 * (bottom - top) / 3.0;
                        canvas.fill_rect_f(left, y, right - left, 0.7, colors.glass_edge);
                    }

                    // Temperature is shown as a filled profile, not a second thin line.
                    let bar_width = (step * 0.72).clamp(1.0, 3.0);
                    for (index, hour) in snapshot.hours.iter().enumerate() {
                        let x = left + index as f32 * step;
                        let normalized = ((hour.temperature - minimum) / span) as f32;
                        let y = bottom - normalized * (bottom - top);
                        let height = (bottom - y).max(1.0);
                        canvas.rounded_rect_f(
                            x - bar_width * 0.5,
                            y,
                            bar_width,
                            height,
                            bar_width * 0.45,
                            0xFF78A9FF,
                        );
                    }

                    // Humidity uses its own 0–100% scale and a heavier curve.
                    let humidity = snapshot
                        .hours
                        .iter()
                        .enumerate()
                        .map(|(index, hour)| {
                            let x = left + index as f32 * step;
                            let y = bottom - hour.humidity.min(100) as f32 / 100.0 * (bottom - top);
                            (x, y)
                        })
                        .collect::<Vec<_>>();

                    draw_smooth_graph(canvas, &humidity, 0xFF62D6BD);
                }

                let age = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|now| now.as_secs().saturating_sub(snapshot.fetched_at) / 60)
                    .unwrap_or(0);
                let updated = if age < 1 {
                    "Updated just now".to_owned()
                } else if age < 60 {
                    format!("Updated {age}m ago")
                } else {
                    format!("Updated {}h ago", age / 60)
                };
                font.draw_text(canvas, 28.0, 556.0, &updated, colors.text_muted, 8.0);
            } else {
                canvas.rounded_rect_f(22.0, 220.0, 396.0, 112.0, 16.0, colors.glass_surface);
                font.draw_text(
                    canvas,
                    42.0,
                    263.0,
                    "No weather location selected",
                    colors.text,
                    13.0,
                );
                font.draw_text(
                    canvas,
                    42.0,
                    285.0,
                    "Choose a city to download its forecast.",
                    colors.text_muted,
                    9.0,
                );
            }

            if !weather_status.is_empty() {
                font.draw_text(canvas, 28.0, 568.0, weather_status, colors.accent, 8.0);
            }
            return;
        }

        if active_tab == CalendarTab::Timer {
            let modes = [
                (28.0, TimerMode::Countdown, "COUNTDOWN"),
                (228.0, TimerMode::Stopwatch, "STOPWATCH"),
            ];
            for (x, mode, label) in modes {
                let selected = timer_mode == mode;
                canvas.rounded_rect_f(
                    x,
                    178.0,
                    184.0,
                    26.0,
                    9.0,
                    if selected {
                        colors.quick_active
                    } else {
                        colors.glass_highlight
                    },
                );
                let label_width = font.text_width(label, 9.0);
                font.draw_text(
                    canvas,
                    x + (184.0 - label_width) * 0.5,
                    196.0,
                    label,
                    colors.text,
                    9.0,
                );
            }

            match timer_mode {
                TimerMode::Countdown => {
                    let displayed = if timer_running || timer_paused || timer_remaining_seconds == 0
                    {
                        timer_remaining_seconds
                    } else {
                        timer_duration_seconds
                    };
                    let hours = displayed / 3600;
                    let minutes = (displayed % 3600) / 60;
                    let seconds = displayed % 60;
                    let time = format!("{hours:02}:{minutes:02}:{seconds:02}");

                    canvas.rounded_rect_f(28.0, 215.0, 384.0, 85.0, 18.0, colors.glass_surface);
                    font.draw_text(
                        canvas,
                        220.0 - font.text_width(&time, 37.0) * 0.5,
                        260.0,
                        &time,
                        colors.text,
                        37.0,
                    );

                    let status = if timer_running {
                        "COUNTDOWN RUNNING"
                    } else if timer_paused {
                        "PAUSED"
                    } else if timer_remaining_seconds == 0 {
                        "COMPLETE"
                    } else {
                        "READY"
                    };
                    let status_width = font.text_width(status, 9.0);
                    font.draw_text(
                        canvas,
                        220.0 - status_width * 0.5,
                        283.0,
                        status,
                        colors.text_muted,
                        9.0,
                    );

                    let units = [(32.0, "HOURS"), (163.0, "MINUTES"), (294.0, "SECONDS")];
                    for (x, label) in units {
                        font.draw_text(canvas, x + 24.0, 310.0, label, colors.text_muted, 8.0);
                        canvas.rounded_rect_f(x, 316.0, 55.0, 40.0, 10.0, colors.glass_highlight);
                        canvas.rounded_rect_f(
                            x + 60.0,
                            316.0,
                            55.0,
                            40.0,
                            10.0,
                            colors.glass_highlight,
                        );
                        font.draw_text(canvas, x + 21.0, 342.0, "−", colors.text, 17.0);
                        font.draw_text(canvas, x + 81.0, 342.0, "+", colors.text, 17.0);
                    }

                    canvas.rounded_rect_f(48.0, 390.0, 170.0, 50.0, 14.0, colors.quick_active);
                    canvas.rounded_rect_f(238.0, 390.0, 154.0, 50.0, 14.0, colors.glass_highlight);
                    let primary = if timer_running {
                        "Pause"
                    } else if timer_paused {
                        "Resume"
                    } else {
                        "Start"
                    };
                    font.draw_text(canvas, 110.0, 421.0, primary, colors.text, 13.0);
                    font.draw_text(canvas, 291.0, 421.0, "Reset", colors.text, 12.0);

                    font.draw_text(
                        canvas,
                        28.0,
                        478.0,
                        "Adjust the duration, then start the countdown.",
                        colors.text_muted,
                        10.0,
                    );
                    font.draw_text(
                        canvas,
                        28.0,
                        500.0,
                        "The timer continues when this calendar is closed.",
                        colors.text_muted,
                        9.0,
                    );
                }
                TimerMode::Stopwatch => {
                    let total_cs = stopwatch_elapsed_ms / 10;
                    let hours = total_cs / 360_000;
                    let minutes = (total_cs / 6_000) % 60;
                    let seconds = (total_cs / 100) % 60;
                    let centiseconds = total_cs % 100;
                    canvas.rounded_rect_f(28.0, 215.0, 384.0, 105.0, 18.0, colors.glass_surface);

                    let segments = [
                        (76.0, "HR", format!("{hours:02}")),
                        (172.0, "MIN", format!("{minutes:02}")),
                        (268.0, "SEC", format!("{seconds:02}")),
                        (364.0, "MS", format!("{centiseconds:02}")),
                    ];

                    for (center, label, value) in segments {
                        let label_width = font.text_width(label, 8.0);
                        font.draw_text(
                            canvas,
                            center - label_width * 0.5,
                            247.0,
                            label,
                            colors.text_muted,
                            8.0,
                        );

                        let value_width = font.text_width(&value, 24.0);
                        font.draw_text(
                            canvas,
                            center - value_width * 0.5,
                            280.0,
                            &value,
                            colors.text,
                            24.0,
                        );
                    }

                    for (x, separator) in [(124.0, ":"), (220.0, ":"), (316.0, ".")] {
                        let width = font.text_width(separator, 14.0);
                        font.draw_text(
                            canvas,
                            x - width * 0.5,
                            278.0,
                            separator,
                            colors.text_muted,
                            14.0,
                        );
                    }
                    let status = if stopwatch_running {
                        "STOPWATCH RUNNING"
                    } else if stopwatch_elapsed_ms > 0 {
                        "PAUSED"
                    } else {
                        "READY"
                    };
                    let status_width = font.text_width(status, 8.0);
                    font.draw_text(
                        canvas,
                        220.0 - status_width * 0.5,
                        303.0,
                        status,
                        colors.text_muted,
                        8.0,
                    );

                    canvas.rounded_rect_f(28.0, 390.0, 122.0, 50.0, 14.0, colors.quick_active);
                    canvas.rounded_rect_f(164.0, 390.0, 122.0, 50.0, 14.0, colors.glass_highlight);
                    canvas.rounded_rect_f(300.0, 390.0, 112.0, 50.0, 14.0, colors.glass_highlight);
                    let primary = if stopwatch_running {
                        "Pause"
                    } else if stopwatch_elapsed_ms > 0 {
                        "Resume"
                    } else {
                        "Start"
                    };
                    font.draw_text(canvas, 68.0, 421.0, primary, colors.text, 12.0);
                    font.draw_text(canvas, 207.0, 421.0, "Lap", colors.text, 12.0);
                    font.draw_text(canvas, 332.0, 421.0, "Reset", colors.text, 12.0);

                    font.draw_text(canvas, 28.0, 465.0, "LAPS", colors.text_muted, 8.0);
                    if stopwatch_laps_ms.is_empty() {
                        font.draw_text(
                            canvas,
                            28.0,
                            491.0,
                            "Lap times will appear here.",
                            colors.text_muted,
                            10.0,
                        );
                    } else {
                        for (index, elapsed) in stopwatch_laps_ms.iter().rev().take(3).enumerate() {
                            let cs = elapsed / 10;
                            let lap_time = format!(
                                "{:02}:{:02}:{:02}.{:02}",
                                cs / 360_000,
                                (cs / 6_000) % 60,
                                (cs / 100) % 60,
                                cs % 100
                            );
                            let lap_number = stopwatch_laps_ms.len() - index;
                            let y = 488.0 + index as f32 * 22.0;
                            font.draw_text(
                                canvas,
                                30.0,
                                y,
                                &format!("Lap {lap_number}"),
                                colors.text_muted,
                                10.0,
                            );
                            font.draw_text(
                                canvas,
                                300.0 - font.text_width(&lap_time, 10.0),
                                y,
                                &lap_time,
                                colors.text,
                                10.0,
                            );
                        }
                    }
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

fn draw_smooth_graph(canvas: &mut Canvas<'_>, points: &[(f32, f32)], color: u32) {
    if points.len() < 2 {
        return;
    }

    let mut builder = tiny_skia::PathBuilder::new();
    builder.move_to(points[0].0, points[0].1);

    for index in 0..points.len() - 1 {
        let (x0, y0) = points[index];
        let (x1, y1) = points[index + 1];

        let previous_y = if index == 0 { y0 } else { points[index - 1].1 };
        let next_y = if index + 2 >= points.len() {
            y1
        } else {
            points[index + 2].1
        };

        let low = y0.min(y1);
        let high = y0.max(y1);
        let control1_y = (y0 + (y1 - previous_y) / 6.0).clamp(low, high);
        let control2_y = (y1 - (next_y - y0) / 6.0).clamp(low, high);
        let dx = x1 - x0;

        builder.cubic_to(x0 + dx / 3.0, control1_y, x1 - dx / 3.0, control2_y, x1, y1);
    }

    if let Some(path) = builder.finish() {
        canvas.draw_path(&path, color, Some(2.4), (38, 460, 364, 70));
    }
}

fn draw_sun_horizon(canvas: &mut Canvas<'_>, cx: f32, cy: f32, sunrise: bool, color: u32) {
    let radius = 4.2_f32;
    let mut sun = tiny_skia::PathBuilder::new();

    sun.move_to(cx - radius, cy);
    sun.cubic_to(
        cx - radius,
        cy - 5.6,
        cx + radius,
        cy - 5.6,
        cx + radius,
        cy,
    );

    if let Some(path) = sun.finish() {
        canvas.draw_path(
            &path,
            color,
            Some(1.5),
            (
                (cx - 7.0).max(0.0) as u32,
                (cy - 9.0).max(0.0) as u32,
                14,
                13,
            ),
        );
    }

    let mut details = tiny_skia::PathBuilder::new();
    details.move_to(cx - 7.0, cy);
    details.line_to(cx + 7.0, cy);

    for offset in [-5.0_f32, 0.0, 5.0] {
        let ray_y = cy - 8.0;
        details.move_to(cx + offset, ray_y);
        details.line_to(cx + offset, ray_y + 2.0);
    }

    let arrow_x = cx + 8.0;
    if sunrise {
        details.move_to(arrow_x, cy + 3.0);
        details.line_to(arrow_x, cy - 4.0);
        details.move_to(arrow_x - 2.0, cy - 2.0);
        details.line_to(arrow_x, cy - 4.0);
        details.line_to(arrow_x + 2.0, cy - 2.0);
    } else {
        details.move_to(arrow_x, cy - 4.0);
        details.line_to(arrow_x, cy + 3.0);
        details.move_to(arrow_x - 2.0, cy + 1.0);
        details.line_to(arrow_x, cy + 3.0);
        details.line_to(arrow_x + 2.0, cy + 1.0);
    }

    if let Some(path) = details.finish() {
        canvas.draw_path(
            &path,
            color,
            Some(1.35),
            (
                (cx - 8.0).max(0.0) as u32,
                (cy - 10.0).max(0.0) as u32,
                19,
                15,
            ),
        );
    }
}

fn draw_weather_moon(canvas: &mut Canvas<'_>, cx: f32, cy: f32, rx: f32, ry: f32) {
    let mut builder = tiny_skia::PathBuilder::new();

    // One closed crescent silhouette: convex outer edge and concave inner edge.
    builder.move_to(cx + rx * 0.28, cy - ry);
    builder.cubic_to(
        cx - rx * 1.15,
        cy - ry * 0.90,
        cx - rx * 1.15,
        cy + ry * 0.90,
        cx + rx * 0.28,
        cy + ry,
    );
    builder.cubic_to(
        cx - rx * 0.35,
        cy + ry * 0.48,
        cx - rx * 0.35,
        cy - ry * 0.48,
        cx + rx * 0.28,
        cy - ry,
    );
    builder.close();

    if let Some(path) = builder.finish() {
        let left = (cx - rx * 1.3 - 2.0).floor().max(0.0) as u32;
        let top = (cy - ry - 2.0).floor().max(0.0) as u32;
        let right = (cx + rx * 0.5 + 2.0).ceil().max(0.0) as u32;
        let bottom = (cy + ry + 2.0).ceil().max(0.0) as u32;

        canvas.draw_path(
            &path,
            0xFFDCE7FA,
            None,
            (
                left,
                top,
                right.saturating_sub(left),
                bottom.saturating_sub(top),
            ),
        );
    }
}

fn draw_weather_icon(canvas: &mut Canvas<'_>, x: f32, y: f32, code: u32, is_day: bool) {
    let sun = 0xFFFFC66D;
    let cloud = 0xFFE0E9F5;
    let rain = 0xFF78A9FF;
    let storm = 0xFFFFD071;

    // Clear and mainly-clear nights use a crescent, never a sun.
    if code == 0 || code == 1 {
        if is_day {
            canvas.rounded_rect_f(x - 15.0, y - 15.0, 30.0, 30.0, 15.0, sun);
            for (rx, ry, rw, rh) in [
                (x - 2.0, y - 25.0, 4.0, 6.0),
                (x - 2.0, y + 19.0, 4.0, 6.0),
                (x - 25.0, y - 2.0, 6.0, 4.0),
                (x + 19.0, y - 2.0, 6.0, 4.0),
            ] {
                canvas.rounded_rect_f(rx, ry, rw, rh, 2.0, sun);
            }
        } else {
            draw_weather_moon(canvas, x + 1.0, y - 1.0, 13.0, 16.0);
        }
        return;
    }

    if code == 2 {
        if is_day {
            canvas.rounded_rect_f(x - 24.0, y - 23.0, 31.0, 31.0, 15.0, sun);
        } else {
            // Draw first so the cloud naturally overlaps the lower crescent.
            draw_weather_moon(canvas, x - 12.0, y - 17.0, 9.0, 12.0);
        }
    }

    if code == 95 || code == 96 || code == 99 {
        canvas.rounded_rect_f(x - 24.0, y - 2.0, 48.0, 25.0, 12.0, cloud);
        canvas.rounded_rect_f(x - 14.0, y - 16.0, 27.0, 29.0, 13.0, cloud);
        canvas.rounded_rect_f(x - 2.0, y + 11.0, 7.0, 16.0, 3.0, storm);
        canvas.rounded_rect_f(x - 9.0, y + 25.0, 6.0, 8.0, 3.0, rain);
        canvas.rounded_rect_f(x + 10.0, y + 25.0, 6.0, 8.0, 3.0, rain);
        return;
    }

    canvas.rounded_rect_f(x - 25.0, y - 3.0, 50.0, 27.0, 13.0, cloud);
    canvas.rounded_rect_f(x - 17.0, y - 18.0, 29.0, 31.0, 14.0, cloud);
    canvas.rounded_rect_f(x + 1.0, y - 11.0, 23.0, 24.0, 12.0, cloud);

    if matches!(code, 51..=67 | 80..=82) {
        for offset in [-14.0, 0.0, 14.0] {
            canvas.rounded_rect_f(x + offset, y + 27.0, 5.0, 11.0, 2.5, rain);
        }
    } else if matches!(code, 71..=77 | 85..=86) {
        for offset in [-13.0, 0.0, 13.0] {
            canvas.rounded_rect_f(x + offset, y + 29.0, 5.0, 5.0, 2.5, cloud);
        }
    } else if matches!(code, 45 | 48) {
        for offset in [-12.0, 0.0, 12.0] {
            canvas.rounded_rect_f(x + offset, y + 29.0, 7.0, 2.0, 1.0, rain);
        }
    }
}

fn weather_description(code: u32) -> &'static str {
    match code {
        0 => "Clear sky",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51 | 53 | 55 => "Drizzle",
        56 | 57 => "Freezing drizzle",
        61 | 63 | 65 => "Rain",
        66 | 67 => "Freezing rain",
        71 | 73 | 75 | 77 => "Snow",
        80 | 81 | 82 => "Rain showers",
        85 | 86 => "Snow showers",
        95 | 96 | 99 => "Thunderstorm",
        _ => "Weather conditions",
    }
}
