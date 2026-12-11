use super::{font::FontRenderer, primitives::Canvas, theme::Theme};

const MAX_VISIBLE_WORKSPACES: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnectivityPanel {
    #[default]
    None,
    Wifi,
    Bluetooth,
    Appearance,
    KeyboardBacklight,
    Power,
    Workspaces,
    Sound,
    Brightness,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlAction {
    Close,
    SwitchWorkspace(u32),
    CreateWorkspace,
    ToggleWifi,
    ToggleBluetooth,
    OpenWifiDetails,
    OpenBluetoothDetails,
    OpenAppearance,
    OpenKeyboardBacklight,
    OpenPower,
    OpenSound,
    OpenBrightness,
    BackToControls,
    RefreshConnectivity,
    ToggleMute,
    SetVolumePercent(u32),
    SetSystemVolumePercent(u32),
    SetOutputVolumePercent(u32),
    SetBrightnessPercent(u32),
    SetKeyboardBacklight(u32),
    OpenWorkspaces,
}

pub use vanta_controls::ControlState;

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
    colors: &Theme,
    expanded: ConnectivityPanel,
    workspaces_hovered: bool,
    add_workspace_hovered: bool,
    action_hovered: Option<ControlAction>,
) {
    if width < 100 || height < 100 {
        return;
    }

    let w = width as f32;
    let h = height as f32;

    // Dark graphite popup. Individual surfaces provide separation;
    // avoid full-width decorative borders and divider lines.
    canvas.rounded_rect_f(2.0, 2.0, w - 4.0, h - 4.0, 29.0, colors.quick_panel);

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

    // Workspace controls expand leftward; their right edges remain fixed.
    let workspace_button_x = if workspaces_hovered { 176.0 } else { 212.0 };
    let workspace_button_width = if workspaces_hovered { 72.0 } else { 36.0 };
    canvas.rounded_rect_f(
        workspace_button_x,
        14.0,
        workspace_button_width,
        30.0,
        15.0,
        if workspaces_hovered {
            colors.quick_active
        } else {
            colors.quick_card
        },
    );
    font.draw_text(
        canvas,
        if workspaces_hovered { 188.0 } else { 224.0 },
        33.0,
        if workspaces_hovered { "Spaces" } else { "W" },
        colors.text,
        10.0,
    );

    let add_button_x = if add_workspace_hovered { 254.0 } else { 282.0 };
    let add_button_width = if add_workspace_hovered { 64.0 } else { 36.0 };
    canvas.rounded_rect_f(
        add_button_x,
        14.0,
        add_button_width,
        30.0,
        15.0,
        if add_workspace_hovered {
            colors.quick_active
        } else {
            colors.quick_card
        },
    );
    font.draw_text(
        canvas,
        if add_workspace_hovered { 275.0 } else { 296.0 },
        33.0,
        if add_workspace_hovered { "Add" } else { "+" },
        colors.text,
        10.0,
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
            ConnectivityPanel::None | ConnectivityPanel::Sound | ConnectivityPanel::Brightness => {
                unreachable!()
            }
        }

        return;
    }

    // Connectivity tiles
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
    );

    // Sound card with an inline system-volume slider.
    canvas.rounded_rect_f(16.0, 150.0, 344.0, 82.0, 20.0, 0xB8323944);

    let system_volume = state.system_volume_percent.min(100);
    font.draw_text(canvas, 28.0, 174.0, "Sound output", colors.text, 12.0);
    font.draw_text(
        canvas,
        205.0,
        174.0,
        &format!("{system_volume}%"),
        colors.text_muted,
        10.0,
    );

    let mute_hovered = action_hovered == Some(ControlAction::ToggleMute);
    let mute_surface = if state.audio_muted {
        if mute_hovered {
            0xFF347FB9
        } else {
            0xFF286FA8
        }
    } else if mute_hovered {
        0xFF465666
    } else {
        0xFF343D49
    };
    canvas.rounded_rect_f(274.0, 157.0, 72.0, 25.0, 12.5, mute_surface);
    font.draw_text(
        canvas,
        286.0,
        174.0,
        if state.audio_muted { "Unmute" } else { "Mute" },
        colors.text,
        10.0,
    );

    canvas.rounded_rect_f(44.0, 203.0, 288.0, 7.0, 3.5, 0xFF252D38);
    canvas.rounded_rect_f(44.0, 204.0, 288.0, 1.0, 0.5, 0x35FFFFFF);
    canvas.rounded_rect_f(
        44.0,
        203.0,
        288.0 * system_volume as f32 / 100.0,
        7.0,
        3.5,
        colors.accent,
    );
    let system_thumb = 44.0 + 288.0 * system_volume as f32 / 100.0;
    canvas.rounded_rect_f(system_thumb - 8.0, 197.0, 16.0, 19.0, 8.0, 0x604A91D0);
    canvas.rounded_rect_f(system_thumb - 6.0, 198.0, 12.0, 17.0, 6.0, 0xFFFFFFFF);
    canvas.rounded_rect_f(system_thumb - 4.0, 200.0, 8.0, 2.0, 1.0, 0x55FFFFFF);

    // Display card uses the same dimensions and slider treatment.
    canvas.rounded_rect_f(16.0, 244.0, 344.0, 64.0, 18.0, 0xB8323944);
    font.draw_text(canvas, 28.0, 267.0, "Display brightness", colors.text, 12.0);

    let brightness = state.brightness_percent.unwrap_or(0).min(100);
    let brightness_label = state
        .brightness_percent
        .map(|value| format!("{value}%"))
        .unwrap_or_else(|| "Unavailable".to_string());
    font.draw_text(
        canvas,
        296.0,
        267.0,
        &brightness_label,
        colors.text_muted,
        11.0,
    );

    if state.brightness_percent.is_some() {
        canvas.rounded_rect_f(44.0, 286.0, 288.0, 4.0, 2.0, 0xFF252D38);
        canvas.rounded_rect_f(44.0, 287.0, 288.0, 1.0, 0.5, 0x35FFFFFF);
        canvas.rounded_rect_f(
            44.0,
            286.0,
            288.0 * brightness as f32 / 100.0,
            4.0,
            2.0,
            colors.accent,
        );
        let brightness_thumb = 44.0 + 288.0 * brightness as f32 / 100.0;
        canvas.rounded_rect_f(brightness_thumb - 6.0, 281.0, 12.0, 14.0, 6.0, 0x604A91D0);
        canvas.rounded_rect_f(brightness_thumb - 4.0, 282.0, 8.0, 12.0, 4.0, 0xFFFFFFFF);
        canvas.rounded_rect_f(brightness_thumb - 3.0, 284.0, 6.0, 1.0, 0.5, 0x55FFFFFF);
    }

    // Compact utility shortcuts. Workspace management now lives in the header.
    let mut tiles = vec![(
        16.0,
        350.0,
        "Appearance",
        ">",
        ControlAction::OpenAppearance,
    )];

    if state.keyboard_backlight.is_some() {
        tiles.push((
            194.0,
            350.0,
            "Keyboard backlight",
            ">",
            ControlAction::OpenKeyboardBacklight,
        ));
        tiles.push((16.0, 416.0, "Power", ">", ControlAction::OpenPower));
    } else {
        tiles.push((194.0, 350.0, "Power", ">", ControlAction::OpenPower));
    }

    for (x, y, label, arrow, action) in tiles {
        let hovered = action_hovered == Some(action);
        let surface = if hovered { 0xD0445364 } else { 0xB8323944 };
        canvas.rounded_rect_f(x, y, 166.0, 56.0, 17.0, surface);
        font.draw_text(canvas, x + 13.0, y + 25.0, label, colors.text, 11.0);
        font.draw_text(
            canvas,
            x + 145.0,
            y + 34.0,
            arrow,
            if hovered {
                colors.text
            } else {
                colors.text_muted
            },
            17.0,
        );
    }

    if expanded != ConnectivityPanel::None {
        draw_feature_popup(canvas, font, width, height, state, colors, expanded);
    }
}

