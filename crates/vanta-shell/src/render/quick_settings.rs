use super::{font::FontRenderer, primitives::Canvas, theme::Theme};
use crate::widgets::button::{Button, ButtonState};
use crate::widgets::slider::{Slider, SliderStyle};
use crate::widgets::{card::Card, panel::Panel};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnectivityPanel {
    #[default]
    None,
    Wifi,
    Bluetooth,
    Ethernet,
    Appearance,
    KeyboardBacklight,
    Power,
    Brightness,
    Audio,
    Notifications,
    NightLight,
    PowerMode,
    Location,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotificationMode {
    Sound,
    #[default]
    Silent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlAction {
    LockScreen,
    OpenSettings,
    CaptureScreenshot,
    ToggleWifi,
    ConnectWifi(String),
    ToggleBluetooth,
    ToggleAirplaneMode,
    OpenWifiDetails,
    OpenBluetoothDetails,
    OpenEthernetDetails,
    OpenAppearance,
    OpenNotifications,
    OpenNightLight,
    ToggleNightLight,
    OpenPowerMode,
    SetPowerProfile(String),
    OpenLocation,
    ToggleLocation,
    SetNightLightTemperature(u32),
    SetNotificationMode(NotificationMode),
    SetNotificationVolumePercent(u32),
    SetNotificationDurationMs(u32),
    SetAppearanceStyle(u32),
    SetAppearanceAccent(u32),
    SetGlassIntensityPercent(u32),
    OpenKeyboardBacklight,
    OpenPower,
    RequestPowerAction(vanta_system::power::PowerAction),
    ConfirmPowerAction,
    CancelPowerAction,
    OpenBrightness,
    OpenAudio,
    BackToControls,
    RefreshConnectivity,
    ToggleMute,
    SetVolumePercent(u32),
    SetSystemVolumePercent(u32),
    SetOutputVolumePercent(u32),
    SetSinkVolumePercent { sink_name: String, percent: u32 },
    SetSourceVolumePercent { source_name: String, percent: u32 },
    SetSourceMuted { source_name: String, muted: bool },
    SetBrightnessPercent(u32),
    SetKeyboardBacklight(u32),
}

pub use vanta_controls::ControlState;

pub fn power_action_capability(
    snapshot: Option<&vanta_system::power::PowerSnapshot>,
    action: vanta_system::power::PowerAction,
) -> vanta_system::power::PowerActionCapability {
    use vanta_system::power::{PowerAction, PowerActionCapability};

    let Some(snapshot) = snapshot else {
        return PowerActionCapability::Unknown;
    };

    match action {
        PowerAction::Suspend => snapshot.capabilities.suspend,
        PowerAction::Hibernate => snapshot.capabilities.hibernate,
        PowerAction::PowerOff => snapshot.capabilities.power_off,
        PowerAction::Reboot => snapshot.capabilities.reboot,
    }
}

pub fn power_action_available(
    snapshot: Option<&vanta_system::power::PowerSnapshot>,
    action: vanta_system::power::PowerAction,
) -> bool {
    use vanta_system::power::PowerActionCapability;

    matches!(
        power_action_capability(snapshot, action),
        PowerActionCapability::Yes | PowerActionCapability::Challenge
    )
}

pub fn apply_optimistic(state: &mut ControlState, action: ControlAction) {
    match action {
        ControlAction::ToggleWifi => {
            state.wifi_enabled = !state.wifi_enabled;
            if !state.wifi_enabled {
                state.wifi_connected = false;
            }
        }
        ControlAction::ToggleBluetooth => {
            state.bluetooth_powered = !state.bluetooth_powered;
        }
        ControlAction::ToggleMute => {
            state.audio_muted = !state.audio_muted;
            state.output_muted = state.audio_muted;
        }
        ControlAction::SetVolumePercent(percent)
        | ControlAction::SetSystemVolumePercent(percent) => {
            let value = percent.min(100);
            state.system_volume_percent = value;
            state.volume = value as f32 / 100.0;
        }
        ControlAction::SetOutputVolumePercent(percent) => {
            state.output_volume_percent = percent.min(150);
        }
        ControlAction::SetSinkVolumePercent { sink_name, percent } => {
            if let Some(output) = state
                .outputs
                .iter_mut()
                .find(|output| output.name == sink_name)
            {
                output.volume_percent = percent.min(150);
            }
        }
        ControlAction::SetSourceVolumePercent {
            source_name,
            percent,
        } => {
            if let Some(input) = state
                .inputs
                .iter_mut()
                .find(|input| input.name == source_name)
            {
                input.volume_percent = percent.min(150);
            }
        }
        ControlAction::SetSourceMuted { source_name, muted } => {
            if let Some(input) = state
                .inputs
                .iter_mut()
                .find(|input| input.name == source_name)
            {
                input.muted = muted;
            }
        }
        ControlAction::SetBrightnessPercent(percent) => {
            state.brightness_percent = Some(percent.min(100));
        }
        ControlAction::SetKeyboardBacklight(level) => {
            if let Some(backlight) = state.keyboard_backlight.as_mut() {
                backlight.current = level.min(backlight.maximum);
            }
        }
        _ => {}
    }
}

// Height required by the overview, including bottom breathing room.
pub fn overview_height(state: &ControlState) -> u32 {
    const UTILITY_Y: u32 = 282;
    const TILE_HEIGHT: u32 = 40;
    const TILE_GAP: u32 = 4;
    const BOTTOM_PADDING: u32 = 20;

    let second_row_y = UTILITY_Y + TILE_HEIGHT + TILE_GAP;
    let third_row_y = if state.keyboard_backlight.is_some() {
        second_row_y + TILE_HEIGHT + TILE_GAP
    } else {
        second_row_y
    };
    let fourth_row_y = third_row_y + TILE_HEIGHT + TILE_GAP;

    fourth_row_y + TILE_HEIGHT + BOTTOM_PADDING
}

pub fn draw(
    canvas: &mut Canvas<'_>,
    font: &FontRenderer,
    width: u32,
    height: u32,
    state: &ControlState,
    power_snapshot: Option<&vanta_system::power::PowerSnapshot>,
    power_status: Option<&str>,
    power_confirmation: Option<vanta_system::power::PowerAction>,
    colors: &Theme,
    expanded: ConnectivityPanel,
    notification_mode: NotificationMode,
    notification_bell_slash: f32,
    notification_volume_percent: u32,
    notification_duration_ms: u32,
    action_hovered: Option<ControlAction>,
    action_pressed: Option<ControlAction>,
    source_mute_positions: &std::collections::HashMap<String, f32>,
    night_light_supported: bool,
    night_light_enabled: bool,
    night_light_temperature_kelvin: u32,
    location_supported: bool,
    location_enabled: bool,
    entrance_progress: f32,
) {
    if width < 100 || height < 100 {
        return;
    }

    let w = width as f32;
    let h = height as f32;
    let brightness_y = 218.0_f32;
    let utility_y = 282.0_f32;

    // Dark graphite popup. Individual surfaces provide separation;
    // avoid full-width decorative borders and divider lines.
    Panel {
        surface: Card {
            x: 2.0,
            y: 2.0,
            width: w - 4.0,
            height: h - 4.0,
            radius: 29.0,
            surface_color: colors.quick_panel,
            highlight: None,
            border_color: None,
        },
        padding: 0.0,
    }
    .draw(canvas);

    // Header

    // GNOME-style symbolic header controls.
    let header_actions = [
        ControlAction::OpenNotifications,
        ControlAction::ToggleMute,
        ControlAction::CaptureScreenshot,
        ControlAction::OpenSettings,
        ControlAction::LockScreen,
        ControlAction::OpenPower,
    ];

    for (index, action) in header_actions.iter().enumerate() {
        let x = w - 276.0 + index as f32 * 44.0;
        let hovered = action_hovered.as_ref() == Some(action);
        let pressed = action_pressed.as_ref() == Some(action);
        let active = *action == ControlAction::ToggleMute && state.audio_muted;

        Button {
            x,
            y: 8.0,
            width: 40.0,
            height: 40.0,
            radius: 20.0,
            state: if pressed {
                ButtonState::Pressed
            } else if active {
                ButtonState::Active
            } else if hovered {
                ButtonState::Hovered
            } else {
                ButtonState::Normal
            },
            normal_color: 0x60343D49,
            hovered_color: 0xFF465666,
            pressed_color: 0xFF526477,
            active_color: 0xFF286FA8,
            disabled_color: 0x60343D49,
        }
        .draw(canvas);

        let icon_name = match action {
            ControlAction::OpenNotifications => "preferences-system-notifications-symbolic",
            ControlAction::OpenPower => "system-shutdown-symbolic",
            ControlAction::LockScreen => "system-lock-screen-symbolic",
            ControlAction::OpenSettings => "preferences-system-symbolic",
            ControlAction::CaptureScreenshot => "applets-screenshooter-symbolic",
            ControlAction::ToggleMute if state.audio_muted => "audio-volume-muted-symbolic",
            ControlAction::ToggleMute => "audio-volume-high-symbolic",
            _ => continue,
        };

        if let Some(icon) = super::icon_cache::get_icon(Some(icon_name)) {
            const DISPLAY_SIZE: u32 = 20;

            let color = colors.text;
            let color_alpha = (color >> 24) & 0xFF;
            let red = (color >> 16) & 0xFF;
            let green = (color >> 8) & 0xFF;
            let blue = color & 0xFF;

            let mut tinted = Vec::with_capacity((DISPLAY_SIZE * DISPLAY_SIZE * 4) as usize);

            for target_y in 0..DISPLAY_SIZE {
                let source_y = target_y * icon.size / DISPLAY_SIZE;

                for target_x in 0..DISPLAY_SIZE {
                    let source_x = target_x * icon.size / DISPLAY_SIZE;
                    let offset = ((source_y * icon.size + source_x) * 4) as usize;
                    let alpha = icon.pixels[offset + 3] as u32 * color_alpha / 255;

                    tinted.extend_from_slice(&[
                        ((blue * alpha + 127) / 255) as u8,
                        ((green * alpha + 127) / 255) as u8,
                        ((red * alpha + 127) / 255) as u8,
                        alpha as u8,
                    ]);
                }
            }

            let icon_x = (x + 10.0) as u32;
            let icon_y = 18;

            canvas.blit_premultiplied(&tinted, DISPLAY_SIZE, DISPLAY_SIZE, icon_x, icon_y);

            if action == &ControlAction::OpenNotifications {
                let progress = notification_bell_slash.clamp(0.0, 1.0);

                if progress > 0.001 {
                    let mut slash = vec![0u8; (DISPLAY_SIZE * DISPLAY_SIZE * 4) as usize];

                    let half_length = 7.0 * progress;
                    let start_x = 10.0 - half_length;
                    let start_y = 10.0 + half_length;
                    let end_x = 10.0 + half_length;
                    let end_y = 10.0 - half_length;

                    let dx = end_x - start_x;
                    let dy = end_y - start_y;
                    let length_squared = dx * dx + dy * dy;

                    for py in 0..DISPLAY_SIZE {
                        for px in 0..DISPLAY_SIZE {
                            let sx = px as f32 + 0.5;
                            let sy = py as f32 + 0.5;

                            let projection = if length_squared > 0.0 {
                                (((sx - start_x) * dx + (sy - start_y) * dy) / length_squared)
                                    .clamp(0.0, 1.0)
                            } else {
                                0.0
                            };

                            let nearest_x = start_x + projection * dx;
                            let nearest_y = start_y + projection * dy;

                            let distance =
                                ((sx - nearest_x).powi(2) + (sy - nearest_y).powi(2)).sqrt();

                            let coverage = (1.25 - distance).clamp(0.0, 1.0);

                            if coverage <= 0.0 {
                                continue;
                            }

                            let alpha = (((color >> 24) & 0xFF) as f32 * coverage)
                                .round()
                                .clamp(0.0, 255.0);

                            let offset = ((py * DISPLAY_SIZE + px) * 4) as usize;

                            slash[offset] = ((color & 0xFF) as f32 * alpha / 255.0).round() as u8;

                            slash[offset + 1] =
                                (((color >> 8) & 0xFF) as f32 * alpha / 255.0).round() as u8;

                            slash[offset + 2] =
                                (((color >> 16) & 0xFF) as f32 * alpha / 255.0).round() as u8;

                            slash[offset + 3] = alpha as u8;
                        }
                    }

                    canvas.blit_premultiplied(&slash, DISPLAY_SIZE, DISPLAY_SIZE, icon_x, icon_y);
                }
            }
        }
    }

    // Informational Airplane Mode status indicator.
    if state.airplane_mode {
        if let Some(icon) = super::icon_cache::get_icon(Some("airplane-mode-symbolic")) {
            const DISPLAY_SIZE: u32 = 20;
            let color = colors.text;
            let color_alpha = (color >> 24) & 0xFF;
            let red = (color >> 16) & 0xFF;
            let green = (color >> 8) & 0xFF;
            let blue = color & 0xFF;
            let mut tinted = Vec::with_capacity((DISPLAY_SIZE * DISPLAY_SIZE * 4) as usize);

            for target_y in 0..DISPLAY_SIZE {
                let source_y = target_y * icon.size / DISPLAY_SIZE;
                for target_x in 0..DISPLAY_SIZE {
                    let source_x = target_x * icon.size / DISPLAY_SIZE;
                    let offset = ((source_y * icon.size + source_x) * 4) as usize;
                    let alpha = icon.pixels[offset + 3] as u32 * color_alpha / 255;
                    tinted.extend_from_slice(&[
                        ((blue * alpha + 127) / 255) as u8,
                        ((green * alpha + 127) / 255) as u8,
                        ((red * alpha + 127) / 255) as u8,
                        alpha as u8,
                    ]);
                }
            }

            let icon_x = (w - 296.0).max(0.0) as u32;
            canvas.blit_premultiplied(&tinted, DISPLAY_SIZE, DISPLAY_SIZE, icon_x, 18);
        }
    }

    // Night Light status indicator, synchronized with the active system state.
    if night_light_enabled {
        if let Some(icon) = super::icon_cache::get_icon(Some("night-light-symbolic")) {
            const DISPLAY_SIZE: u32 = 20;
            let color = colors.text;
            let color_alpha = (color >> 24) & 0xFF;
            let red = (color >> 16) & 0xFF;
            let green = (color >> 8) & 0xFF;
            let blue = color & 0xFF;
            let mut tinted = Vec::with_capacity((DISPLAY_SIZE * DISPLAY_SIZE * 4) as usize);

            for target_y in 0..DISPLAY_SIZE {
                let source_y = target_y * icon.size / DISPLAY_SIZE;
                for target_x in 0..DISPLAY_SIZE {
                    let source_x = target_x * icon.size / DISPLAY_SIZE;
                    let offset = ((source_y * icon.size + source_x) * 4) as usize;
                    let alpha = icon.pixels[offset + 3] as u32 * color_alpha / 255;
                    tinted.extend_from_slice(&[
                        ((blue * alpha + 127) / 255) as u8,
                        ((green * alpha + 127) / 255) as u8,
                        ((red * alpha + 127) / 255) as u8,
                        alpha as u8,
                    ]);
                }
            }

            let icon_x = (w - 320.0).max(0.0) as u32;
            canvas.blit_premultiplied(&tinted, DISPLAY_SIZE, DISPLAY_SIZE, icon_x, 18);
        }
    }

    // Legacy connectivity screens use their dedicated early renderer.
    // Audio, Appearance, Brightness and Notifications use draw_feature_popup
    // below so their full feature content and controls remain available.
    if matches!(
        expanded,
        ConnectivityPanel::Wifi
            | ConnectivityPanel::Bluetooth
            | ConnectivityPanel::Ethernet
            | ConnectivityPanel::KeyboardBacklight
            | ConnectivityPanel::Power
    ) {
        canvas.rounded_rect_f(16.0, 72.0, 112.0, 36.0, 16.0, 0x704A4A52);
        font.draw_text(canvas, 29.0, 95.0, "< Controls", colors.text, 11.0);

        if matches!(
            expanded,
            ConnectivityPanel::Wifi | ConnectivityPanel::Bluetooth
        ) {
            canvas.rounded_rect_f(266.0, 72.0, 94.0, 36.0, 16.0, colors.quick_active);
            font.draw_text(canvas, 283.0, 95.0, "Refresh", colors.text, 11.0);
        }

        match expanded {
            ConnectivityPanel::Wifi => {
                let status = if !state.wifi_enabled {
                    "Wi-Fi is turned off"
                } else if state.wifi_connected {
                    "Connected network appears first"
                } else {
                    "Available nearby networks"
                };

                font.draw_text(canvas, 20.0, 139.0, status, colors.text_muted, 10.0);
                font.draw_text(canvas, 20.0, 164.0, "NETWORKS", colors.text_muted, 9.0);

                if !state.wifi_enabled {
                    font.draw_text(
                        canvas,
                        20.0,
                        204.0,
                        "Turn on Wi-Fi to discover networks",
                        colors.text,
                        11.0,
                    );
                } else if state.wifi_networks.is_empty() {
                    font.draw_text(
                        canvas,
                        20.0,
                        204.0,
                        "No networks found. Select Refresh to scan again.",
                        colors.text_muted,
                        10.0,
                    );
                } else {
                    for (index, network) in state.wifi_networks.iter().take(7).enumerate() {
                        let y = 176.0 + index as f32 * 44.0;
                        canvas.rounded_rect_f(
                            16.0,
                            y,
                            344.0,
                            39.0,
                            12.0,
                            if network.connected {
                                0x80426BA8
                            } else {
                                0x704A4A52
                            },
                        );

                        font.draw_text(
                            canvas,
                            28.0,
                            y + 16.0,
                            &truncate_label(&network.ssid, 39),
                            colors.text,
                            11.0,
                        );

                        let meta = if network.connected {
                            format!("Connected · {}% signal", network.signal)
                        } else {
                            format!("{}% signal · {}", network.signal, network.security)
                        };

                        font.draw_text(
                            canvas,
                            28.0,
                            y + 31.0,
                            &truncate_label(&meta, 48),
                            colors.text_muted,
                            9.0,
                        );
                    }
                }
            }
            ConnectivityPanel::Bluetooth => {
                let status = if state.bluetooth_powered {
                    "Bluetooth is on"
                } else {
                    "Bluetooth is turned off"
                };

                font.draw_text(canvas, 20.0, 139.0, status, colors.text_muted, 10.0);
                font.draw_text(canvas, 20.0, 164.0, "KNOWN DEVICES", colors.text_muted, 9.0);

                if !state.bluetooth_powered {
                    font.draw_text(
                        canvas,
                        20.0,
                        204.0,
                        "Turn on Bluetooth to discover devices",
                        colors.text,
                        11.0,
                    );
                } else if state.bluetooth_devices.is_empty() {
                    font.draw_text(
                        canvas,
                        20.0,
                        204.0,
                        "No known devices found. Select Refresh to scan again.",
                        colors.text_muted,
                        10.0,
                    );
                } else {
                    for (index, device) in state.bluetooth_devices.iter().take(7).enumerate() {
                        let y = 176.0 + index as f32 * 44.0;
                        canvas.rounded_rect_f(16.0, y, 344.0, 39.0, 12.0, 0x704A4A52);

                        font.draw_text(
                            canvas,
                            28.0,
                            y + 16.0,
                            &truncate_label(&device.name, 38),
                            colors.text,
                            11.0,
                        );
                        font.draw_text(
                            canvas,
                            28.0,
                            y + 31.0,
                            &device.address,
                            colors.text_muted,
                            9.0,
                        );
                    }
                }
            }
            ConnectivityPanel::Appearance => {}
            ConnectivityPanel::Ethernet => {
                font.draw_text(canvas, 36.0, 132.0, "WIRED NETWORK", colors.text_muted, 9.0);
                canvas.rounded_rect_f(260.0, 88.0, 76.0, 28.0, 14.0, colors.quick_active);
                font.draw_text(canvas, 278.0, 106.0, "Refresh", colors.text, 10.0);

                if state.ethernet_devices.is_empty() {
                    font.draw_text(
                        canvas,
                        36.0,
                        176.0,
                        "No Ethernet interfaces detected.",
                        colors.text,
                        10.0,
                    );
                } else {
                    for (index, device) in state.ethernet_devices.iter().take(6).enumerate() {
                        let y = 154.0 + index as f32 * 58.0;
                        let status = if device.activated && device.carrier_connected {
                            "Connected"
                        } else if device.activated {
                            "Cable unplugged"
                        } else {
                            "Disconnected"
                        };

                        canvas.rounded_rect_f(32.0, y, 312.0, 48.0, 12.0, colors.quick_card);
                        font.draw_text(
                            canvas,
                            44.0,
                            y + 19.0,
                            &truncate_label(&device.interface, 34),
                            colors.text,
                            10.0,
                        );
                        font.draw_text(canvas, 44.0, y + 36.0, status, colors.text_muted, 9.0);
                    }
                }
            }
            ConnectivityPanel::KeyboardBacklight => {
                if let Some(backlight) = &state.keyboard_backlight {
                    font.draw_text(
                        canvas,
                        20.0,
                        139.0,
                        &format!(
                            "{} · level {}/{}",
                            backlight.device, backlight.current, backlight.maximum
                        ),
                        colors.text_muted,
                        10.0,
                    );

                    let low = (backlight.maximum / 2).max(1);
                    let options: &[(u32, &str)] = if backlight.maximum >= 2 {
                        &[(0, "Off"), (low, "Low"), (backlight.maximum, "High")]
                    } else {
                        &[(0, "Off"), (backlight.maximum, "On")]
                    };

                    for (index, (level, label)) in options.iter().enumerate() {
                        let x = 16.0 + index as f32 * 114.0;
                        let active = backlight.current == *level;
                        canvas.rounded_rect_f(
                            x,
                            184.0,
                            104.0,
                            54.0,
                            16.0,
                            if active {
                                colors.quick_active
                            } else {
                                colors.quick_card
                            },
                        );
                        font.draw_text(canvas, x + 25.0, 216.0, label, colors.text, 12.0);
                    }
                } else {
                    font.draw_text(
                        canvas,
                        20.0,
                        139.0,
                        "No supported backlit keyboard detected.",
                        colors.text_muted,
                        11.0,
                    );
                }
            }
            ConnectivityPanel::Power => {
                font.draw_text(canvas, 20.0, 139.0, "Power options", colors.text, 13.0);
                font.draw_text(
                    canvas,
                    20.0,
                    164.0,
                    "Session actions will be added here.",
                    colors.text_muted,
                    10.0,
                );
            }
            ConnectivityPanel::None
            | ConnectivityPanel::Brightness
            | ConnectivityPanel::Audio
            | ConnectivityPanel::Notifications
            | ConnectivityPanel::NightLight
            | ConnectivityPanel::PowerMode
            | ConnectivityPanel::Location => {
                unreachable!()
            }
        }

        canvas.multiply_opacity(entrance_progress);
        return;
    }

    // Show Ethernet only while at least one wired interface has carrier.
    let ethernet_connected = state
        .ethernet_devices
        .iter()
        .any(|device| device.activated && device.carrier_connected);

    // Connectivity tiles
    if !ethernet_connected {
        draw_connectivity_tile(
            canvas,
            font,
            colors,
            16.0,
            72.0,
            166.0,
            66.0,
            "Wi-Fi",
            if state.wifi_enabled {
                if state.wifi_connected {
                    "Connected"
                } else {
                    "Enabled · not connected"
                }
            } else {
                "Off"
            },
            state.wifi_enabled,
            action_pressed.as_ref().is_some_and(|action| {
                matches!(
                    action,
                    ControlAction::ToggleWifi | ControlAction::OpenWifiDetails
                )
            }),
        );

        draw_connectivity_tile(
            canvas,
            font,
            colors,
            194.0,
            72.0,
            166.0,
            66.0,
            "Bluetooth",
            if state.bluetooth_powered { "On" } else { "Off" },
            state.bluetooth_powered,
            action_pressed.as_ref().is_some_and(|action| {
                matches!(
                    action,
                    ControlAction::ToggleBluetooth | ControlAction::OpenBluetoothDetails
                )
            }),
        );
    } else {
        let ethernet = &state.ethernet_devices[0];
        let ethernet_status = if ethernet.activated && ethernet.carrier_connected {
            "Connected"
        } else if ethernet.carrier_connected {
            "Connecting"
        } else {
            "Cable unplugged"
        };

        draw_connectivity_tile(
            canvas,
            font,
            colors,
            16.0,
            72.0,
            108.0,
            54.0,
            "Wi-Fi",
            if state.wifi_enabled {
                if state.wifi_connected {
                    "Connected"
                } else {
                    "Enabled"
                }
            } else {
                "Off"
            },
            state.wifi_enabled,
            action_pressed.as_ref().is_some_and(|action| {
                matches!(
                    action,
                    ControlAction::ToggleWifi | ControlAction::OpenWifiDetails
                )
            }),
        );

        draw_connectivity_tile(
            canvas,
            font,
            colors,
            132.0,
            72.0,
            108.0,
            54.0,
            "Bluetooth",
            if state.bluetooth_powered { "On" } else { "Off" },
            state.bluetooth_powered,
            action_pressed.as_ref().is_some_and(|action| {
                matches!(
                    action,
                    ControlAction::ToggleBluetooth | ControlAction::OpenBluetoothDetails
                )
            }),
        );

        draw_connectivity_tile(
            canvas,
            font,
            colors,
            248.0,
            72.0,
            112.0,
            54.0,
            "Ethernet",
            ethernet_status,
            ethernet.activated && ethernet.carrier_connected,
            action_pressed == Some(ControlAction::OpenEthernetDetails),
        );
    }

    // Main output volume slider.
    let output_y = 154.0_f32;
    let output_available = !state.outputs.is_empty();
    let output_volume = state.output_volume_percent.min(150);

    canvas.rounded_rect_f(16.0, output_y, 344.0, 56.0, 18.0, 0xB8323944);

    // Narrow, integrated affordance for opening the audio controls.

    font.draw_text(
        canvas,
        28.0,
        output_y + 21.0,
        "Output volume",
        colors.text,
        12.0,
    );

    let output_label = if output_available {
        format!("{output_volume}%")
    } else {
        "Unavailable".to_string()
    };
    font.draw_text(
        canvas,
        260.0,
        output_y + 21.0,
        &output_label,
        colors.text_muted,
        9.0,
    );
    font.draw_text(canvas, 338.0, output_y + 36.0, "›", colors.text, 19.0);

    if output_available {
        Slider {
            x: 44.0,
            y: output_y + 37.0,
            width: 268.0,
            value: output_volume,
            max: 150,
            accent_color: colors.accent,
            style: SliderStyle::OutputVolume,
        }
        .draw(canvas);
    }

    // Brightness follows the connectivity tiles.
    canvas.rounded_rect_f(16.0, brightness_y, 344.0, 56.0, 18.0, 0xB8323944);
    font.draw_text(
        canvas,
        28.0,
        brightness_y + 21.0,
        "Display brightness",
        colors.text,
        12.0,
    );

    let brightness = state.brightness_percent.unwrap_or(0).min(100);
    let brightness_label = state
        .brightness_percent
        .map(|value| format!("{value}%"))
        .unwrap_or_else(|| "Unavailable".to_string());
    font.draw_text(
        canvas,
        296.0,
        brightness_y + 21.0,
        &brightness_label,
        colors.text_muted,
        11.0,
    );

    if state.brightness_percent.is_some() {
        Slider {
            x: 44.0,
            y: brightness_y + 37.0,
            width: 288.0,
            value: brightness,
            max: 100,
            accent_color: colors.accent,
            style: SliderStyle::Standard,
        }
        .draw(canvas);
    }

    // Keep the utility area compact when output devices reduce vertical space.
    let compact_rows = if state.keyboard_backlight.is_some() {
        172.0
    } else {
        128.0
    };
    let compact_tiles = utility_y + compact_rows > h - 8.0;
    let tile_height = if compact_tiles { 30.0 } else { 40.0 };
    let second_row_y = utility_y + tile_height + 4.0;

    let mut tiles = Vec::new();
    if state.keyboard_backlight.is_some() {
        tiles.push((
            16.0,
            second_row_y,
            166.0,
            tile_height,
            "Keyboard backlight",
            ControlAction::OpenKeyboardBacklight,
        ));
    }

    let third_row_y = if state.keyboard_backlight.is_some() {
        second_row_y + tile_height + 4.0
    } else {
        second_row_y
    };
    tiles.push((
        194.0,
        second_row_y,
        166.0,
        tile_height,
        if state.airplane_mode {
            "Airplane: On"
        } else {
            "Airplane: Off"
        },
        ControlAction::ToggleAirplaneMode,
    ));
    tiles.push((
        16.0,
        third_row_y,
        166.0,
        tile_height,
        "Appearance",
        ControlAction::OpenAppearance,
    ));
    tiles.push((
        194.0,
        third_row_y,
        166.0,
        tile_height,
        if !night_light_supported {
            "Night Light: N/A"
        } else if night_light_enabled {
            "Night Light: On"
        } else {
            "Night Light: Off"
        },
        ControlAction::OpenNightLight,
    ));

    let fourth_row_y = third_row_y + tile_height + 4.0;
    let active_profile = power_snapshot
        .and_then(|snapshot| snapshot.profiles.as_ref())
        .map(|profiles| profiles.active_profile.as_str());
    let power_mode_label = match active_profile {
        Some("performance") => "Power mode: Performance",
        Some("balanced") => "Power mode: Balanced",
        Some("power-saver") => "Power mode: Saver",
        Some(_) => "Power mode: Other",
        None => "Power mode: Checking",
    };
    tiles.push((
        16.0,
        fourth_row_y,
        166.0,
        tile_height,
        power_mode_label,
        ControlAction::OpenPowerMode,
    ));
    tiles.push((
        194.0,
        fourth_row_y,
        166.0,
        tile_height,
        if !location_supported {
            "Location: N/A"
        } else if location_enabled {
            "Location: On"
        } else {
            "Location: Off"
        },
        ControlAction::OpenLocation,
    ));

    for (x, y, tile_width, tile_height, label, action) in tiles {
        let hovered = action_hovered == Some(action.clone());
        let pressed = action_pressed.as_ref() == Some(&action);
        Button {
            x,
            y,
            width: tile_width,
            height: tile_height,
            radius: 14.0,
            state: if pressed {
                ButtonState::Pressed
            } else if hovered {
                ButtonState::Hovered
            } else {
                ButtonState::Normal
            },
            normal_color: 0xB8323944,
            hovered_color: 0xD0445364,
            pressed_color: 0xD0445364,
            active_color: 0xB8323944,
            disabled_color: 0xB8323944,
        }
        .draw(canvas);
        font.draw_text(
            canvas,
            x + 10.0,
            y + tile_height / 2.0 + 4.0,
            label,
            colors.text,
            10.0,
        );
        font.draw_text(
            canvas,
            x + tile_width - 19.0,
            y + tile_height / 2.0 + 7.0,
            ">",
            if hovered {
                colors.text
            } else {
                colors.text_muted
            },
            15.0,
        );
    }

    if expanded != ConnectivityPanel::None {
        draw_feature_popup(
            canvas,
            font,
            width,
            height,
            state,
            power_snapshot,
            power_status,
            power_confirmation,
            colors,
            expanded,
            notification_mode,
            notification_volume_percent,
            notification_duration_ms,
            source_mute_positions,
            night_light_supported,
            night_light_enabled,
            night_light_temperature_kelvin,
            location_supported,
            location_enabled,
        );
    }
    canvas.multiply_opacity(entrance_progress);
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct AudioLayout {
    microphone_label_y: f32,
    input_row_y: f32,
    no_input_message_y: f32,
    input_overflow_y: f32,
    content_bottom: f32,
}

impl AudioLayout {
    fn new(output_count: usize, input_count: usize) -> Self {
        let output_bottom = if output_count == 0 {
            226.0
        } else if output_count > 3 {
            385.0
        } else {
            208.0 + (output_count - 1) as f32 * 58.0 + 54.0
        };

        let microphone_label_y = output_bottom + 10.0;
        let input_row_y = microphone_label_y + 8.0;
        let no_input_message_y = microphone_label_y + 22.0;
        let input_overflow_y = input_row_y + 174.0;

        let input_bottom = if input_count == 0 {
            no_input_message_y
        } else if input_count > 3 {
            input_overflow_y
        } else {
            input_row_y + (input_count - 1) as f32 * 58.0 + 54.0
        };

        Self {
            microphone_label_y,
            input_row_y,
            no_input_message_y,
            input_overflow_y,
            content_bottom: output_bottom.max(input_bottom),
        }
    }
}

fn feature_popup_height(
    height: u32,
    state: &ControlState,
    expanded: ConnectivityPanel,
    power_confirmation: Option<vanta_system::power::PowerAction>,
) -> f32 {
    let content_bottom = match expanded {
        ConnectivityPanel::Wifi => {
            if !state.wifi_enabled || state.wifi_networks.is_empty() {
                190.0
            } else {
                164.0 + state.wifi_networks.len().min(6).saturating_sub(1) as f32 * 46.0 + 40.0
            }
        }
        ConnectivityPanel::Bluetooth => {
            if !state.bluetooth_powered || state.bluetooth_devices.is_empty() {
                190.0
            } else {
                164.0 + state.bluetooth_devices.len().min(6).saturating_sub(1) as f32 * 46.0 + 40.0
            }
        }
        ConnectivityPanel::Ethernet => {
            if state.ethernet_devices.is_empty() {
                190.0
            } else {
                164.0 + state.ethernet_devices.len().min(6).saturating_sub(1) as f32 * 46.0 + 40.0
            }
        }
        ConnectivityPanel::KeyboardBacklight => {
            if state.keyboard_backlight.is_some() {
                220.0
            } else {
                144.0
            }
        }
        ConnectivityPanel::Brightness => {
            if state.brightness_percent.is_some() {
                180.0
            } else {
                174.0
            }
        }
        ConnectivityPanel::Appearance => 342.0,
        ConnectivityPanel::Notifications => 344.0,
        ConnectivityPanel::NightLight => 270.0,
        ConnectivityPanel::PowerMode => 320.0,
        ConnectivityPanel::Location => 240.0,
        ConnectivityPanel::Power => {
            if power_confirmation.is_some() {
                338.0
            } else {
                456.0
            }
        }
        ConnectivityPanel::Audio => {
            AudioLayout::new(state.outputs.len(), state.inputs.len()).content_bottom
        }
        ConnectivityPanel::None => 174.0,
    };

    ((content_bottom + 20.0 - 76.0).max(120.0)).min((height as f32 - 96.0).max(120.0))
}

fn draw_feature_popup(
    canvas: &mut Canvas<'_>,
    font: &FontRenderer,
    width: u32,
    height: u32,
    state: &ControlState,
    power_snapshot: Option<&vanta_system::power::PowerSnapshot>,
    power_status: Option<&str>,
    power_confirmation: Option<vanta_system::power::PowerAction>,
    colors: &Theme,
    expanded: ConnectivityPanel,
    notification_mode: NotificationMode,
    notification_volume_percent: u32,
    notification_duration_ms: u32,
    source_mute_positions: &std::collections::HashMap<String, f32>,
    night_light_supported: bool,
    night_light_enabled: bool,
    night_light_temperature_kelvin: u32,
    location_supported: bool,
    location_enabled: bool,
) {
    let popup_x = 20.0;
    let popup_y = 76.0;
    let popup_width = width as f32 - 40.0;
    let popup_height = feature_popup_height(height, state, expanded, power_confirmation);

    canvas.rounded_rect_f(
        popup_x,
        popup_y,
        popup_width,
        popup_height,
        24.0,
        0xF0202733,
    );
    canvas.rounded_rect_f(
        popup_x + 2.0,
        popup_y + 2.0,
        popup_width - 4.0,
        1.0,
        0.5,
        0x30FFFFFF,
    );

    let title = match expanded {
        ConnectivityPanel::Wifi => "Wi-Fi",
        ConnectivityPanel::Bluetooth => "Bluetooth",
        ConnectivityPanel::Ethernet => "Ethernet",
        ConnectivityPanel::Appearance => "Appearance",
        ConnectivityPanel::KeyboardBacklight => "Keyboard backlight",
        ConnectivityPanel::Power => "Power",
        ConnectivityPanel::Brightness => "Brightness",
        ConnectivityPanel::Audio => "Audio",
        ConnectivityPanel::Notifications => "Notifications",
        ConnectivityPanel::NightLight => "Night Light",
        ConnectivityPanel::PowerMode => "Power mode",
        ConnectivityPanel::Location => "Location",
        ConnectivityPanel::None => return,
    };
    font.draw_text(
        canvas,
        popup_x + 16.0,
        popup_y + 30.0,
        title,
        colors.text,
        15.0,
    );

    match expanded {
        ConnectivityPanel::Wifi => {
            let status = if !state.wifi_enabled {
                "Wi-Fi is turned off"
            } else if state.wifi_connected {
                "Connected network appears first"
            } else {
                "Available nearby networks"
            };
            font.draw_text(canvas, 36.0, 132.0, status, colors.text_muted, 10.0);
            canvas.rounded_rect_f(260.0, 88.0, 76.0, 28.0, 14.0, colors.quick_active);
            font.draw_text(canvas, 278.0, 106.0, "Refresh", colors.text, 10.0);
            font.draw_text(canvas, 36.0, 153.0, "NETWORKS", colors.text_muted, 9.0);

            if !state.wifi_enabled || state.wifi_networks.is_empty() {
                let message = if state.wifi_enabled {
                    "No networks found. Refresh to scan."
                } else {
                    "Turn on Wi-Fi to discover networks."
                };
                font.draw_text(canvas, 36.0, 190.0, message, colors.text, 10.0);
            } else {
                for (index, network) in state.wifi_networks.iter().take(6).enumerate() {
                    let y = 164.0 + index as f32 * 46.0;
                    canvas.rounded_rect_f(
                        32.0,
                        y,
                        312.0,
                        40.0,
                        12.0,
                        if network.connected {
                            0x80426BA8
                        } else {
                            colors.quick_card
                        },
                    );
                    font.draw_text(
                        canvas,
                        44.0,
                        y + 16.0,
                        &truncate_label(&network.ssid, 34),
                        colors.text,
                        10.0,
                    );
                    let meta = if network.connected {
                        format!("Connected · {}% signal", network.signal)
                    } else {
                        format!("{}% signal · {}", network.signal, network.security)
                    };
                    font.draw_text(
                        canvas,
                        44.0,
                        y + 31.0,
                        &truncate_label(&meta, 42),
                        colors.text_muted,
                        9.0,
                    );
                }
            }
        }
        ConnectivityPanel::Bluetooth => {
            let status = if state.bluetooth_powered {
                "Bluetooth is on"
            } else {
                "Bluetooth is turned off"
            };
            font.draw_text(canvas, 36.0, 132.0, status, colors.text_muted, 10.0);
            canvas.rounded_rect_f(260.0, 88.0, 76.0, 28.0, 14.0, colors.quick_active);
            font.draw_text(canvas, 278.0, 106.0, "Refresh", colors.text, 10.0);
            font.draw_text(canvas, 36.0, 153.0, "KNOWN DEVICES", colors.text_muted, 9.0);

            if !state.bluetooth_powered || state.bluetooth_devices.is_empty() {
                let message = if state.bluetooth_powered {
                    "No known devices found. Refresh to scan."
                } else {
                    "Turn on Bluetooth to discover devices."
                };
                font.draw_text(canvas, 36.0, 190.0, message, colors.text, 10.0);
            } else {
                for (index, device) in state.bluetooth_devices.iter().take(6).enumerate() {
                    let y = 164.0 + index as f32 * 46.0;
                    canvas.rounded_rect_f(32.0, y, 312.0, 40.0, 12.0, colors.quick_card);
                    font.draw_text(
                        canvas,
                        44.0,
                        y + 16.0,
                        &truncate_label(&device.name, 34),
                        colors.text,
                        10.0,
                    );
                    font.draw_text(
                        canvas,
                        44.0,
                        y + 31.0,
                        &device.address,
                        colors.text_muted,
                        9.0,
                    );
                }
            }
        }
        ConnectivityPanel::KeyboardBacklight => {
            if let Some(backlight) = &state.keyboard_backlight {
                font.draw_text(
                    canvas,
                    36.0,
                    140.0,
                    &format!(
                        "{} · {}/{}",
                        backlight.device, backlight.current, backlight.maximum
                    ),
                    colors.text_muted,
                    10.0,
                );
                let low = (backlight.maximum / 2).max(1);
                let options: &[(u32, &str)] = if backlight.maximum >= 2 {
                    &[(0, "Off"), (low, "Low"), (backlight.maximum, "High")]
                } else {
                    &[(0, "Off"), (backlight.maximum, "On")]
                };
                for (index, (level, label)) in options.iter().enumerate() {
                    let x = 32.0 + index as f32 * 102.0;
                    canvas.rounded_rect_f(
                        x,
                        166.0,
                        92.0,
                        54.0,
                        15.0,
                        if backlight.current == *level {
                            colors.quick_active
                        } else {
                            colors.quick_card
                        },
                    );
                    font.draw_text(canvas, x + 24.0, 198.0, label, colors.text, 11.0);
                }
            } else {
                font.draw_text(
                    canvas,
                    36.0,
                    144.0,
                    "No supported backlit keyboard detected.",
                    colors.text_muted,
                    10.0,
                );
            }
        }
        ConnectivityPanel::Brightness => {
            font.draw_text(
                canvas,
                36.0,
                144.0,
                "DISPLAY BRIGHTNESS",
                colors.text_muted,
                9.0,
            );
            if let Some(value) = state.brightness_percent {
                font.draw_text(
                    canvas,
                    296.0,
                    144.0,
                    &format!("{value}%"),
                    colors.text,
                    10.0,
                );
                Slider {
                    x: 44.0,
                    y: 173.0,
                    width: 288.0,
                    value,
                    max: 100,
                    accent_color: colors.accent,
                    style: SliderStyle::Brightness,
                }
                .draw(canvas);
            } else {
                font.draw_text(
                    canvas,
                    36.0,
                    174.0,
                    "Brightness control unavailable",
                    colors.text_muted,
                    10.0,
                );
            }
        }
        ConnectivityPanel::Audio => {
            // System master gain affects application playback streams.
            canvas.rounded_rect_f(32.0, 122.0, 312.0, 62.0, 13.0, colors.quick_card);
            font.draw_text(canvas, 44.0, 143.0, "SYSTEM MASTER", colors.text_muted, 9.0);
            font.draw_text(
                canvas,
                294.0,
                143.0,
                &format!("{}%", state.system_volume_percent.min(100)),
                colors.text,
                10.0,
            );
            let master = state.system_volume_percent.min(100);
            Slider {
                x: 44.0,
                y: 162.0,
                width: 288.0,
                value: master,
                max: 100,
                accent_color: colors.accent,
                style: SliderStyle::Master,
            }
            .draw(canvas);

            font.draw_text(
                canvas,
                36.0,
                201.0,
                "OUTPUT DEVICES",
                colors.text_muted,
                9.0,
            );
            if state.outputs.is_empty() {
                font.draw_text(
                    canvas,
                    36.0,
                    226.0,
                    "No output devices detected.",
                    colors.text,
                    10.0,
                );
            } else {
                for (index, output) in state.outputs.iter().take(3).enumerate() {
                    let y = 208.0 + index as f32 * 58.0;
                    canvas.rounded_rect_f(32.0, y, 312.0, 54.0, 12.0, colors.quick_card);
                    font.draw_text(
                        canvas,
                        44.0,
                        y + 17.0,
                        &truncate_label(&output.description, 27),
                        colors.text,
                        10.0,
                    );
                    let status = if output.muted { "Muted" } else { "Speaker" };
                    font.draw_text(canvas, 294.0, y + 17.0, status, colors.text_muted, 8.0);
                    font.draw_text(
                        canvas,
                        44.0,
                        y + 39.0,
                        &format!("{}%", output.volume_percent.min(150)),
                        colors.text_muted,
                        9.0,
                    );
                    Slider {
                        x: 82.0,
                        y: y + 34.0,
                        width: 250.0,
                        value: output.volume_percent,
                        max: 150,
                        accent_color: colors.accent,
                        style: SliderStyle::Device,
                    }
                    .draw(canvas);
                }
                if state.outputs.len() > 3 {
                    font.draw_text(
                        canvas,
                        36.0,
                        385.0,
                        "Additional outputs not shown",
                        colors.text_muted,
                        8.0,
                    );
                }
            }

            let audio_layout = AudioLayout::new(state.outputs.len(), state.inputs.len());

            font.draw_text(
                canvas,
                36.0,
                audio_layout.microphone_label_y,
                "MICROPHONE INPUTS",
                colors.text_muted,
                9.0,
            );
            if state.inputs.is_empty() {
                font.draw_text(
                    canvas,
                    36.0,
                    audio_layout.no_input_message_y,
                    "No microphone inputs detected.",
                    colors.text,
                    10.0,
                );
            } else {
                for (index, input) in state.inputs.iter().take(3).enumerate() {
                    let y = audio_layout.input_row_y + index as f32 * 58.0;
                    canvas.rounded_rect_f(32.0, y, 312.0, 54.0, 12.0, colors.quick_card);
                    font.draw_text(
                        canvas,
                        44.0,
                        y + 16.0,
                        &truncate_label(&input.description, 25),
                        colors.text,
                        10.0,
                    );
                    let position = source_mute_positions
                        .get(&input.name)
                        .copied()
                        .unwrap_or(if input.muted { 0.0 } else { 1.0 })
                        .clamp(0.0, 1.0);

                    crate::widgets::switch::Switch {
                        x: 286.0,
                        y: y + 5.0,
                        width: 46.0,
                        height: 20.0,
                        position,
                        track_color: if input.muted {
                            colors.quick_active
                        } else {
                            colors.accent
                        },
                        thumb_color: 0xFFF5F7FA,
                    }
                    .draw(canvas);
                    font.draw_text(
                        canvas,
                        44.0,
                        y + 39.0,
                        &format!("{}%", input.volume_percent.min(150)),
                        colors.text_muted,
                        9.0,
                    );
                    Slider {
                        x: 82.0,
                        y: y + 34.0,
                        width: 250.0,
                        value: input.volume_percent,
                        max: 150,
                        accent_color: colors.accent,
                        style: SliderStyle::Device,
                    }
                    .draw(canvas);
                }
                if state.inputs.len() > 3 {
                    font.draw_text(
                        canvas,
                        36.0,
                        audio_layout.input_overflow_y,
                        "Additional microphones not shown",
                        colors.text_muted,
                        8.0,
                    );
                }
            }
        }
        ConnectivityPanel::Notifications => {
            let options = [
                (76.0, "Sound", NotificationMode::Sound),
                (200.0, "Silent", NotificationMode::Silent),
            ];

            for (x, label, mode) in options {
                let selected = notification_mode == mode;
                canvas.rounded_rect_f(
                    x,
                    140.0,
                    104.0,
                    40.0,
                    14.0,
                    if selected {
                        colors.quick_active
                    } else {
                        colors.quick_card
                    },
                );
                font.draw_text(
                    canvas,
                    x + 14.0,
                    164.0,
                    label,
                    if selected {
                        colors.text
                    } else {
                        colors.text_muted
                    },
                    10.0,
                );
            }

            font.draw_text(
                canvas,
                36.0,
                236.0,
                &format!("Alert volume  {}%", notification_volume_percent),
                colors.text,
                10.0,
            );
            crate::widgets::slider::Slider {
                x: 44.0,
                y: 246.0,
                width: 288.0,
                value: notification_volume_percent,
                max: 100,
                accent_color: colors.quick_active,
                style: crate::widgets::slider::SliderStyle::Standard,
            }
            .draw(canvas);

            font.draw_text(
                canvas,
                36.0,
                288.0,
                &format!("Chime duration  {} ms", notification_duration_ms),
                colors.text,
                10.0,
            );
            crate::widgets::slider::Slider {
                x: 44.0,
                y: 298.0,
                width: 288.0,
                value: notification_duration_ms.saturating_sub(200),
                max: 800,
                accent_color: colors.quick_active,
                style: crate::widgets::slider::SliderStyle::Standard,
            }
            .draw(canvas);
        }
        ConnectivityPanel::Appearance => {
            font.draw_text(canvas, 36.0, 139.0, "THEME STYLE", colors.text_muted, 9.0);

            let dark_selected = colors.appearance_style == 0;
            canvas.rounded_rect_f(
                32.0,
                150.0,
                148.0,
                38.0,
                12.0,
                if dark_selected {
                    colors.quick_active
                } else {
                    colors.quick_card
                },
            );
            canvas.rounded_rect_f(
                192.0,
                150.0,
                152.0,
                38.0,
                12.0,
                if !dark_selected {
                    colors.quick_active
                } else {
                    colors.quick_card
                },
            );
            font.draw_text(canvas, 88.0, 174.0, "Dark", colors.text, 11.0);
            font.draw_text(canvas, 246.0, 174.0, "Light", colors.text, 11.0);

            font.draw_text(canvas, 36.0, 211.0, "ACCENT COLOUR", colors.text_muted, 9.0);
            let palette = [
                0xFF3584E4, 0xFF2190A4, 0xFF3A944A, 0xFFC88800, 0xFFE66100, 0xFFE01B24, 0xFFD56199,
                0xFF9141AC, 0xFF6E7B8B,
            ];
            for (index, colour) in palette.iter().enumerate() {
                let col = index % 3;
                let row = index / 3;
                let x = 36.0 + col as f32 * 104.0;
                let y = 222.0 + row as f32 * 27.0;
                canvas.rounded_rect_f(x, y, 88.0, 19.0, 7.0, *colour);
                if index as u32 == colors.appearance_accent {
                    canvas.rounded_rect_f(x + 36.0, y + 5.0, 16.0, 9.0, 4.0, 0xFFFFFFFF);
                }
            }

            let glass_percent = (colors.glass_intensity * 100.0 / 0.35)
                .round()
                .clamp(0.0, 100.0) as u32;
            font.draw_text(
                canvas,
                36.0,
                314.0,
                &format!("GLASS INTENSITY  {}%", glass_percent),
                colors.text,
                10.0,
            );
            crate::widgets::slider::Slider {
                x: 44.0,
                y: 322.0,
                width: 288.0,
                value: glass_percent,
                max: 100,
                accent_color: colors.accent,
                style: crate::widgets::slider::SliderStyle::Standard,
            }
            .draw(canvas);
        }
        ConnectivityPanel::NightLight => {
            if !night_light_supported {
                font.draw_text(
                    canvas,
                    36.0,
                    154.0,
                    "Night Light is unavailable on this display.",
                    colors.text_muted,
                    10.0,
                );
            } else {
                font.draw_text(
                    canvas,
                    36.0,
                    136.0,
                    "WARM DISPLAY COLOURS",
                    colors.text_muted,
                    9.0,
                );

                canvas.rounded_rect_f(
                    32.0,
                    150.0,
                    312.0,
                    42.0,
                    13.0,
                    if night_light_enabled {
                        colors.quick_active
                    } else {
                        colors.quick_card
                    },
                );
                font.draw_text(canvas, 46.0, 176.0, "Night Light", colors.text, 11.0);

                crate::widgets::switch::Switch {
                    x: 286.0,
                    y: 161.0,
                    width: 46.0,
                    height: 20.0,
                    position: if night_light_enabled { 1.0 } else { 0.0 },
                    track_color: if night_light_enabled {
                        colors.accent
                    } else {
                        colors.quick_card
                    },
                    thumb_color: 0xFFF5F7FA,
                }
                .draw(canvas);

                font.draw_text(
                    canvas,
                    36.0,
                    218.0,
                    &format!("Colour temperature  {} K", night_light_temperature_kelvin),
                    colors.text,
                    10.0,
                );
                Slider {
                    x: 44.0,
                    y: 238.0,
                    width: 288.0,
                    value: night_light_temperature_kelvin.saturating_sub(1000),
                    max: 5500,
                    accent_color: colors.accent,
                    style: SliderStyle::Standard,
                }
                .draw(canvas);

                font.draw_text(canvas, 44.0, 266.0, "Warmer", colors.text_muted, 8.0);
                font.draw_text(canvas, 294.0, 266.0, "Cooler", colors.text_muted, 8.0);
            }
        }
        ConnectivityPanel::PowerMode => {
            let profiles = power_snapshot.and_then(|snapshot| snapshot.profiles.as_ref());
            if let Some(profiles) = profiles {
                let options = [
                    ("performance", "Performance", "Maximum responsiveness"),
                    (
                        "balanced",
                        "Balanced",
                        "Everyday performance and efficiency",
                    ),
                    (
                        "power-saver",
                        "Power saver",
                        "Reduce power use and extend battery life",
                    ),
                ];
                let mut row_y = 140.0;
                for (name, label, description) in options {
                    if profiles.profiles.iter().any(|profile| profile.name == name) {
                        let active = profiles.active_profile == name;
                        canvas.rounded_rect_f(
                            32.0,
                            row_y,
                            312.0,
                            48.0,
                            13.0,
                            if active {
                                colors.quick_active
                            } else {
                                colors.quick_card
                            },
                        );
                        font.draw_text(canvas, 46.0, row_y + 20.0, label, colors.text, 11.0);
                        font.draw_text(
                            canvas,
                            46.0,
                            row_y + 36.0,
                            description,
                            colors.text_muted,
                            8.0,
                        );
                        if active {
                            font.draw_text(canvas, 316.0, row_y + 29.0, "✓", colors.text, 12.0);
                        }
                        row_y += 56.0;
                    }
                }
                if profiles.profiles.is_empty() {
                    font.draw_text(
                        canvas,
                        36.0,
                        158.0,
                        "No power profiles are available.",
                        colors.text_muted,
                        10.0,
                    );
                }
            } else {
                font.draw_text(
                    canvas,
                    36.0,
                    158.0,
                    "Checking available power profiles…",
                    colors.text_muted,
                    10.0,
                );
            }
        }
        ConnectivityPanel::Location => {
            if !location_supported {
                font.draw_text(
                    canvas,
                    36.0,
                    158.0,
                    "Location Services are unavailable in this session.",
                    colors.text_muted,
                    10.0,
                );
            } else {
                canvas.rounded_rect_f(
                    32.0,
                    150.0,
                    312.0,
                    42.0,
                    13.0,
                    if location_enabled {
                        colors.quick_active
                    } else {
                        colors.quick_card
                    },
                );
                font.draw_text(canvas, 46.0, 176.0, "Location Services", colors.text, 11.0);
                crate::widgets::switch::Switch {
                    x: 286.0,
                    y: 161.0,
                    width: 46.0,
                    height: 20.0,
                    position: if location_enabled { 1.0 } else { 0.0 },
                    track_color: if location_enabled {
                        colors.accent
                    } else {
                        colors.quick_card
                    },
                    thumb_color: 0xFFF5F7FA,
                }
                .draw(canvas);
                font.draw_text(
                    canvas,
                    36.0,
                    222.0,
                    "Allow system services to use device location",
                    colors.text_muted,
                    9.0,
                );
            }
        }
        ConnectivityPanel::Power => {
            use vanta_system::power::{PowerAction, PowerActionCapability};

            if let Some(action) = power_confirmation {
                let label = match action {
                    PowerAction::PowerOff => "Power off this computer?",
                    PowerAction::Reboot => "Restart this computer?",
                    _ => "Confirm system action?",
                };

                font.draw_text(
                    canvas,
                    36.0,
                    144.0,
                    "CONFIRM SYSTEM ACTION",
                    colors.text_muted,
                    9.0,
                );
                font.draw_text(canvas, 36.0, 184.0, label, colors.text, 13.0);
                font.draw_text(
                    canvas,
                    36.0,
                    210.0,
                    "All open work should be saved first.",
                    colors.text_muted,
                    9.0,
                );

                canvas.rounded_rect_f(32.0, 260.0, 148.0, 48.0, 14.0, 0xFF873F48);
                font.draw_text(canvas, 72.0, 289.0, "Confirm", colors.text, 11.0);

                canvas.rounded_rect_f(192.0, 260.0, 152.0, 48.0, 14.0, colors.quick_active);
                font.draw_text(canvas, 250.0, 289.0, "Cancel", colors.text, 11.0);
            } else {
                font.draw_text(
                    canvas,
                    36.0,
                    144.0,
                    "SESSION ACTIONS",
                    colors.text_muted,
                    9.0,
                );

                let actions = [
                    (PowerAction::Suspend, "Suspend", 164.0_f32),
                    (PowerAction::Hibernate, "Hibernate", 226.0),
                    (PowerAction::PowerOff, "Power off", 288.0),
                    (PowerAction::Reboot, "Restart", 350.0),
                ];

                for (action, label, y) in actions {
                    let capability = power_action_capability(power_snapshot, action);
                    let enabled = matches!(
                        capability,
                        PowerActionCapability::Yes | PowerActionCapability::Challenge
                    );

                    let surface = if enabled {
                        colors.quick_active
                    } else {
                        colors.quick_card
                    };

                    canvas.rounded_rect_f(32.0, y, 312.0, 50.0, 13.0, surface);

                    let label_color = if enabled {
                        colors.text
                    } else {
                        colors.text_muted
                    };
                    font.draw_text(canvas, 46.0, y + 21.0, label, label_color, 11.0);

                    let detail = match capability {
                        PowerActionCapability::Yes => "Available",
                        PowerActionCapability::Challenge => "Authorization may be required",
                        PowerActionCapability::No | PowerActionCapability::NotApplicable => {
                            "Unavailable"
                        }
                        PowerActionCapability::Unknown => "Checking availability",
                    };
                    font.draw_text(canvas, 46.0, y + 38.0, detail, colors.text_muted, 8.0);
                }
            }

            if let Some(status) = power_status {
                font.draw_text(
                    canvas,
                    36.0,
                    if power_confirmation.is_some() {
                        334.0
                    } else {
                        426.0
                    },
                    &truncate_label(status, 54),
                    colors.text_muted,
                    8.0,
                );
            } else if power_snapshot.is_none() {
                font.draw_text(
                    canvas,
                    36.0,
                    if power_confirmation.is_some() {
                        334.0
                    } else {
                        426.0
                    },
                    "Waiting for system power information…",
                    colors.text_muted,
                    8.0,
                );
            }
        }
        ConnectivityPanel::Ethernet => {
            font.draw_text(canvas, 36.0, 144.0, "WIRED NETWORK", colors.text_muted, 9.0);
            canvas.rounded_rect_f(260.0, 88.0, 76.0, 28.0, 14.0, colors.quick_active);
            font.draw_text(canvas, 278.0, 106.0, "Refresh", colors.text, 10.0);

            if state.ethernet_devices.is_empty() {
                font.draw_text(
                    canvas,
                    36.0,
                    190.0,
                    "No Ethernet interfaces detected.",
                    colors.text_muted,
                    10.0,
                );
            } else {
                for (index, device) in state.ethernet_devices.iter().take(6).enumerate() {
                    let y = 164.0 + index as f32 * 46.0;
                    let status = if device.activated && device.carrier_connected {
                        "Connected"
                    } else if device.activated {
                        "Cable unplugged"
                    } else {
                        "Disconnected"
                    };

                    canvas.rounded_rect_f(32.0, y, 312.0, 40.0, 12.0, colors.quick_card);
                    font.draw_text(
                        canvas,
                        44.0,
                        y + 16.0,
                        &truncate_label(&device.interface, 34),
                        colors.text,
                        10.0,
                    );
                    font.draw_text(canvas, 44.0, y + 31.0, status, colors.text_muted, 9.0);
                }
            }
        }
        ConnectivityPanel::None => {}
    }
}

fn truncate_label(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let result: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{result}…")
    } else {
        result
    }
}

fn draw_tile(
    canvas: &mut Canvas<'_>,
    font: &FontRenderer,
    colors: &Theme,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    title: &str,
    status: &str,
    active: bool,
) {
    let surface = if active { 0xE52B78B8 } else { 0xB8323944 };
    let outline = if active { 0x907FCBFF } else { 0x557F8B9C };

    crate::widgets::card::Card {
        x,
        y,
        width,
        height,
        radius: 17.0,
        surface_color: surface,
        highlight: Some(crate::widgets::card::CardHighlight {
            inset: 1.0,
            height: 1.2,
            radius: 0.6,
            color: 0x35FFFFFF,
        }),
        border_color: Some(outline),
    }
    .draw(canvas);

    font.draw_text(canvas, x + 14.0, y + 28.0, title, colors.text, 15.0);
    font.draw_text(canvas, x + 14.0, y + 49.0, status, colors.text_muted, 10.0);

    let switch_x = x + width - 43.0;
    crate::widgets::switch::Switch {
        x: switch_x,
        y: y + 22.0,
        width: 30.0,
        height: 18.0,
        position: if active { 1.0 } else { 0.0 },
        track_color: if active { 0xFF174F7D } else { 0xFF252B34 },
        thumb_color: colors.text,
    }
    .draw(canvas);
}

fn draw_connectivity_tile(
    canvas: &mut Canvas<'_>,
    font: &FontRenderer,
    colors: &Theme,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    title: &str,
    status: &str,
    active: bool,
    pressed: bool,
) {
    let compact = width < 130.0;
    let arrow_width = if compact { 28.0 } else { 48.0 };
    let arrow_x = x + width - arrow_width;
    let surface = if pressed {
        0xF05A7188
    } else if active {
        0xE52B78B8
    } else {
        0xB8323944
    };
    let detail_surface = if pressed {
        0xE85A7188
    } else if active {
        0xD51B659F
    } else {
        0xA047505D
    };
    let radius = if compact { 13.0 } else { 17.0 };

    canvas.rounded_rect_f(x, y, width, height, radius, surface);
    canvas.rounded_rect_f(arrow_x, y, arrow_width, height, radius, detail_surface);

    if compact {
        font.draw_text(canvas, x + 8.0, y + 21.0, title, colors.text, 11.0);
        font.draw_text(
            canvas,
            x + 8.0,
            y + 39.0,
            &truncate_label(status, 10),
            colors.text_muted,
            8.0,
        );
        font.draw_text(canvas, arrow_x + 9.0, y + 34.0, "›", colors.text, 15.0);
    } else {
        font.draw_text(canvas, x + 14.0, y + 28.0, title, colors.text, 15.0);
        font.draw_text(
            canvas,
            x + 14.0,
            y + 49.0,
            &truncate_label(status, 14),
            colors.text_muted,
            10.0,
        );
        font.draw_text(canvas, arrow_x + 17.0, y + 41.0, "›", colors.text, 19.0);
    }

    let _ = height;
}

pub fn hit_test(
    width: u32,
    height: u32,
    x: f64,
    y: f64,
    expanded: ConnectivityPanel,
    state: &ControlState,
    power_snapshot: Option<&vanta_system::power::PowerSnapshot>,
    power_confirmation: Option<vanta_system::power::PowerAction>,
) -> Option<ControlAction> {
    if !matches!(expanded, ConnectivityPanel::None) {
        let inside_popup = (20.0..(width as f64 - 20.0)).contains(&x)
            && (76.0..(76.0
                + feature_popup_height(height, state, expanded, power_confirmation) as f64))
                .contains(&y);

        if !inside_popup {
            return Some(ControlAction::BackToControls);
        }
    }

    let header_actions = [
        ControlAction::OpenNotifications,
        ControlAction::ToggleMute,
        ControlAction::CaptureScreenshot,
        ControlAction::OpenSettings,
        ControlAction::LockScreen,
        ControlAction::OpenPower,
    ];

    for (index, action) in header_actions.into_iter().enumerate() {
        let left = width.saturating_sub(276) as f64 + index as f64 * 44.0;
        if (left..left + 40.0).contains(&x) && (8.0..48.0).contains(&y) {
            return Some(action);
        }
    }

    if expanded != ConnectivityPanel::None {
        let inside_popup = (20.0..(width as f64 - 20.0)).contains(&x)
            && (76.0..(76.0
                + feature_popup_height(height, state, expanded, power_confirmation) as f64))
                .contains(&y);

        if !inside_popup {
            return Some(ControlAction::BackToControls);
        }

        match expanded {
            ConnectivityPanel::Wifi => {
                if (260.0..336.0).contains(&x) && (88.0..116.0).contains(&y) {
                    return Some(ControlAction::RefreshConnectivity);
                }

                if (32.0..344.0).contains(&x) {
                    for (index, network) in state.wifi_networks.iter().take(6).enumerate() {
                        let row_y = 164.0 + index as f64 * 46.0;
                        if (row_y..row_y + 40.0).contains(&y) && !network.connected {
                            return Some(ControlAction::ConnectWifi(network.ssid.clone()));
                        }
                    }
                }
            }
            ConnectivityPanel::Bluetooth => {
                if (260.0..336.0).contains(&x) && (88.0..116.0).contains(&y) {
                    return Some(ControlAction::RefreshConnectivity);
                }
            }
            ConnectivityPanel::Ethernet => {
                if (260.0..336.0).contains(&x) && (88.0..116.0).contains(&y) {
                    return Some(ControlAction::RefreshConnectivity);
                }
            }
            ConnectivityPanel::KeyboardBacklight => {
                if let Some(backlight) = &state.keyboard_backlight {
                    let low = (backlight.maximum / 2).max(1);
                    let levels: &[u32] = if backlight.maximum >= 2 {
                        &[0, low, backlight.maximum]
                    } else {
                        &[0, backlight.maximum]
                    };

                    for (index, level) in levels.iter().enumerate() {
                        let left = 32.0 + index as f64 * 102.0;
                        if (left..left + 92.0).contains(&x) && (166.0..220.0).contains(&y) {
                            return Some(ControlAction::SetKeyboardBacklight(*level));
                        }
                    }
                }
            }
            ConnectivityPanel::Brightness => {
                if (44.0..332.0).contains(&x) && (164.0..190.0).contains(&y) {
                    let percent = (((x - 44.0) / 288.0) * 100.0).round().clamp(0.0, 100.0) as u32;
                    return Some(ControlAction::SetBrightnessPercent(percent));
                }
            }
            ConnectivityPanel::Audio => {
                // Master slider.
                if (44.0..332.0).contains(&x) && (154.0..174.0).contains(&y) {
                    let percent = (((x - 44.0) / 288.0) * 100.0).round().clamp(0.0, 100.0) as u32;
                    return Some(ControlAction::SetSystemVolumePercent(percent));
                }

                // Per-output sliders.
                for output in state
                    .outputs
                    .iter()
                    .take(3)
                    .enumerate()
                    .map(|(i, d)| (i, d))
                {
                    let (index, device) = output;
                    let row_y = 208.0 + index as f64 * 58.0;
                    if (82.0..332.0).contains(&x) && (row_y + 27.0..row_y + 49.0).contains(&y) {
                        let percent =
                            (((x - 82.0) / 250.0) * 150.0).round().clamp(0.0, 150.0) as u32;
                        return Some(ControlAction::SetSinkVolumePercent {
                            sink_name: device.name.clone(),
                            percent,
                        });
                    }
                }

                // Per-input mute buttons and sliders.
                for (index, device) in state.inputs.iter().take(3).enumerate() {
                    let audio_layout = AudioLayout::new(state.outputs.len(), state.inputs.len());
                    let row_y = audio_layout.input_row_y as f64 + index as f64 * 58.0;
                    if (278.0..332.0).contains(&x) && (row_y + 5.0..row_y + 25.0).contains(&y) {
                        return Some(ControlAction::SetSourceMuted {
                            source_name: device.name.clone(),
                            muted: !device.muted,
                        });
                    }
                    if (82.0..332.0).contains(&x) && (row_y + 27.0..row_y + 49.0).contains(&y) {
                        let percent =
                            (((x - 82.0) / 250.0) * 150.0).round().clamp(0.0, 150.0) as u32;
                        return Some(ControlAction::SetSourceVolumePercent {
                            source_name: device.name.clone(),
                            percent,
                        });
                    }
                }
            }
            ConnectivityPanel::Notifications => {
                if (36.0..340.0).contains(&x) && (234.0..260.0).contains(&y) {
                    return Some(ControlAction::SetNotificationVolumePercent(
                        (((x - 44.0) / 288.0) * 100.0).round().clamp(0.0, 100.0) as u32,
                    ));
                }
                if (36.0..340.0).contains(&x) && (286.0..312.0).contains(&y) {
                    return Some(ControlAction::SetNotificationDurationMs(
                        (200.0 + ((x - 44.0) / 288.0) * 800.0)
                            .round()
                            .clamp(200.0, 1000.0) as u32,
                    ));
                }
                if (76.0..180.0).contains(&x) && (140.0..180.0).contains(&y) {
                    return Some(ControlAction::SetNotificationMode(NotificationMode::Sound));
                }
                if (200.0..304.0).contains(&x) && (140.0..180.0).contains(&y) {
                    return Some(ControlAction::SetNotificationMode(NotificationMode::Silent));
                }
            }
            ConnectivityPanel::Appearance => {
                if (36.0..180.0).contains(&x) && (150.0..190.0).contains(&y) {
                    return Some(ControlAction::SetAppearanceStyle(0));
                }
                if (192.0..344.0).contains(&x) && (150.0..190.0).contains(&y) {
                    return Some(ControlAction::SetAppearanceStyle(1));
                }
                if (36.0..124.0).contains(&x) && (222.0..241.0).contains(&y) {
                    return Some(ControlAction::SetAppearanceAccent(0));
                }
                if (140.0..228.0).contains(&x) && (222.0..241.0).contains(&y) {
                    return Some(ControlAction::SetAppearanceAccent(1));
                }
                if (244.0..332.0).contains(&x) && (222.0..241.0).contains(&y) {
                    return Some(ControlAction::SetAppearanceAccent(2));
                }
                if (36.0..124.0).contains(&x) && (249.0..268.0).contains(&y) {
                    return Some(ControlAction::SetAppearanceAccent(3));
                }
                if (140.0..228.0).contains(&x) && (249.0..268.0).contains(&y) {
                    return Some(ControlAction::SetAppearanceAccent(4));
                }
                if (244.0..332.0).contains(&x) && (249.0..268.0).contains(&y) {
                    return Some(ControlAction::SetAppearanceAccent(5));
                }
                if (36.0..124.0).contains(&x) && (276.0..295.0).contains(&y) {
                    return Some(ControlAction::SetAppearanceAccent(6));
                }
                if (140.0..228.0).contains(&x) && (276.0..295.0).contains(&y) {
                    return Some(ControlAction::SetAppearanceAccent(7));
                }
                if (244.0..332.0).contains(&x) && (276.0..295.0).contains(&y) {
                    return Some(ControlAction::SetAppearanceAccent(8));
                }
                if (36.0..340.0).contains(&x) && (310.0..340.0).contains(&y) {
                    let percent = (((x - 44.0) / 288.0) * 100.0).round().clamp(0.0, 100.0) as u32;
                    return Some(ControlAction::SetGlassIntensityPercent(percent));
                }
            }
            ConnectivityPanel::NightLight => {
                if (282.0..340.0).contains(&x) && (154.0..188.0).contains(&y) {
                    return Some(ControlAction::ToggleNightLight);
                }
                if (44.0..332.0).contains(&x) && (226.0..254.0).contains(&y) {
                    let temperature = (1000.0 + ((x - 44.0) / 288.0) * 5500.0)
                        .round()
                        .clamp(1000.0, 6500.0) as u32;
                    return Some(ControlAction::SetNightLightTemperature(temperature));
                }
            }
            ConnectivityPanel::PowerMode => {
                if let Some(profiles) =
                    power_snapshot.and_then(|snapshot| snapshot.profiles.as_ref())
                {
                    let options = ["performance", "balanced", "power-saver"];
                    let mut row_y = 140.0;
                    for name in options {
                        if profiles.profiles.iter().any(|profile| profile.name == name) {
                            if (32.0..344.0).contains(&x) && (row_y..row_y + 48.0).contains(&y) {
                                return Some(ControlAction::SetPowerProfile(name.to_string()));
                            }
                            row_y += 56.0;
                        }
                    }
                }
            }
            ConnectivityPanel::Location => {
                if (282.0..340.0).contains(&x) && (154.0..188.0).contains(&y) {
                    return Some(ControlAction::ToggleLocation);
                }
            }
            ConnectivityPanel::Power => {
                use vanta_system::power::{PowerAction, PowerActionCapability};

                if let Some(action) = power_confirmation {
                    if (32.0..180.0).contains(&x) && (260.0..308.0).contains(&y) {
                        return Some(ControlAction::ConfirmPowerAction);
                    }
                    if (192.0..344.0).contains(&x) && (260.0..308.0).contains(&y) {
                        return Some(ControlAction::CancelPowerAction);
                    }
                    let _ = action;
                } else {
                    let actions = [
                        (PowerAction::Suspend, 164.0_f64),
                        (PowerAction::Hibernate, 226.0),
                        (PowerAction::PowerOff, 288.0),
                        (PowerAction::Reboot, 350.0),
                    ];

                    for (action, row_y) in actions {
                        if (32.0..344.0).contains(&x)
                            && (row_y..row_y + 50.0).contains(&y)
                            && matches!(
                                power_action_capability(power_snapshot, action),
                                PowerActionCapability::Yes | PowerActionCapability::Challenge
                            )
                        {
                            return Some(ControlAction::RequestPowerAction(action));
                        }
                    }
                }
            }
            ConnectivityPanel::None => unreachable!(),
        }

        // Consume clicks on the popup surface; never fall through to controls below.
        return None;
    }

    let ethernet_connected = state
        .ethernet_devices
        .iter()
        .any(|device| device.activated && device.carrier_connected);

    if ethernet_connected {
        if (72.0..126.0).contains(&y) {
            if (16.0..124.0).contains(&x) {
                return Some(if x >= 96.0 {
                    ControlAction::OpenWifiDetails
                } else {
                    ControlAction::ToggleWifi
                });
            }

            if (132.0..240.0).contains(&x) {
                return Some(if x >= 212.0 {
                    ControlAction::OpenBluetoothDetails
                } else {
                    ControlAction::ToggleBluetooth
                });
            }

            if (248.0..360.0).contains(&x) {
                return Some(ControlAction::OpenEthernetDetails);
            }
        }
    } else {
        if (16.0..182.0).contains(&x) && (72.0..138.0).contains(&y) {
            return Some(if x >= 134.0 {
                ControlAction::OpenWifiDetails
            } else {
                ControlAction::ToggleWifi
            });
        }

        if (194.0..360.0).contains(&x) && (72.0..138.0).contains(&y) {
            return Some(if x >= 312.0 {
                ControlAction::OpenBluetoothDetails
            } else {
                ControlAction::ToggleBluetooth
            });
        }
    }

    let output_y = 154.0_f64;
    if (16.0..360.0).contains(&x) && (output_y..output_y + 56.0).contains(&y) {
        if (328.0..360.0).contains(&x) {
            return Some(ControlAction::OpenAudio);
        }

        if !state.outputs.is_empty()
            && (44.0..312.0).contains(&x)
            && (output_y + 32.0..output_y + 47.0).contains(&y)
        {
            let percent = (((x - 44.0) / 268.0) * 150.0).round().clamp(0.0, 150.0) as u32;
            return Some(ControlAction::SetOutputVolumePercent(percent));
        }
        return None;
    }

    let brightness_y = 218.0_f64;
    let utility_y = 282.0_f64;

    if (16.0..360.0).contains(&x) && (brightness_y..brightness_y + 56.0).contains(&y) {
        if state.brightness_percent.is_some()
            && (44.0..332.0).contains(&x)
            && (brightness_y + 32.0..brightness_y + 47.0).contains(&y)
        {
            let percent = (((x - 44.0) / 288.0) * 100.0).round().clamp(0.0, 100.0) as u32;
            return Some(ControlAction::SetBrightnessPercent(percent));
        }
        return Some(ControlAction::OpenBrightness);
    }

    let compact_rows = if state.keyboard_backlight.is_some() {
        172.0
    } else {
        128.0
    };
    let compact_tiles = utility_y + compact_rows > height as f64 - 8.0;
    let tile_height = if compact_tiles { 30.0 } else { 40.0 };
    let second_row_y = utility_y + tile_height + 4.0;
    let third_row_y = second_row_y + tile_height + 4.0;

    let second_row = (second_row_y..second_row_y + tile_height).contains(&y);
    let appearance_row_y = if state.keyboard_backlight.is_some() {
        third_row_y
    } else {
        second_row_y
    };
    let appearance_row = (appearance_row_y..appearance_row_y + tile_height).contains(&y);
    let left_column = (16.0..182.0).contains(&x);

    if second_row && state.keyboard_backlight.is_some() && left_column {
        return Some(ControlAction::OpenKeyboardBacklight);
    }

    if second_row && (194.0..360.0).contains(&x) {
        return Some(ControlAction::ToggleAirplaneMode);
    }

    if appearance_row && left_column {
        return Some(ControlAction::OpenAppearance);
    }
    if appearance_row && (194.0..360.0).contains(&x) {
        return Some(ControlAction::OpenNightLight);
    }

    let fourth_row_y = appearance_row_y + tile_height + 4.0;
    if (fourth_row_y..fourth_row_y + tile_height).contains(&y) {
        if left_column {
            return Some(ControlAction::OpenPowerMode);
        }
        if (194.0..360.0).contains(&x) {
            return Some(ControlAction::OpenLocation);
        }
    }

    None
}

#[cfg(test)]
mod audio_layout_tests {
    use super::AudioLayout;

    #[test]
    fn audio_layout_compacts_when_devices_are_missing() {
        let layout = AudioLayout::new(0, 0);

        assert_eq!(layout.microphone_label_y, 236.0);
        assert_eq!(layout.input_row_y, 244.0);
        assert_eq!(layout.no_input_message_y, 258.0);
        assert_eq!(layout.content_bottom, 258.0);
    }

    #[test]
    fn microphone_section_follows_output_devices() {
        let one_output = AudioLayout::new(1, 0);
        let three_outputs = AudioLayout::new(3, 0);

        assert_eq!(one_output.microphone_label_y, 272.0);
        assert_eq!(three_outputs.microphone_label_y, 388.0);
    }

    #[test]
    fn input_rows_and_overflow_contribute_to_popup_height() {
        let one_input = AudioLayout::new(0, 1);
        let three_inputs = AudioLayout::new(0, 3);
        let overflow_inputs = AudioLayout::new(0, 4);

        assert_eq!(one_input.input_row_y, 244.0);
        assert_eq!(one_input.content_bottom, 298.0);
        assert_eq!(three_inputs.content_bottom, 414.0);
        assert_eq!(overflow_inputs.input_overflow_y, 418.0);
        assert_eq!(overflow_inputs.content_bottom, 418.0);
    }
}
