use super::{font::FontRenderer, primitives::Canvas, theme::Theme};
use crate::widgets::button::{Button, ButtonState};
use crate::widgets::slider::{Slider, SliderStyle};
use crate::widgets::{card::Card, panel::Panel};

const MAX_VISIBLE_WORKSPACES: u32 = 10;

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
    Workspaces,
    Brightness,
    Audio,
    Notifications,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotificationMode {
    Sound,
    #[default]
    Silent,
    Vibration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlAction {
    Close,
    SwitchWorkspace(u32),
    CreateWorkspace,
    ToggleWifi,
    ConnectWifi(String),
    ToggleBluetooth,
    OpenWifiDetails,
    OpenBluetoothDetails,
    OpenEthernetDetails,
    OpenAppearance,
    OpenNotifications,
    SetNotificationMode(NotificationMode),
    SetNotificationVolumePercent(u32),
    SetNotificationDurationMs(u32),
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
    OpenWorkspaces,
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

pub fn draw(
    canvas: &mut Canvas<'_>,
    font: &FontRenderer,
    width: u32,
    height: u32,
    workspace_count: u32,
    active_workspace: u32,
    state: &ControlState,
    power_snapshot: Option<&vanta_system::power::PowerSnapshot>,
    power_status: Option<&str>,
    power_confirmation: Option<vanta_system::power::PowerAction>,
    colors: &Theme,
    expanded: ConnectivityPanel,
    notification_mode: NotificationMode,
    notification_volume_percent: u32,
    notification_duration_ms: u32,
    action_hovered: Option<ControlAction>,
    action_pressed: Option<ControlAction>,
    source_mute_positions: &std::collections::HashMap<String, f32>,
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
    if expanded == ConnectivityPanel::Workspaces {
        font.draw_text(canvas, 18.0, 37.0, "Workspaces", colors.text, 20.0);
        font.draw_text(
            canvas,
            19.0,
            56.0,
            "Choose a workspace",
            colors.text_muted,
            10.0,
        );
    }

    let mute_hovered = action_hovered == Some(ControlAction::ToggleMute);
    let mute_pressed = action_pressed == Some(ControlAction::ToggleMute);
    let mute_active = state.audio_muted;

    Button {
        x: w - 118.0,
        y: 14.0,
        width: 62.0,
        height: 30.0,
        radius: 15.0,
        state: if mute_pressed {
            ButtonState::Pressed
        } else if mute_active {
            ButtonState::Active
        } else if mute_hovered {
            ButtonState::Hovered
        } else {
            ButtonState::Normal
        },
        normal_color: 0xFF343D49,
        hovered_color: 0xFF465666,
        pressed_color: 0xFF465666,
        active_color: 0xFF286FA8,
        disabled_color: 0xFF343D49,
    }
    .draw(canvas);
    font.draw_text(
        canvas,
        w - 107.0,
        33.0,
        if state.audio_muted { "Unmute" } else { "Mute" },
        colors.text,
        9.0,
    );

    canvas.rounded_rect_f(w - 50.0, 14.0, 44.0, 30.0, 15.0, 0x704A4A52);
    font.draw_text(canvas, w - 44.0, 33.0, "Close", colors.text, 9.0);

    // Expanded connectivity screens replace the controls instead of
    // appearing underneath them.
    if expanded == ConnectivityPanel::Workspaces {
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
            ConnectivityPanel::Appearance => {
                font.draw_text(
                    canvas,
                    20.0,
                    139.0,
                    "Display preferences",
                    colors.text,
                    13.0,
                );
                font.draw_text(
                    canvas,
                    20.0,
                    164.0,
                    "Theme options will be added here.",
                    colors.text_muted,
                    10.0,
                );
            }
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
            ConnectivityPanel::Workspaces => {
                canvas.rounded_rect_f(10.0, 116.0, w - 20.0, h - 128.0, 22.0, 0xE92B313B);
                font.draw_text(canvas, 20.0, 139.0, "Choose workspace", colors.text, 13.0);
                font.draw_text(
                    canvas,
                    20.0,
                    153.0,
                    &format!("{} available", workspace_count),
                    colors.text_muted,
                    9.0,
                );

                for index in 0..workspace_count.min(MAX_VISIBLE_WORKSPACES) {
                    let column = index % 5;
                    let row = index / 5;
                    let x = 16.0 + column as f32 * 69.0;
                    let y = 166.0 + row as f32 * 42.0;
                    let active = index == active_workspace;

                    canvas.rounded_rect_f(
                        x,
                        y,
                        62.0,
                        34.0,
                        12.0,
                        if active {
                            0xFF287FC5
                        } else {
                            colors.quick_card
                        },
                    );
                    font.draw_text(
                        canvas,
                        x + 27.0,
                        y + 22.0,
                        &format!("{}", index + 1),
                        colors.text,
                        14.0,
                    );

                    if active {
                        canvas.rounded_rect_f(x + 24.0, y + 28.0, 14.0, 2.0, 1.0, colors.accent);
                    }
                }

                canvas.rounded_rect_f(16.0, 260.0, 344.0, 36.0, 18.0, colors.quick_active);
                font.draw_text(
                    canvas,
                    29.0,
                    283.0,
                    "+  Create workspace",
                    colors.text,
                    11.0,
                );
            }
            ConnectivityPanel::None
            | ConnectivityPanel::Brightness
            | ConnectivityPanel::Audio
            | ConnectivityPanel::Notifications => {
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
        296.0,
        output_y + 21.0,
        &output_label,
        colors.text_muted,
        11.0,
    );

    if output_available {
        Slider {
            x: 44.0,
            y: output_y + 37.0,
            width: 288.0,
            value: output_volume,
            max: 150,
            accent_color: colors.accent,
            style: SliderStyle::Standard,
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

    // Keep the utility area as a two-row grid. Compress it when many
    // output devices reduce the remaining vertical space.
    let compact_tiles = utility_y + 84.0 > h - 8.0;
    let tile_height = if compact_tiles { 30.0 } else { 40.0 };
    let second_row_y = utility_y + tile_height + 4.0;

    let mut tiles = vec![
        (
            16.0,
            utility_y,
            166.0,
            tile_height,
            "Audio",
            ControlAction::OpenAudio,
        ),
        (
            194.0,
            utility_y,
            166.0,
            tile_height,
            "Workspaces",
            ControlAction::OpenWorkspaces,
        ),
    ];

    if state.keyboard_backlight.is_some() {
        tiles.push((
            16.0,
            second_row_y,
            166.0,
            tile_height,
            "Keyboard backlight",
            ControlAction::OpenKeyboardBacklight,
        ));
        tiles.push((
            194.0,
            second_row_y,
            166.0,
            tile_height,
            "Power",
            ControlAction::OpenPower,
        ));
    } else {
        tiles.push((
            16.0,
            second_row_y,
            166.0,
            tile_height,
            "Power",
            ControlAction::OpenPower,
        ));
    }

    let third_row_y = second_row_y + tile_height + 4.0;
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
        "Notifications",
        ControlAction::OpenNotifications,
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
        ConnectivityPanel::Appearance => 174.0,
        ConnectivityPanel::Notifications => 344.0,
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
        ConnectivityPanel::None | ConnectivityPanel::Workspaces => 174.0,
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
        ConnectivityPanel::None | ConnectivityPanel::Workspaces => return,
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
                (32.0, "Sound", NotificationMode::Sound),
                (136.0, "Silent", NotificationMode::Silent),
                (240.0, "Vibration", NotificationMode::Vibration),
            ];

            for (x, label, mode) in options {
                let selected = notification_mode == mode;
                canvas.rounded_rect_f(
                    x,
                    140.0,
                    96.0,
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
                    x + 10.0,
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

            let status = match notification_mode {
                NotificationMode::Sound => "Sound alerts enabled.",
                NotificationMode::Silent => "Visual notification banners only.",
                NotificationMode::Vibration => "Vibration: haptics backend not available.",
            };

            font.draw_text(canvas, 36.0, 210.0, status, colors.text, 9.0);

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
            font.draw_text(
                canvas,
                36.0,
                232.0,
                "Mode applies for this session.",
                colors.text_muted,
                8.0,
            );
        }
        ConnectivityPanel::Appearance => {
            font.draw_text(
                canvas,
                36.0,
                144.0,
                "DISPLAY PREFERENCES",
                colors.text_muted,
                9.0,
            );
            font.draw_text(
                canvas,
                36.0,
                174.0,
                "Theme options will be added here.",
                colors.text,
                10.0,
            );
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
        ConnectivityPanel::None | ConnectivityPanel::Workspaces => {}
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
    workspace_count: u32,
    expanded: ConnectivityPanel,
    state: &ControlState,
    power_snapshot: Option<&vanta_system::power::PowerSnapshot>,
    power_confirmation: Option<vanta_system::power::PowerAction>,
) -> Option<ControlAction> {
    if !matches!(
        expanded,
        ConnectivityPanel::None | ConnectivityPanel::Workspaces
    ) {
        let inside_popup = (20.0..(width as f64 - 20.0)).contains(&x)
            && (76.0..(76.0
                + feature_popup_height(height, state, expanded, power_confirmation) as f64))
                .contains(&y);

        if !inside_popup {
            return Some(ControlAction::BackToControls);
        }
    }

    let close_left = width.saturating_sub(50) as f64;
    let close_right = width.saturating_sub(6) as f64;

    if (close_left..close_right).contains(&x) && (14.0..44.0).contains(&y) {
        return Some(ControlAction::Close);
    }

    let mute_left = width.saturating_sub(118) as f64;
    let mute_right = width.saturating_sub(56) as f64;
    if (mute_left..mute_right).contains(&x) && (14.0..44.0).contains(&y) {
        return Some(ControlAction::ToggleMute);
    }

    if expanded == ConnectivityPanel::Workspaces {
        if (16.0..128.0).contains(&x) && (72.0..108.0).contains(&y) {
            return Some(ControlAction::BackToControls);
        }

        if (16.0..360.0).contains(&x) && (166.0..242.0).contains(&y) {
            let column = ((x - 16.0) / 69.0) as u32;
            let row = ((y - 166.0) / 42.0) as u32;
            let local_x = (x - 16.0) - column as f64 * 69.0;
            let local_y = (y - 166.0) - row as f64 * 42.0;
            let index = row * 5 + column;

            if column < 5
                && row < 2
                && local_x < 62.0
                && local_y < 34.0
                && index < workspace_count.min(MAX_VISIBLE_WORKSPACES)
            {
                return Some(ControlAction::SwitchWorkspace(index));
            }
        }

        if (16.0..360.0).contains(&x) && (260.0..296.0).contains(&y) {
            return Some(ControlAction::CreateWorkspace);
        }

        return None;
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
                if (32.0..128.0).contains(&x) && (140.0..180.0).contains(&y) {
                    return Some(ControlAction::SetNotificationMode(NotificationMode::Sound));
                }
                if (136.0..232.0).contains(&x) && (140.0..180.0).contains(&y) {
                    return Some(ControlAction::SetNotificationMode(NotificationMode::Silent));
                }
                if (240.0..336.0).contains(&x) && (140.0..180.0).contains(&y) {
                    return Some(ControlAction::SetNotificationMode(
                        NotificationMode::Vibration,
                    ));
                }
            }
            ConnectivityPanel::Appearance => {}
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
            ConnectivityPanel::None | ConnectivityPanel::Workspaces => unreachable!(),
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
        if !state.outputs.is_empty()
            && (44.0..332.0).contains(&x)
            && (output_y + 32.0..output_y + 47.0).contains(&y)
        {
            let percent = (((x - 44.0) / 288.0) * 150.0).round().clamp(0.0, 150.0) as u32;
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

    let compact_tiles = utility_y + 84.0 > height as f64 - 8.0;
    let tile_height = if compact_tiles { 30.0 } else { 40.0 };
    let second_row_y = utility_y + tile_height + 4.0;
    let third_row_y = second_row_y + tile_height + 4.0;

    let first_row = (utility_y..utility_y + tile_height).contains(&y);
    let second_row = (second_row_y..second_row_y + tile_height).contains(&y);
    let third_row = (third_row_y..third_row_y + tile_height).contains(&y);
    let left_column = (16.0..182.0).contains(&x);
    let right_column = (194.0..360.0).contains(&x);

    if first_row {
        if left_column {
            return Some(ControlAction::OpenAudio);
        }
        if right_column {
            return Some(ControlAction::OpenWorkspaces);
        }
    }

    if second_row {
        if state.keyboard_backlight.is_some() {
            if left_column {
                return Some(ControlAction::OpenKeyboardBacklight);
            }
            if right_column {
                return Some(ControlAction::OpenPower);
            }
        } else if left_column {
            return Some(ControlAction::OpenPower);
        }
    }

    if third_row {
        if left_column {
            return Some(ControlAction::OpenAppearance);
        }
        if right_column {
            return Some(ControlAction::OpenNotifications);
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
