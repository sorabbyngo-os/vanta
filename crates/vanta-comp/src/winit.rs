use std::{sync::Arc, time::Duration};

use smithay::{
    backend::{
        renderer::{
            damage::OutputDamageTracker,
            element::{
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                render_elements,
                solid::SolidColorRenderElement,
                surface::WaylandSurfaceRenderElement,
                utils::{
                    ConstrainAlign, ConstrainScaleBehavior, CropRenderElement,
                    RelocateRenderElement, RescaleRenderElement,
                },
                AsRenderElements, Kind,
            },
            gles::GlesRenderer,
        },
        winit::{self, WinitEvent},
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::calloop::{channel, EventLoop},
    utils::{IsAlive, Logical, Point, Rectangle, Scale, Transform},
};

use crate::{
    motion_render::{render_animated_windows, AnimatedWindowElement},
    state::create_overview_glass_buffer,
    Vanta,
};

render_elements! {
    OverviewRenderElements<=GlesRenderer>;
    Solid=SolidColorRenderElement,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    Space=smithay::desktop::space::SpaceRenderElements<
        GlesRenderer,
        WaylandSurfaceRenderElement<GlesRenderer>
    >,
    Animated=AnimatedWindowElement,
    Thumbnail=CropRenderElement<
        RelocateRenderElement<
            RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>
        >
    >,
}

include!(concat!(env!("OUT_DIR"), "/wallpaper_meta.rs"));

pub(crate) fn load_wallpaper() -> Result<MemoryRenderBuffer, Box<dyn std::error::Error>> {
    let started = std::time::Instant::now();
    let pixels = include_bytes!(concat!(env!("OUT_DIR"), "/wallpaper.rgba"));

    let buffer = MemoryRenderBuffer::from_slice(
        pixels,
        smithay::backend::allocator::Fourcc::Abgr8888,
        (WALLPAPER_WIDTH, WALLPAPER_HEIGHT),
        1,
        Transform::Normal,
        None,
    );

    tracing::info!(
        wallpaper_load_ms = started.elapsed().as_secs_f64() * 1000.0,
        wallpaper_width = WALLPAPER_WIDTH,
        wallpaper_height = WALLPAPER_HEIGHT,
        "Vanta wallpaper loaded"
    );

    Ok(buffer)
}

pub fn init_winit(
    event_loop: &mut EventLoop<Vanta>,
    state: &mut Vanta,
) -> Result<(), Box<dyn std::error::Error>> {
    let backend_started = std::time::Instant::now();
    let (mut backend, winit) = winit::init::<GlesRenderer>()?;
    let winit_init_ms = backend_started.elapsed().as_secs_f64() * 1000.0;
    eprintln!("VANTA_TIMING winit_init_ms={winit_init_ms:.3}");
    tracing::info!(winit_init_ms, "Vanta Winit and GLES backend initialized");
    backend.window().set_title("Vanta");
    backend.window().set_decorations(false);

    let window_handle = backend.window_handle();
    let redraw_window = Arc::clone(&window_handle);
    let (redraw_sender, redraw_receiver) = channel::channel::<()>();
    state.native_redraw_sender = Some(redraw_sender);
    event_loop
        .handle()
        .insert_source(redraw_receiver, move |event, _, _state| {
            if let channel::Event::Msg(()) = event {
                redraw_window.request_redraw();
            }
        })?;

    let mode = Mode {
        size: backend.window_size(),
        refresh: 60_000,
    };

    let output = Output::new(
        "vanta".to_string(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Sorabbyngo".into(),
            model: "Vanta".into(),
            serial_number: "0".into(),
        },
    );

    let _global = output.create_global::<Vanta>(&state.display_handle);
    output.change_current_state(
        Some(mode),
        Some(Transform::Flipped180),
        None,
        Some((0, 0).into()),
    );
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));
    state.output = Some(output.clone());
    state.relayout_windows();

    let (resize_sender, resize_receiver) = channel::channel::<(u32, u32)>();
    state.display_resize_sender = Some(resize_sender);

    let resize_window = Arc::clone(&window_handle);
    let resize_redraw_window = Arc::clone(&window_handle);
    let resize_output = output.clone();

    event_loop
        .handle()
        .insert_source(resize_receiver, move |event, _, state| {
            if let channel::Event::Msg((width, height)) = event {
                if let Some(size) = resize_window.request_surface_size(
                    smithay::reexports::winit::dpi::Size::Physical(
                        smithay::reexports::winit::dpi::PhysicalSize::new(width, height),
                    ),
                ) {
                    let mode = Mode {
                        size: (size.width as i32, size.height as i32).into(),
                        refresh: 60_000,
                    };

                    resize_output.change_current_state(Some(mode), None, None, None);

                    {
                        let mut layer_map = smithay::desktop::layer_map_for_output(&resize_output);
                        layer_map.arrange();
                    }

                    state.relayout_windows();
                    resize_redraw_window.request_redraw();
                }
            }
        })?;

    let mut damage_tracker = OutputDamageTracker::from_output(&output);
    let wallpaper_buffer = load_wallpaper()?;
    let mut first_frame_logged = false;
    let redraw_window_handle = Arc::clone(&window_handle);

    event_loop
        .handle()
        .insert_source(winit, move |event, _, state| {
            match event {
                WinitEvent::Resized { size, .. } => {
                    // Update the output geometry before recalculating
                    // layer-shell and window positions.
                    output.change_current_state(
                        Some(Mode {
                            size,
                            refresh: 60_000,
                        }),
                        None,
                        None,
                        None,
                    );

                    // Recalculate panel, dock, and other layer surfaces
                    // against the new output dimensions.
                    {
                        let mut layer_map =
                            smithay::desktop::layer_map_for_output(&output);
                        layer_map.arrange();
                    }

                    // Recalculate window layouts using the updated geometry.
                    state.relayout_windows();
                    if let Some(sender) = state.native_redraw_sender.as_ref() {
                        let _ = sender.send(());
                    }
                }
                WinitEvent::Input(event) => {
                    state.process_input_event(event);

                    // Schedule a Winit frame for pointer movement and
                    // other input-driven visual updates.
                    redraw_window_handle.request_redraw();

                    // Also notify native DRM outputs when available.
                    if let Some(sender) = state.native_redraw_sender.as_ref() {
                        let _ = sender.send(());
                    }
                }
                WinitEvent::Redraw => {
                    let lock_blanking = state.session_lock_controller.phase()
                        != crate::handlers::session_lock::SessionLockPhase::Unlocked;
                    let motion_active = if lock_blanking {
                        false
                    } else {
                        state.advance_motion()
                    };

                    let size = backend.window_size();
                    let damage = Rectangle::from_size(size);
                    {
                        let (renderer, mut framebuffer) = backend.bind().unwrap();

                        let scale = output.current_scale().fractional_scale();
                        let mut custom_elements =
                            Vec::<OverviewRenderElements>::with_capacity(state.windows.len() + 16);
                        let mut wallpaper_element = None;

                        if let Some(geometry) = state.space.output_geometry(&output) {
                            if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                                renderer,
                                Point::<i32, Logical>::from((0, 0))
                                    .to_physical_precise_round(scale),
                                &wallpaper_buffer,
                                None,
                                None,
                                Some(geometry.size),
                                Kind::Unspecified,
                            ) {
                                wallpaper_element = Some(element.into());
                            }
                        }

                        if let Some(preview) = state.snap_preview {
                            state.snap_preview_buffer.resize(preview.size);
                            custom_elements.push(
                                SolidColorRenderElement::from_buffer(
                                    &state.snap_preview_buffer,
                                    preview.loc.to_physical_precise_round(scale),
                                    scale,
                                    1.0,
                                    Kind::Unspecified,
                                )
                                .into(),
                            );
                        }

                        if let Some(preview) = state.minimize_preview {
                            if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                                renderer,
                                preview.loc.to_physical_precise_round(scale),
                                &state.minimize_preview_buffer,
                                None,
                                None,
                                Some(preview.size),
                                Kind::Unspecified,
                            ) {
                                custom_elements.push(element.into());
                            }
                        }

                        if state.overview_open {
                            eprintln!(
                                "[VANTA-OVERVIEW-ENTRY] active_workspace={} workspace_count={} output={} layout_available={}",
                                state.active_workspace,
                                state.workspace_count,
                                state.output.is_some(),
                                state.overview_layout().is_some(),
                            );
                            if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                                renderer,
                                Point::<i32, Logical>::from((12, 12))
                                    .to_physical_precise_round(scale),
                                &state.overview_indicator_buffer,
                                None,
                                Some(Rectangle::from_size((128.0, 20.0).into())),
                                Some((128, 20).into()),
                                Kind::Unspecified,
                            ) {
                                custom_elements.push(element.into());
                            }

                            if let Some(layout) = state.overview_layout() {
                                while state.overview_card_buffers.len() < layout.thumbnails.len() {
                                    state.overview_card_buffers.push(create_overview_glass_buffer());
                                }

                                let overview_surfaces = layout
                                    .thumbnails
                                    .iter()
                                    .map(|(workspace, rect)| (*workspace, *rect, false))
                                    .chain(std::iter::once((
                                        state.active_workspace,
                                        layout.active_preview,
                                        true,
                                    )));

                                for (workspace, rect, is_main_preview) in overview_surfaces {
                                    let buffer = if is_main_preview {
                                        &mut state.overview_active_buffer
                                    } else {
                                        &mut state.overview_card_buffers[workspace as usize]
                                    };

                                    let inset = if is_main_preview { 16 } else { 5 };
                                    let reserved_height = if is_main_preview { 38 } else { 12 };
                                    let preview: Rectangle<i32, Logical> = Rectangle::new(
                                        (rect.loc.x + inset, rect.loc.y + inset).into(),
                                        (
                                            (rect.size.w - inset * 2).max(1),
                                            (rect.size.h - inset - reserved_height).max(1),
                                        )
                                            .into(),
                                    );

                                    // Build a miniature of the real workspace.
                                    // Every window uses the same scale and offset, preserving
                                    // desktop geometry, aspect ratio and relative placement.
                                    let mut windows: Vec<(
                                        u64,
                                        smithay::desktop::Window,
                                        Point<i32, Logical>,
                                        Rectangle<i32, Logical>,
                                    )> = state.windows.iter()
                                        .filter(|(id, window)| {
                                            state.window_workspaces.get(id) == Some(&workspace)
                                                && window.alive()
                                        })
                                        .filter_map(|(id, window)| {
                                            let location = state.space.element_location(window)
                                                .or_else(|| state.window_locations.get(id).copied())?;
                                            // Match the exact reference used by
                                            // constrain_space_element: the window bounding
                                            // box, including subsurfaces and popups.
                                            let geometry = window.geometry();
                                            let bbox = window.bbox_with_popups();

                                            // Space locations identify the geometry origin.
                                            // The render helper needs the bounding-box origin.
                                            let bounds = Rectangle::new(
                                                location + bbox.loc - geometry.loc,
                                                bbox.size,
                                            );

                                            Some((*id, window.clone(), location, bounds))
                                        })
                                        .collect();

                                    // Stable fallback ordering for unmapped workspaces.
                                    windows.sort_by_key(|(id, _, _, _)| *id);

                                    // Space::elements() is ordered back-to-front. Use that
                                    // order for the currently mapped workspace.
                                    let stacking: Vec<smithay::desktop::Window> =
                                        state.space.elements().cloned().collect();
                                    windows.sort_by_key(|(_, window, _, _)| {
                                        stacking.iter().position(|candidate| candidate == window)
                                            .unwrap_or(usize::MAX)
                                    });

                                    let discovered_windows = windows.len();
                                    let mut preview_render_elements = 0usize;

                                    if !windows.is_empty() {
                                        let min_x = windows.iter()
                                            .map(|(_, _, _, bounds)| bounds.loc.x)
                                            .min().unwrap();
                                        let min_y = windows.iter()
                                            .map(|(_, _, _, bounds)| bounds.loc.y)
                                            .min().unwrap();
                                        let max_x = windows.iter()
                                            .map(|(_, _, _, bounds)| bounds.loc.x + bounds.size.w)
                                            .max().unwrap();
                                        let max_y = windows.iter()
                                            .map(|(_, _, _, bounds)| bounds.loc.y + bounds.size.h)
                                            .max().unwrap();

                                        let workspace_width = (max_x - min_x).max(1);
                                        let workspace_height = (max_y - min_y).max(1);

                                        let uniform_scale = (
                                            preview.size.w as f64 / workspace_width as f64
                                        ).min(
                                            preview.size.h as f64 / workspace_height as f64
                                        );

                                        let rendered_width =
                                            (workspace_width as f64 * uniform_scale).round() as i32;
                                        let rendered_height =
                                            (workspace_height as f64 * uniform_scale).round() as i32;

                                        let offset_x =
                                            preview.loc.x + (preview.size.w - rendered_width) / 2;
                                        let offset_y =
                                            preview.loc.y + (preview.size.h - rendered_height) / 2;

                                        for (_, window, location, bounds) in windows {
                                            let target = Rectangle::new(
                                                (
                                                    offset_x + ((bounds.loc.x - min_x) as f64
                                                        * uniform_scale).round() as i32,
                                                    offset_y + ((bounds.loc.y - min_y) as f64
                                                        * uniform_scale).round() as i32,
                                                ).into(),
                                                (
                                                    ((bounds.size.w as f64 * uniform_scale)
                                                        .round() as i32).max(1),
                                                    ((bounds.size.h as f64 * uniform_scale)
                                                        .round() as i32).max(1),
                                                ).into(),
                                            );

                                            let raw_preview_elements: Vec<
                                                WaylandSurfaceRenderElement<GlesRenderer>,
                                            > = AsRenderElements::render_elements(
                                                &window,
                                                renderer,
                                                location.to_physical_precise_round(scale),
                                                scale.into(),
                                                1.0,
                                            );

                                            eprintln!(
                                                "[VANTA-RAW-PREVIEW] raw_elements={} location={:?} scale={:?}",
                                                raw_preview_elements.len(),
                                                location,
                                                scale,
                                            );

                                            drop(raw_preview_elements);

                                            let preview_elements: Vec<_> =
                                                smithay::desktop::space::constrain_space_element::<
                                                    GlesRenderer,
                                                    smithay::desktop::Window,
                                                    OverviewRenderElements,
                                                    _,
                                                    _,
                                                >(
                                                    renderer,
                                                    &window,
                                                    target.loc,
                                                    1.0,
                                                    scale,
                                                    target,
                                                    smithay::desktop::space::ConstrainBehavior {
                                                        reference: smithay::desktop::space::ConstrainReference::BoundingBox,
                                                        behavior: ConstrainScaleBehavior::Fit,
                                                        align: ConstrainAlign::CENTER,
                                                    },
                                                )
                                                .collect();

                                            preview_render_elements += preview_elements.len();
                                            custom_elements.extend(preview_elements);
                                        }
                                    }
                                    static OVERVIEW_DIAG_REPORTED: std::sync::atomic::AtomicBool =
                                        std::sync::atomic::AtomicBool::new(false);
                                    if !OVERVIEW_DIAG_REPORTED.swap(
                                        true,
                                        std::sync::atomic::Ordering::Relaxed,
                                    ) {
                                        eprintln!(
                                            "[VANTA-OVERVIEW-DIAG] workspace={} windows={} preview_render_elements={}",
                                            workspace,
                                            discovered_windows,
                                            preview_render_elements,
                                        );
                                    }

                                    if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                                        renderer,
                                        rect.loc.to_physical_precise_round(scale),
                                        buffer,
                                        None,
                                        Some(Rectangle::from_size((256.0, 160.0).into())),
                                        Some(rect.size),
                                        Kind::Unspecified,
                                    ) {
                                        custom_elements.push(element.into());
                                    }

                                }

                                let new_card = layout.new_workspace;
                                if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                                    renderer,
                                    new_card.loc.to_physical_precise_round(scale),
                                    &state.overview_new_buffer,
                                    None,
                                    None,
                                    Some(new_card.size),
                                    Kind::Unspecified,
                                ) {
                                    custom_elements.push(element.into());
                                }

                                let plus_width = 32_i32;
                                let plus_height = 4_i32;
                                let center_x = new_card.loc.x + new_card.size.w / 2;
                                let center_y = new_card.loc.y + new_card.size.h / 2;

                                state.overview_plus_buffer.resize((
                                    plus_height,
                                    plus_width,
                                ));
                                custom_elements.push(
                                    SolidColorRenderElement::from_buffer(
                                        &state.overview_plus_buffer,
                                        Point::<i32, Logical>::from((
                                            center_x - plus_height / 2,
                                            center_y - plus_width / 2,
                                        ))
                                        .to_physical_precise_round(scale),
                                        scale,
                                        1.0,
                                        Kind::Unspecified,
                                    )
                                    .into(),
                                );

                                state.overview_plus_vertical_buffer.resize((
                                    plus_width,
                                    plus_height,
                                ));
                                custom_elements.push(
                                    SolidColorRenderElement::from_buffer(
                                        &state.overview_plus_vertical_buffer,
                                        Point::<i32, Logical>::from((
                                            center_x - plus_width / 2,
                                            center_y - plus_height / 2,
                                        ))
                                        .to_physical_precise_round(scale),
                                        scale,
                                        1.0,
                                        Kind::Unspecified,
                                    )
                                    .into(),
                                );
                            }
                        }
                        let alpha = if state.overview_open { 0.55 } else { 1.0 };

                        // OutputDamageTracker expects front-to-back elements.
                        // It draws them in reverse: background first, foreground last.
                        // Render layer-shell surfaces using their arranged LayerMap
                        // positions. Smithay's output helper currently drops those offsets.
                        let output_geometry =
                            state.space.output_geometry(&output).unwrap();

                        let (front_layers, back_layers) = {
                            let layer_map =
                                smithay::desktop::layer_map_for_output(&output);
                            let mut front = Vec::new();
                            let mut back = Vec::new();

                            for layer in layer_map.layers().rev() {
                                if let Some(geometry) = layer_map.layer_geometry(layer) {
                                    let entry = (layer.clone(), geometry);
                                    match layer.layer() {
                                        smithay::wayland::shell::wlr_layer::Layer::Overlay
                                        | smithay::wayland::shell::wlr_layer::Layer::Top => {
                                            front.push(entry);
                                        }
                                        smithay::wayland::shell::wlr_layer::Layer::Bottom
                                        | smithay::wayland::shell::wlr_layer::Layer::Background => {
                                            back.push(entry);
                                        }
                                    }
                                }
                            }

                            (front, back)
                        };

                        let mut space_elements =
                            Vec::<OverviewRenderElements>::with_capacity(32);

                        // Layer-shell surfaces are temporarily suppressed in Overview
                        // to isolate the source of the large L-shaped render regions.
                        if !state.overview_open {
                            for (layer, geometry) in front_layers {
                            let location = (geometry.loc - output_geometry.loc)
                                .to_physical_precise_round(scale);

                            let rendered = layer.render_elements::<
                                WaylandSurfaceRenderElement<GlesRenderer>,
                            >(
                                renderer,
                                location,
                                Scale::from(scale),
                                alpha,
                            );

                            space_elements.extend(rendered.into_iter().map(|element| {
                                OverviewRenderElements::Space(
                                    smithay::desktop::space::SpaceRenderElements::Surface(element),
                                )
                            }));
                            }
                        }

                        // Overview thumbnails replace full-size application windows.
                        if !state.overview_open {
                            let window_elements = render_animated_windows(
                                state,
                                renderer,
                                &output_geometry,
                                Scale::from(scale),
                                alpha,
                            );

                            space_elements.extend(
                                window_elements
                                    .into_iter()
                                    .map(OverviewRenderElements::Animated),
                            );
                        }

                        // Bottom and background surfaces are also suppressed in Overview.
                        if !state.overview_open {
                            for (layer, geometry) in back_layers {
                            let location = (geometry.loc - output_geometry.loc)
                                .to_physical_precise_round(scale);

                            let rendered = layer.render_elements::<
                                WaylandSurfaceRenderElement<GlesRenderer>,
                            >(
                                renderer,
                                location,
                                Scale::from(scale),
                                alpha,
                            );

                            space_elements.extend(rendered.into_iter().map(|element| {
                                OverviewRenderElements::Space(
                                    smithay::desktop::space::SpaceRenderElements::Surface(element),
                                )
                            }));
                            }
                        }

                        // The corner hint belongs to the desktop background layer:
                        // above wallpaper, but below panels, windows and Overview UI.
                        if state.hot_corner_hint_visible {
                            if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                                renderer,
                                output_geometry.loc.to_physical_precise_round(scale),
                                &state.hot_corner_buffer,
                                None,
                                Some(Rectangle::from_size((24.0, 24.0).into())),
                                Some((24, 24).into()),
                                Kind::Unspecified,
                            ) {
                                space_elements.push(element.into());
                            }
                        }

                        // Never expose desktop content while a session lock is active.
                        // Winit has no presentation acknowledgement here, so this
                        // renderer must not advance the native blank-frame barrier.
                        let elements = if lock_blanking {
                            Vec::new()
                        } else {
                            // Compose renderer-created elements in front-to-back order.
                            crate::scene::compose_front_to_back(
                                custom_elements,
                                space_elements,
                                wallpaper_element,
                            )
                        };

                        let clear_color = if lock_blanking {
                            [0.0, 0.0, 0.0, 1.0]
                        } else if state.overview_open {
                            [0.035, 0.052, 0.078, 1.0]
                        } else {
                            [0.05, 0.06, 0.09, 1.0]
                        };

                        damage_tracker
                            .render_output(
                                renderer,
                                &mut framebuffer,
                                0,
                                &elements,
                                clear_color,
                            )
                            .unwrap();
                    }
                    backend.submit(Some(&[damage])).unwrap();

                    if !first_frame_logged {
                        tracing::info!(
                            first_frame_ms = state.start_time.elapsed().as_secs_f64() * 1000.0,
                            "Vanta first frame submitted"
                        );
                        first_frame_logged = true;
                    }

                    // Do not deliver application frame callbacks while blanking.
                    if !lock_blanking {
                        if state.overview_open {
                            for (id, window) in &state.windows {
                                if !state.minimized_windows.contains_key(id) && window.alive() {
                                    window.send_frame(
                                        &output,
                                        state.start_time.elapsed(),
                                        Some(Duration::ZERO),
                                        |_, _| Some(output.clone()),
                                    );
                                }
                            }
                        } else {
                            state.space.elements().for_each(|window| {
                                window.send_frame(
                                    &output,
                                    state.start_time.elapsed(),
                                    Some(Duration::ZERO),
                                    |_, _| Some(output.clone()),
                                )
                            });
                        }
                    }

                    state.space.refresh();
                    state.popups.cleanup();
                    let _ = state.display_handle.flush_clients();
                    if motion_active {
                        redraw_window_handle.request_redraw();
                    }
                }
                WinitEvent::CloseRequested => {
                    eprintln!("[VANTA-SHUTDOWN] Winit CloseRequested received");
                    state.loop_signal.stop();
                }
                _ => (),
            };
        })?;

    window_handle.request_redraw();
    Ok(())
}