fn draw_feature_popup(
    canvas: &mut Canvas<'_>,
    font: &FontRenderer,
    width: u32,
    height: u32,
    state: &ControlState,
    colors: &Theme,
    expanded: ConnectivityPanel,
) {
    let popup_x = 20.0;
    let popup_y = 76.0;
    let popup_width = width as f32 - 40.0;
    let popup_height = height as f32 - 96.0;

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
        ConnectivityPanel::Appearance => "Appearance",
        ConnectivityPanel::KeyboardBacklight => "Keyboard backlight",
        ConnectivityPanel::Power => "Power",
        ConnectivityPanel::Sound => "Sound",
        ConnectivityPanel::Brightness => "Brightness",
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
        ConnectivityPanel::Sound => {
            let system_volume = state.system_volume_percent.min(100);
            let output_volume = state.output_volume_percent.min(150);

            font.draw_text(canvas, 36.0, 142.0, "SYSTEM VOLUME", colors.text_muted, 9.0);
            font.draw_text(
                canvas,
                296.0,
                142.0,
                &format!("{system_volume}%"),
                colors.text,
                10.0,
            );
            canvas.rounded_rect_f(44.0, 157.0, 288.0, 7.0, 3.5, 0xFF252D38);
            canvas.rounded_rect_f(44.0, 158.0, 288.0, 1.0, 0.5, 0x35FFFFFF);
            canvas.rounded_rect_f(
                44.0,
                157.0,
                288.0 * system_volume as f32 / 100.0,
                7.0,
                3.5,
                colors.accent,
            );
            let system_thumb = 44.0 + 288.0 * system_volume as f32 / 100.0;
            canvas.rounded_rect_f(system_thumb - 8.0, 151.0, 16.0, 19.0, 8.0, 0x604A91D0);
            canvas.rounded_rect_f(system_thumb - 6.0, 152.0, 12.0, 17.0, 6.0, 0xFFFFFFFF);
            canvas.rounded_rect_f(system_thumb - 4.0, 154.0, 8.0, 2.0, 1.0, 0x55FFFFFF);

            let device_label = if state.output_description.trim().is_empty() {
                "Default output".to_owned()
            } else if state.output_is_bluetooth {
                format!("Bluetooth · {}", state.output_description)
            } else {
                state.output_description.clone()
            };

            font.draw_text(
                canvas,
                36.0,
                214.0,
                "OUTPUT DEVICE VOLUME",
                colors.text_muted,
                9.0,
            );
            font.draw_text(
                canvas,
                286.0,
                214.0,
                &format!("{output_volume}%"),
                colors.text,
                10.0,
            );
            canvas.rounded_rect_f(44.0, 229.0, 288.0, 7.0, 3.5, 0xFF252D38);
            canvas.rounded_rect_f(44.0, 230.0, 288.0, 1.0, 0.5, 0x35FFFFFF);
            canvas.rounded_rect_f(
                44.0,
                229.0,
                288.0 * output_volume as f32 / 150.0,
                7.0,
                3.5,
                colors.accent,
            );
            let output_thumb = 44.0 + 288.0 * output_volume as f32 / 150.0;
            canvas.rounded_rect_f(output_thumb - 8.0, 223.0, 16.0, 19.0, 8.0, 0x604A91D0);
            canvas.rounded_rect_f(output_thumb - 6.0, 224.0, 12.0, 17.0, 6.0, 0xFFFFFFFF);
            canvas.rounded_rect_f(output_thumb - 4.0, 226.0, 8.0, 2.0, 1.0, 0x55FFFFFF);

            font.draw_text(
                canvas,
                36.0,
                268.0,
                &truncate_label(&device_label, 45),
                colors.text,
                10.0,
            );
            font.draw_text(
                canvas,
                36.0,
                286.0,
                &format!("{} playback streams", state.audio_stream_count),
                colors.text_muted,
                9.0,
            );
            canvas.rounded_rect_f(32.0, 310.0, 132.0, 34.0, 17.0, colors.quick_card);
            font.draw_text(
                canvas,
                48.0,
                332.0,
                if state.output_muted {
                    "Unmute output"
                } else {
                    "Mute output"
                },
                colors.text,
                10.0,
            );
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
                canvas.rounded_rect_f(44.0, 173.0, 288.0, 7.0, 3.5, 0xFF252D38);
                canvas.rounded_rect_f(44.0, 174.0, 288.0, 1.0, 0.5, 0x35FFFFFF);
                canvas.rounded_rect_f(
                    44.0,
                    173.0,
                    288.0 * value.min(100) as f32 / 100.0,
                    7.0,
                    3.5,
                    colors.accent,
                );
                let thumb = 44.0 + 288.0 * value.min(100) as f32 / 100.0;
                canvas.rounded_rect_f(thumb - 8.0, 167.0, 16.0, 19.0, 8.0, 0x604A91D0);
                canvas.rounded_rect_f(thumb - 6.0, 168.0, 12.0, 17.0, 6.0, 0xFFFFFFFF);
                canvas.rounded_rect_f(thumb - 4.0, 170.0, 8.0, 2.0, 1.0, 0x55FFFFFF);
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
            font.draw_text(canvas, 36.0, 144.0, "POWER OPTIONS", colors.text_muted, 9.0);
            font.draw_text(
                canvas,
                36.0,
                174.0,
                "Session actions will be added here.",
                colors.text,
                10.0,
            );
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

    canvas.rounded_rect_f(x, y, width, height, 17.0, surface);
    canvas.rounded_rect_f(x + 1.0, y + 1.0, width - 2.0, 1.2, 0.6, 0x35FFFFFF);
    canvas.rounded_rect_f(x, y, width, height, 17.0, outline);

    font.draw_text(canvas, x + 14.0, y + 28.0, title, colors.text, 15.0);
    font.draw_text(canvas, x + 14.0, y + 49.0, status, colors.text_muted, 10.0);

    let switch_x = x + width - 43.0;
    canvas.rounded_rect_f(
        switch_x,
        y + 22.0,
        30.0,
        18.0,
        9.0,
        if active { 0xFF174F7D } else { 0xFF252B34 },
    );
    canvas.rounded_rect_f(switch_x + 1.0, y + 23.0, 28.0, 1.0, 0.5, 0x30FFFFFF);
    canvas.rounded_rect_f(
        if active {
            switch_x + 15.0
        } else {
            switch_x + 3.0
        },
        y + 25.0,
        12.0,
        12.0,
        6.0,
        colors.text,
    );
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
) {
    let arrow_width = 48.0;
    let arrow_x = x + width - arrow_width;
    let surface = if active { 0xE52B78B8 } else { 0xB8323944 };
    let detail_surface = if active { 0xD51B659F } else { 0xA047505D };
    canvas.rounded_rect_f(x, y, width, height, 17.0, surface);
    canvas.rounded_rect_f(arrow_x, y, arrow_width, height, 17.0, detail_surface);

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

pub fn hit_test(
    width: u32,
    _height: u32,
    x: f64,
    y: f64,
    workspace_count: u32,
    expanded: ConnectivityPanel,
    state: &ControlState,
    workspaces_hovered: bool,
    add_workspace_hovered: bool,
) -> Option<ControlAction> {
    if !matches!(
        expanded,
        ConnectivityPanel::None | ConnectivityPanel::Workspaces
    ) {
        let inside_popup = (20.0..(width as f64 - 20.0)).contains(&x)
            && (76.0..(_height as f64 - 20.0)).contains(&y);

        if !inside_popup {
            return Some(ControlAction::BackToControls);
        }
    }

    let close_left = width.saturating_sub(50) as f64;
    let close_right = width.saturating_sub(6) as f64;

    if (close_left..close_right).contains(&x) && (14.0..44.0).contains(&y) {
        return Some(ControlAction::Close);
    }

    let workspace_left = if workspaces_hovered { 176.0 } else { 212.0 };
    let workspace_width = if workspaces_hovered { 72.0 } else { 36.0 };
    if (workspace_left..workspace_left + workspace_width).contains(&x) && (14.0..44.0).contains(&y)
    {
        return Some(ControlAction::OpenWorkspaces);
    }

    let add_left = if add_workspace_hovered { 254.0 } else { 282.0 };
    let add_width = if add_workspace_hovered { 64.0 } else { 36.0 };
    if (add_left..add_left + add_width).contains(&x) && (14.0..44.0).contains(&y) {
        return Some(ControlAction::CreateWorkspace);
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
            && (76.0..(_height as f64 - 20.0)).contains(&y);

        if !inside_popup {
            return Some(ControlAction::BackToControls);
        }

        match expanded {
            ConnectivityPanel::Wifi | ConnectivityPanel::Bluetooth => {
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
            ConnectivityPanel::Sound => {
                if (44.0..332.0).contains(&x) && (148.0..176.0).contains(&y) {
                    let percent = (((x - 44.0) / 288.0) * 100.0).round().clamp(0.0, 100.0) as u32;
                    return Some(ControlAction::SetSystemVolumePercent(percent));
                }

                if (44.0..332.0).contains(&x) && (220.0..242.0).contains(&y) {
                    let percent = (((x - 44.0) / 288.0) * 150.0).round().clamp(0.0, 150.0) as u32;
                    return Some(ControlAction::SetOutputVolumePercent(percent));
                }

                if (32.0..164.0).contains(&x) && (310.0..344.0).contains(&y) {
                    return Some(ControlAction::ToggleMute);
                }
            }
            ConnectivityPanel::Brightness => {
                if (44.0..332.0).contains(&x) && (164.0..190.0).contains(&y) {
                    let percent = (((x - 44.0) / 288.0) * 100.0).round().clamp(0.0, 100.0) as u32;
                    return Some(ControlAction::SetBrightnessPercent(percent));
                }
            }
            ConnectivityPanel::Appearance | ConnectivityPanel::Power => {}
            ConnectivityPanel::None | ConnectivityPanel::Workspaces => unreachable!(),
        }

        // Consume clicks on the popup surface; never fall through to controls below.
        return None;
    }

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

    if (16.0..360.0).contains(&x) && (150.0..232.0).contains(&y) {
        if (274.0..346.0).contains(&x) && (157.0..182.0).contains(&y) {
            return Some(ControlAction::ToggleMute);
        }
        if (44.0..332.0).contains(&x) && (190.0..218.0).contains(&y) {
            let percent = (((x - 44.0) / 288.0) * 100.0).round().clamp(0.0, 100.0) as u32;
            return Some(ControlAction::SetSystemVolumePercent(percent));
        }
        return Some(ControlAction::OpenSound);
    }

    if (16.0..360.0).contains(&x) && (244.0..308.0).contains(&y) {
        if state.brightness_percent.is_some()
            && (44.0..332.0).contains(&x)
            && (277.0..299.0).contains(&y)
        {
            let percent = (((x - 44.0) / 288.0) * 100.0).round().clamp(0.0, 100.0) as u32;
            return Some(ControlAction::SetBrightnessPercent(percent));
        }
        return Some(ControlAction::OpenBrightness);
    }

    if (16.0..182.0).contains(&x) && (350.0..406.0).contains(&y) {
        return Some(ControlAction::OpenAppearance);
    }

    if state.keyboard_backlight.is_some() {
        if (194.0..360.0).contains(&x) && (350.0..406.0).contains(&y) {
            return Some(ControlAction::OpenKeyboardBacklight);
        }
        if (16.0..182.0).contains(&x) && (416.0..472.0).contains(&y) {
            return Some(ControlAction::OpenPower);
        }
    } else if (194.0..360.0).contains(&x) && (350.0..406.0).contains(&y) {
        return Some(ControlAction::OpenPower);
    }

    None
}
