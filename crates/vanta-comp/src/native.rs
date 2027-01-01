//! Native session and DRM device lifecycle.
//!
//! This milestone handles libseat ownership, Udev discovery, DRM device
//! opening, GBM initialization, EGL/GLES renderer initialization, output
//! discovery, notifier registration, and device removal.
//! DRM modesetting, presentation, and input forwarding are separate milestones.

pub(crate) mod night_light;

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    error::Error,
    os::unix::io::OwnedFd,
    path::{Path, PathBuf},
    rc::Rc,
};

use smithay::{
    backend::{
        allocator::{
            dmabuf::Dmabuf,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
            Fourcc,
        },
        drm::{
            compositor::{DrmCompositor, FrameFlags, PrimaryPlaneElement},
            exporter::gbm::{GbmFramebufferExporter, NodeFilter},
            DrmDevice, DrmDeviceFd, DrmEvent, DrmNode, NodeType,
        },
        egl::{EGLContext, EGLDisplay},
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{
            element::surface::{render_elements_from_surface_tree, WaylandSurfaceRenderElement},
            gles::GlesRenderer,
            ImportDma,
        },
        session::{libseat::LibSeatSession, Event as SessionEvent, Session},
        udev::{UdevBackend, UdevEvent},
    },
    reexports::{
        calloop::{channel, EventLoop, LoopHandle, RegistrationToken},
        drm::control::{connector, crtc, Device as ControlDevice, Mode, ModeTypeFlags},
        rustix::fs::OFlags,
        wayland_server::backend::GlobalId,
    },
    utils::DeviceFd,
    wayland::dmabuf::DmabufFeedbackBuilder,
};
use smithay::{
    output::{Mode as OutputMode, Output, PhysicalProperties, Subpixel},
    utils::Transform,
};
use tracing::{error, info, warn};

use smithay::backend::renderer::element::{
    memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
    render_elements,
    solid::SolidColorRenderElement,
    surface::WaylandSurfaceRenderElement as NativeSurfaceElement,
    utils::{
        ConstrainAlign, ConstrainScaleBehavior, CropRenderElement, RelocateRenderElement,
        RescaleRenderElement,
    },
    AsRenderElements, Kind,
};
use smithay::utils::{IsAlive, Logical, Point, Rectangle, Scale};

use crate::Vanta;
use crate::{
    motion_render::{render_animated_windows, AnimatedWindowElement},
    state::create_overview_glass_buffer,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NativeFrameKind {
    Scene,
    LockBlank,
}

type NativeDrmCompositor = DrmCompositor<
    GbmAllocator<DrmDeviceFd>,
    GbmFramebufferExporter<DrmDeviceFd>,
    NativeFrameKind,
    DrmDeviceFd,
>;

render_elements! {
    NativeSceneElements<=GlesRenderer>;
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    Solid=SolidColorRenderElement,
    Surface=NativeSurfaceElement<GlesRenderer>,
    Space=smithay::desktop::space::SpaceRenderElements<
        GlesRenderer,
        NativeSurfaceElement<GlesRenderer>
    >,
    Animated=AnimatedWindowElement,
    Thumbnail=CropRenderElement<
        RelocateRenderElement<
            RescaleRenderElement<NativeSurfaceElement<GlesRenderer>>
        >
    >,
}

struct NativeOutput {
    connector: connector::Handle,
    crtc: crtc::Handle,
    mode: Mode,
    supported_modes: Vec<vanta_ipc::DisplayModeInfo>,
    name: String,
    physical_size: Option<(u32, u32)>,
    serial_number: u32,
    output: Option<Output>,
    compositor: Option<NativeDrmCompositor>,
}

#[derive(Clone)]
struct GammaRamp {
    crtc: crtc::Handle,
    red: Vec<u16>,
    green: Vec<u16>,
    blue: Vec<u16>,
}

struct NativeDrmDevice {
    gamma_ramps: Vec<GammaRamp>,
    drm: DrmDevice,
    _gbm: GbmDevice<DrmDeviceFd>,
    egl_display: Option<EGLDisplay>,
    renderer: Option<GlesRenderer>,
    wallpaper: Option<MemoryRenderBuffer>,
    outputs: Vec<NativeOutput>,
    session_fd: DeviceFd,
    notifier_token: RegistrationToken,
}

#[derive(Clone)]
pub(crate) struct NativeRendererRegistry {
    devices: Rc<RefCell<HashMap<DrmNode, NativeDrmDevice>>>,
    active_node: Rc<RefCell<Option<DrmNode>>>,
    night_light: Rc<RefCell<night_light::Settings>>,
}

impl NativeRendererRegistry {
    pub(crate) fn night_light_state(&self) -> vanta_ipc::ActionResult {
        let devices = self.devices.borrow();
        let settings = *self.night_light.borrow();

        let output_count = devices
            .values()
            .flat_map(|device| device.outputs.iter())
            .filter(|output| output.output.is_some())
            .count();

        let supported_count = devices
            .values()
            .flat_map(|device| device.outputs.iter())
            .filter(|output| output.output.is_some())
            .filter(|output| {
                devices.values().any(|device| {
                    device
                        .gamma_ramps
                        .iter()
                        .any(|ramp| ramp.crtc == output.crtc)
                })
            })
            .count();

        let supported = output_count > 0 && output_count == supported_count;

        vanta_ipc::ActionResult::NightLight {
            supported,
            enabled: supported && settings.enabled,
            temperature_kelvin: settings.temperature_kelvin,
        }
    }

    pub(crate) fn set_night_light(
        &self,
        enabled: bool,
        temperature_kelvin: u32,
    ) -> Result<vanta_ipc::ActionResult, String> {
        let next = night_light::Settings {
            enabled,
            temperature_kelvin,
        }
        .validate()?;

        let mut devices = self.devices.borrow_mut();
        let previous = *self.night_light.borrow();

        let output_crtcs: Vec<(DrmNode, crtc::Handle)> = devices
            .iter()
            .flat_map(|(node, device)| {
                device
                    .outputs
                    .iter()
                    .filter(|output| output.output.is_some())
                    .map(|output| (*node, output.crtc))
                    .collect::<Vec<_>>()
            })
            .collect();

        if output_crtcs.is_empty() {
            return Err("Night Light requires active native DRM outputs".into());
        }

        for (node, crtc) in &output_crtcs {
            let Some(device) = devices.get(node) else {
                return Err("A native DRM device disappeared during Night Light update".into());
            };
            if !device.gamma_ramps.iter().any(|ramp| ramp.crtc == *crtc) {
                return Err(format!(
                    "Display CRTC {crtc:?} does not support gamma ramps"
                ));
            }
        }

        let mut applied: Vec<(DrmNode, crtc::Handle)> = Vec::new();

        for (node, crtc) in &output_crtcs {
            let device = devices.get_mut(node).expect("validated DRM device");
            let ramp = device
                .gamma_ramps
                .iter()
                .find(|ramp| ramp.crtc == *crtc)
                .expect("validated gamma ramp");

            let transformed = if next.enabled {
                night_light::transform_ramp(
                    &ramp.red,
                    &ramp.green,
                    &ramp.blue,
                    next.temperature_kelvin,
                )?
            } else {
                (ramp.red.clone(), ramp.green.clone(), ramp.blue.clone())
            };

            if let Err(error) =
                device
                    .drm
                    .set_gamma(*crtc, &transformed.0, &transformed.1, &transformed.2)
            {
                for (rollback_node, rollback_crtc) in applied.iter().rev() {
                    if let Some(rollback_device) = devices.get(rollback_node) {
                        if let Some(original) = rollback_device
                            .gamma_ramps
                            .iter()
                            .find(|ramp| ramp.crtc == *rollback_crtc)
                        {
                            let rollback = if previous.enabled {
                                night_light::transform_ramp(
                                    &original.red,
                                    &original.green,
                                    &original.blue,
                                    previous.temperature_kelvin,
                                )
                            } else {
                                Ok((
                                    original.red.clone(),
                                    original.green.clone(),
                                    original.blue.clone(),
                                ))
                            };
                            if let Ok((r, g, b)) = rollback {
                                let _ = rollback_device.drm.set_gamma(*rollback_crtc, &r, &g, &b);
                            }
                        }
                    }
                }
                return Err(format!("Failed to update display gamma ramp: {error}"));
            }

            applied.push((*node, *crtc));
        }

        if let Err(error) = next.save() {
            for (rollback_node, rollback_crtc) in applied.iter().rev() {
                if let Some(rollback_device) = devices.get(rollback_node) {
                    if let Some(original) = rollback_device
                        .gamma_ramps
                        .iter()
                        .find(|ramp| ramp.crtc == *rollback_crtc)
                    {
                        let rollback = if previous.enabled {
                            night_light::transform_ramp(
                                &original.red,
                                &original.green,
                                &original.blue,
                                previous.temperature_kelvin,
                            )
                        } else {
                            Ok((
                                original.red.clone(),
                                original.green.clone(),
                                original.blue.clone(),
                            ))
                        };
                        if let Ok((r, g, b)) = rollback {
                            let _ = rollback_device.drm.set_gamma(*rollback_crtc, &r, &g, &b);
                        }
                    }
                }
            }
            return Err(format!("Failed to persist Night Light settings: {error}"));
        }

        *self.night_light.borrow_mut() = next;

        Ok(vanta_ipc::ActionResult::NightLight {
            supported: true,
            enabled: next.enabled,
            temperature_kelvin: next.temperature_kelvin,
        })
    }

    /// Verify that every published compositor output has a live DRM
    /// compositor and renderer before allowing presentation-dependent work.
    pub(crate) fn supports_session_lock(&self, outputs: &[Output]) -> bool {
        if outputs.is_empty() {
            return false;
        }

        let devices = self.devices.borrow();

        let active_count = devices
            .values()
            .flat_map(|device| device.outputs.iter())
            .filter(|output| output.output.is_some())
            .count();

        if active_count != outputs.len() {
            return false;
        }

        outputs.iter().all(|target| {
            devices.values().any(|device| {
                device.renderer.is_some()
                    && device.outputs.iter().any(|native_output| {
                        native_output.output.as_ref() == Some(target)
                            && native_output.compositor.is_some()
                    })
            })
        })
    }

    pub(crate) fn displays(&self) -> Vec<vanta_ipc::DisplayInfo> {
        self.devices
            .borrow()
            .values()
            .flat_map(|device| device.outputs.iter())
            .filter(|output| output.output.is_some())
            .map(|output| {
                let (width, height) = output.mode.size();
                let (physical_width_mm, physical_height_mm) = output
                    .physical_size
                    .map(|(width, height)| (Some(width), Some(height)))
                    .unwrap_or((None, None));

                vanta_ipc::DisplayInfo {
                    name: output.name.clone(),
                    width: width as u32,
                    height: height as u32,
                    refresh_millihz: output.mode.vrefresh().saturating_mul(1000),
                    physical_width_mm,
                    physical_height_mm,
                    available_modes: output.supported_modes.clone(),
                }
            })
            .collect()
    }

    pub(crate) fn import_dmabuf(&self, dmabuf: &Dmabuf) -> bool {
        let Some(node) = *self.active_node.borrow() else {
            return false;
        };

        let mut devices = self.devices.borrow_mut();
        let Some(renderer) = devices
            .get_mut(&node)
            .and_then(|device| device.renderer.as_mut())
        else {
            return false;
        };

        if renderer.import_dmabuf(dmabuf, None).is_err() {
            return false;
        }

        if dmabuf.node().is_none() {
            dmabuf.set_node(node);
        }

        true
    }
}

pub(crate) struct NativeSession {
    _session: Rc<RefCell<LibSeatSession>>,
}

fn close_session_device(session: &Rc<RefCell<LibSeatSession>>, fd: DeviceFd) {
    let owned_fd: OwnedFd = match fd.try_into() {
        Ok(fd) => fd,
        Err(fd) => {
            error!(
                raw_fd = std::os::unix::io::AsRawFd::as_raw_fd(&fd),
                "Cannot close DRM device: device FD still has outstanding owners"
            );
            return;
        }
    };

    if let Err(err) = session.borrow_mut().close(owned_fd) {
        warn!(?err, "Failed to close DRM device through libseat");
    }
}

fn discover_outputs(node: DrmNode, drm: &DrmDevice) -> Result<Vec<NativeOutput>, Box<dyn Error>> {
    let resources = drm.resource_handles()?;
    let mut outputs = Vec::new();
    let mut used_crtcs = HashSet::new();

    info!(
        ?node,
        connectors = resources.connectors().len(),
        crtcs = resources.crtcs().len(),
        "Enumerating native DRM display resources"
    );

    for connector_handle in resources.connectors() {
        let connector_info = match drm.get_connector(*connector_handle, true) {
            Ok(info) => info,
            Err(err) => {
                warn!(
                    ?node,
                    ?connector_handle,
                    ?err,
                    "Failed to probe DRM connector"
                );
                continue;
            }
        };

        if connector_info.state() != connector::State::Connected {
            tracing::debug!(
                ?node,
                connector = %connector_info,
                state = ?connector_info.state(),
                "Skipping disconnected DRM connector"
            );
            continue;
        }

        let mode = connector_info
            .modes()
            .iter()
            .copied()
            .find(|mode| mode.mode_type().contains(ModeTypeFlags::PREFERRED))
            .or_else(|| {
                connector_info.modes().iter().copied().max_by_key(|mode| {
                    let (width, height) = mode.size();
                    (u32::from(width) * u32::from(height), mode.vrefresh())
                })
            });

        let Some(mode) = mode else {
            warn!(
                ?node,
                connector = %connector_info,
                "Connected DRM connector reports no display modes"
            );
            continue;
        };

        let mut supported_modes: Vec<vanta_ipc::DisplayModeInfo> = connector_info
            .modes()
            .iter()
            .map(|mode| {
                let (width, height) = mode.size();
                vanta_ipc::DisplayModeInfo {
                    width: u32::from(width),
                    height: u32::from(height),
                    refresh_millihz: mode.vrefresh().saturating_mul(1000),
                }
            })
            .collect();

        supported_modes.sort_by_key(|mode| (mode.width, mode.height, mode.refresh_millihz));
        supported_modes.dedup();

        let mut selected = None;

        'encoder_search: for encoder_handle in connector_info.encoders() {
            let encoder_info = match drm.get_encoder(*encoder_handle) {
                Ok(info) => info,
                Err(err) => {
                    warn!(?node, ?encoder_handle, ?err, "Failed to query DRM encoder");
                    continue;
                }
            };

            for crtc_handle in resources.filter_crtcs(encoder_info.possible_crtcs()) {
                if used_crtcs.contains(&crtc_handle) {
                    continue;
                }

                selected = Some(NativeOutput {
                    connector: *connector_handle,
                    crtc: crtc_handle,
                    mode,
                    supported_modes: supported_modes.clone(),
                    name: connector_info.to_string(),
                    physical_size: connector_info.size(),
                    serial_number: connector_info.interface_id(),
                    output: None,
                    compositor: None,
                });

                break 'encoder_search;
            }
        }

        match selected {
            Some(output) => {
                let (width, height) = output.mode.size();

                info!(
                    ?node,
                    connector = %connector_info,
                    ?output.crtc,
                    mode = %output.mode.name().to_string_lossy(),
                    width,
                    height,
                    refresh_hz = output.mode.vrefresh(),
                    "Selected native DRM display configuration"
                );

                used_crtcs.insert(output.crtc);
                outputs.push(output);
            }
            None => {
                warn!(
                    ?node,
                    connector = %connector_info,
                    "No compatible unused CRTC found"
                );
            }
        }
    }

    info!(
        ?node,
        output_count = outputs.len(),
        "Native DRM connector discovery completed"
    );

    Ok(outputs)
}

fn initialize_native_renderer(
    node: DrmNode,
    gbm: &GbmDevice<DrmDeviceFd>,
) -> Result<(EGLDisplay, GlesRenderer), Box<dyn Error>> {
    // The renderer is created and used on the compositor event-loop thread.
    // No other thread may make this EGL context current concurrently.
    let display = unsafe { EGLDisplay::new(gbm.clone())? };
    let context = EGLContext::new(&display)?;
    let renderer = unsafe { GlesRenderer::new(context)? };

    info!(
        ?node,
        software = renderer.is_software(),
        "Initialized native EGL/GLES renderer"
    );

    Ok((display, renderer))
}

fn sync_native_output(
    state: &mut Vanta,
    devices: &mut HashMap<DrmNode, NativeDrmDevice>,
    globals: &mut Vec<GlobalId>,
) {
    // Remove every previously published native output before rebuilding topology.
    for id in globals.drain(..) {
        state.display_handle.remove_global::<Vanta>(id);
    }

    let previous_outputs: Vec<Output> = state.space.outputs().cloned().collect();
    for output in previous_outputs {
        state.space.unmap_output(&output);
    }

    state.output = None;

    for device in devices.values_mut() {
        for native_output in &mut device.outputs {
            native_output.compositor.take();
            native_output.output = None;
        }
    }

    if let Some(registry) = &state.native_renderer_registry {
        *registry.active_node.borrow_mut() = None;
    }

    // Snapshot connector metadata so each output can be initialized independently.
    let candidates: Vec<_> = devices
        .iter()
        .filter(|(_, device)| device.renderer.is_some())
        .flat_map(|(node, device)| {
            device.outputs.iter().map(move |native_output| {
                (
                    *node,
                    native_output.connector,
                    native_output.crtc,
                    native_output.mode,
                    native_output.name.clone(),
                    native_output.physical_size,
                    native_output.serial_number,
                )
            })
        })
        .collect();

    if candidates.is_empty() {
        state.relayout_windows();
        let current_outputs: Vec<Output> = state.space.outputs().cloned().collect();
        state
            .session_lock_controller
            .reconcile_outputs(current_outputs);
        cleanup_failed_session_lock(state);
        info!("No active native DRM outputs are currently available");
        return;
    }

    let mut next_x = 0i32;
    let mut first_output = None;
    let mut initialized = 0usize;
    let mut render_targets = Vec::new();

    for (node, connector, crtc, drm_mode, name, physical_size, serial_number) in candidates {
        let (width, height) = drm_mode.size();
        let refresh = i32::try_from(drm_mode.vrefresh().saturating_mul(1000)).unwrap_or(60_000);

        let physical_size = physical_size
            .map(|(width, height)| {
                (
                    i32::try_from(width).unwrap_or(0),
                    i32::try_from(height).unwrap_or(0),
                )
            })
            .unwrap_or((0, 0));

        let mode = OutputMode {
            size: (i32::from(width), i32::from(height)).into(),
            refresh,
        };

        let output = Output::new(
            name.clone(),
            PhysicalProperties {
                size: physical_size.into(),
                subpixel: Subpixel::Unknown,
                make: "Sorabbyngo".into(),
                model: name.clone(),
                serial_number: serial_number.to_string(),
            },
        );

        output.change_current_state(
            Some(mode),
            Some(Transform::Normal),
            None,
            Some((next_x, 0).into()),
        );
        output.set_preferred(mode);

        let Some(device) = devices.get_mut(&node) else {
            warn!(?node, "Native DRM device disappeared during output setup");
            continue;
        };

        let surface = match device.drm.create_surface(crtc, drm_mode, &[connector]) {
            Ok(surface) => surface,
            Err(err) => {
                warn!(?node, ?err, connector = %name, "Failed to create native DRM surface");
                continue;
            }
        };

        let Some(renderer) = device.renderer.as_ref() else {
            warn!(?node, connector = %name, "Native renderer unavailable during output setup");
            continue;
        };

        let renderer_formats = renderer.dmabuf_formats();
        let render_node = node
            .node_with_type(NodeType::Render)
            .and_then(Result::ok)
            .unwrap_or(node);

        match DmabufFeedbackBuilder::new(render_node.dev_id(), renderer_formats.clone()).build() {
            Ok(feedback) => {
                if let Some(global) = state.dmabuf_global {
                    state.dmabuf_state.set_default_feedback(&global, &feedback);
                } else {
                    state.dmabuf_global = Some(
                        state
                            .dmabuf_state
                            .create_global_with_default_feedback::<Vanta>(
                                &state.display_handle,
                                &feedback,
                            ),
                    );
                }
            }
            Err(err) => warn!(?node, ?err, "Failed to build native DMA-BUF feedback"),
        }

        let allocator = GbmAllocator::new(
            device._gbm.clone(),
            GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
        );
        let framebuffer_exporter =
            GbmFramebufferExporter::new(device._gbm.clone(), NodeFilter::None);

        let compositor = match DrmCompositor::new(
            &output,
            surface,
            None,
            allocator,
            framebuffer_exporter,
            [Fourcc::Argb8888],
            renderer_formats.into_iter(),
            device.drm.cursor_size(),
            Some(device._gbm.clone()),
        ) {
            Ok(compositor) => compositor,
            Err(err) => {
                warn!(?node, ?err, connector = %name, "Failed to initialize native DRM compositor");
                continue;
            }
        };

        let Some(native_output) = device
            .outputs
            .iter_mut()
            .find(|item| item.connector == connector && item.crtc == crtc)
        else {
            warn!(?node, connector = %name, "Native output disappeared during compositor setup");
            continue;
        };

        native_output.output = Some(output.clone());
        native_output.compositor = Some(compositor);

        globals.push(output.create_global::<Vanta>(&state.display_handle));
        state.space.map_output(&output, (next_x, 0));

        {
            let mut layer_map = smithay::desktop::layer_map_for_output(&output);
            layer_map.arrange();
        }

        if first_output.is_none() {
            first_output = Some(output.clone());
            if let Some(registry) = &state.native_renderer_registry {
                *registry.active_node.borrow_mut() = Some(node);
            }
        }

        next_x = next_x.saturating_add(i32::from(width));
        initialized += 1;

        info!(
            ?node,
            connector = %name,
            width,
            height,
            refresh_millihz = refresh,
            "Initialized native DRM compositor and published Wayland output"
        );

        render_targets.push((node, crtc));
    }

    state.output = first_output;
    state.relayout_windows();

    let current_outputs: Vec<Output> = state.space.outputs().cloned().collect();
    state
        .session_lock_controller
        .reconcile_outputs(current_outputs);
    cleanup_failed_session_lock(state);

    for (node, crtc) in render_targets {
        render_native_scene(state, node, crtc, devices);
    }

    info!(
        initialized,
        "Native multi-monitor output synchronization complete"
    );
}

fn cleanup_failed_session_lock(state: &mut Vanta) {
    use crate::handlers::session_lock::SessionLockPhase;

    if state.session_lock_controller.phase() == SessionLockPhase::FailedClosed {
        state.fail_closed_session_lock();
    }
}

fn fail_lock_render_if_active(
    state: &mut Vanta,
    node: DrmNode,
    crtc: impl Into<Option<crtc::Handle>>,
    reason: &'static str,
) {
    let crtc = crtc.into();

    if state.session_lock_controller.phase()
        != crate::handlers::session_lock::SessionLockPhase::Unlocked
        || state.session_lock_controller.has_tracked_outputs()
    {
        state.fail_closed_session_lock();

        error!(
            ?node,
            ?crtc,
            reason,
            "Native output failed during session-lock rendering"
        );
    }
}

fn render_native_scene(
    state: &mut Vanta,
    node: DrmNode,
    crtc: crtc::Handle,
    devices: &mut HashMap<DrmNode, NativeDrmDevice>,
) {
    static LAYER_DIAGNOSTIC_FRAME: std::sync::atomic::AtomicUsize =
        std::sync::atomic::AtomicUsize::new(0);
    let log_layer_diagnostics =
        LAYER_DIAGNOSTIC_FRAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 120 == 0;

    let Some(output) = devices
        .get(&node)
        .and_then(|device| device.outputs.iter().find(|item| item.crtc == crtc))
        .and_then(|native_output| native_output.output.clone())
    else {
        fail_lock_render_if_active(
            state,
            node,
            Some(crtc),
            "Output disappeared during lock transition",
        );
        return;
    };
    let Some(output_geometry) = state.space.output_geometry(&output) else {
        fail_lock_render_if_active(
            state,
            node,
            Some(crtc),
            "Output geometry unavailable during lock transition",
        );
        return;
    };

    let scale = output.current_scale().fractional_scale();
    let force_blank_update = state.session_lock_controller.needs_blank_frame(&output);

    let Some(device) = devices.get_mut(&node) else {
        fail_lock_render_if_active(
            state,
            node,
            Some(crtc),
            "DRM device unavailable during lock transition",
        );
        return;
    };
    let Some(renderer) = device.renderer.as_mut() else {
        fail_lock_render_if_active(
            state,
            node,
            Some(crtc),
            "DRM renderer unavailable during lock transition",
        );
        return;
    };
    let Some(native_output) = device.outputs.iter_mut().find(|item| item.crtc == crtc) else {
        fail_lock_render_if_active(
            state,
            node,
            Some(crtc),
            "DRM output unavailable during lock transition",
        );
        return;
    };
    let Some(compositor) = native_output.compositor.as_mut() else {
        fail_lock_render_if_active(
            state,
            node,
            Some(crtc),
            "DRM compositor unavailable during lock transition",
        );
        return;
    };

    if force_blank_update {
        if let Err(err) = compositor.reset_state() {
            fail_lock_render_if_active(
                state,
                node,
                crtc,
                "Failed to force full native blank frame update",
            );
            error!(
                ?node,
                ?crtc,
                ?err,
                "Failed to force full native blank frame update"
            );
            return;
        }
    }

    let mut overlay_elements = Vec::<NativeSceneElements>::with_capacity(8);
    let mut desktop_elements = Vec::<NativeSceneElements>::with_capacity(32);
    let mut wallpaper_element = None;

    if let Some(wallpaper) = device.wallpaper.as_ref() {
        if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            Point::<i32, Logical>::from((0, 0)).to_physical_precise_round(scale),
            wallpaper,
            None,
            None,
            Some(output_geometry.size),
            Kind::Unspecified,
        ) {
            wallpaper_element = Some(NativeSceneElements::Memory(element));
        }
    }

    if let Some(preview) = state.snap_preview {
        state.snap_preview_buffer.resize(preview.size);
        overlay_elements.push(NativeSceneElements::Solid(
            SolidColorRenderElement::from_buffer(
                &state.snap_preview_buffer,
                preview.loc.to_physical_precise_round(scale),
                scale,
                1.0,
                Kind::Unspecified,
            ),
        ));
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
            overlay_elements.push(NativeSceneElements::Memory(element));
        }
    }

    if state.overview_open {
        if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            Point::<i32, Logical>::from((12, 12)).to_physical_precise_round(scale),
            &state.overview_indicator_buffer,
            None,
            Some(Rectangle::from_size((128.0, 20.0).into())),
            Some((128, 20).into()),
            Kind::Unspecified,
        ) {
            overlay_elements.push(NativeSceneElements::Memory(element));
        }

        if let Some(layout) = state.overview_layout() {
            while state.overview_card_buffers.len() < layout.thumbnails.len() {
                state
                    .overview_card_buffers
                    .push(create_overview_glass_buffer());
            }

            for (workspace, rect) in &layout.thumbnails {
                if let Some(buffer) = state.overview_card_buffers.get(*workspace as usize) {
                    if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        rect.loc.to_physical_precise_round(scale),
                        buffer,
                        None,
                        None,
                        Some(rect.size),
                        Kind::Unspecified,
                    ) {
                        overlay_elements.push(NativeSceneElements::Memory(element));
                    }
                }
            }

            if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                layout.active_preview.loc.to_physical_precise_round(scale),
                &state.overview_active_buffer,
                None,
                None,
                Some(layout.active_preview.size),
                Kind::Unspecified,
            ) {
                overlay_elements.push(NativeSceneElements::Memory(element));
            }

            if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                layout.new_workspace.loc.to_physical_precise_round(scale),
                &state.overview_new_buffer,
                None,
                None,
                Some(layout.new_workspace.size),
                Kind::Unspecified,
            ) {
                overlay_elements.push(NativeSceneElements::Memory(element));
            }
        }
    }

    if state.overview_open {
        info!(
            active_workspace = state.active_workspace,
            "Native overview scene rendering entered"
        );

        let mut thumbnail_elements = Vec::<NativeSceneElements>::new();

        if let Some(layout) = state.overview_layout() {
            info!(
                thumbnail_workspaces = layout.thumbnails.len(),
                "Native overview layout generated"
            );
            let overview_surfaces = layout
                .thumbnails
                .iter()
                .map(|(workspace, rect)| (*workspace, *rect))
                .chain(std::iter::once((
                    state.active_workspace,
                    layout.active_preview,
                )));

            for (workspace, rect) in overview_surfaces {
                let is_active = workspace == state.active_workspace;
                let inset = if is_active { 16 } else { 5 };
                let reserved_height = if is_active { 38 } else { 12 };

                let preview: Rectangle<i32, Logical> = Rectangle::new(
                    (rect.loc.x + inset, rect.loc.y + inset).into(),
                    (
                        (rect.size.w - inset * 2).max(1),
                        (rect.size.h - inset - reserved_height).max(1),
                    )
                        .into(),
                );

                let mut windows: Vec<(
                    u64,
                    smithay::desktop::Window,
                    Point<i32, Logical>,
                    Rectangle<i32, Logical>,
                )> = state
                    .windows
                    .iter()
                    .filter(|(id, window)| {
                        state.window_workspaces.get(id) == Some(&workspace)
                            && !state.minimized_windows.contains_key(id)
                            && window.alive()
                    })
                    .filter_map(|(id, window)| {
                        let location = state
                            .space
                            .element_location(window)
                            .or_else(|| state.window_locations.get(id).copied())?;

                        let geometry = window.geometry();
                        let bbox = window.bbox_with_popups();
                        let bounds = Rectangle::new(location + bbox.loc - geometry.loc, bbox.size);

                        Some((*id, window.clone(), location, bounds))
                    })
                    .collect();

                info!(
                    workspace,
                    matched_windows = windows.len(),
                    "Native overview workspace thumbnail input"
                );

                windows.sort_by_key(|(id, _, _, _)| *id);

                let stacking: Vec<smithay::desktop::Window> =
                    state.space.elements().cloned().collect();

                windows.sort_by_key(|(_, window, _, _)| {
                    stacking
                        .iter()
                        .position(|candidate| candidate == window)
                        .unwrap_or(usize::MAX)
                });

                if windows.is_empty() {
                    continue;
                }

                let min_x = windows
                    .iter()
                    .map(|(_, _, _, bounds)| bounds.loc.x)
                    .min()
                    .unwrap();
                let min_y = windows
                    .iter()
                    .map(|(_, _, _, bounds)| bounds.loc.y)
                    .min()
                    .unwrap();
                let max_x = windows
                    .iter()
                    .map(|(_, _, _, bounds)| bounds.loc.x + bounds.size.w)
                    .max()
                    .unwrap();
                let max_y = windows
                    .iter()
                    .map(|(_, _, _, bounds)| bounds.loc.y + bounds.size.h)
                    .max()
                    .unwrap();

                let workspace_width = (max_x - min_x).max(1);
                let workspace_height = (max_y - min_y).max(1);

                let uniform_scale = (preview.size.w as f64 / workspace_width as f64)
                    .min(preview.size.h as f64 / workspace_height as f64);

                let rendered_width = (workspace_width as f64 * uniform_scale).round() as i32;
                let rendered_height = (workspace_height as f64 * uniform_scale).round() as i32;

                let offset_x = preview.loc.x + (preview.size.w - rendered_width) / 2;
                let offset_y = preview.loc.y + (preview.size.h - rendered_height) / 2;

                for (_, window, _location, bounds) in windows {
                    let target = Rectangle::new(
                        (
                            offset_x
                                + ((bounds.loc.x - min_x) as f64 * uniform_scale).round() as i32,
                            offset_y
                                + ((bounds.loc.y - min_y) as f64 * uniform_scale).round() as i32,
                        )
                            .into(),
                        (
                            ((bounds.size.w as f64 * uniform_scale).round() as i32).max(1),
                            ((bounds.size.h as f64 * uniform_scale).round() as i32).max(1),
                        )
                            .into(),
                    );

                    let elements = smithay::desktop::space::constrain_space_element::<
                        GlesRenderer,
                        smithay::desktop::Window,
                        NativeSceneElements,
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
                    );

                    let elements: Vec<_> = elements.collect();
                    info!(
                        workspace,
                        generated_elements = elements.len(),
                        "Native overview window thumbnail elements"
                    );
                    thumbnail_elements.extend(elements);
                }
            }
        }

        // Indicator remains first; glass cards render over thumbnail content.
        let insert_at = usize::from(!overlay_elements.is_empty());
        overlay_elements.splice(insert_at..insert_at, thumbnail_elements);
    }

    let (front_layers, back_layers) = {
        let layer_map = smithay::desktop::layer_map_for_output(&output);

        if log_layer_diagnostics {
            info!(
                layer_count = layer_map.layers().count(),
                output_geometry = ?output_geometry,
                "Native layer map snapshot"
            );
        }
        let mut front = Vec::new();
        let mut back = Vec::new();

        for layer in layer_map.layers().rev() {
            if let Some(geometry) = layer_map.layer_geometry(layer) {
                let entry = (layer.clone(), geometry);
                match layer.layer() {
                    smithay::wayland::shell::wlr_layer::Layer::Overlay
                    | smithay::wayland::shell::wlr_layer::Layer::Top => front.push(entry),
                    smithay::wayland::shell::wlr_layer::Layer::Bottom
                    | smithay::wayland::shell::wlr_layer::Layer::Background => back.push(entry),
                }
            }
        }

        (front, back)
    };

    for (layer, geometry) in front_layers {
        if state.overview_open {
            continue;
        }
        let location = (geometry.loc - output_geometry.loc).to_physical_precise_round(scale);
        let rendered: Vec<_> = layer
            .render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
                renderer,
                location,
                Scale::from(scale),
                1.0,
            )
            .into_iter()
            .collect();

        if log_layer_diagnostics {
            info!(
                layer = ?layer.layer(),
                geometry = ?geometry,
                rendered_elements = rendered.len(),
                "Native front layer render"
            );
        }

        desktop_elements.extend(rendered.into_iter().map(NativeSceneElements::Surface));
    }

    if !state.overview_open {
        let windows =
            render_animated_windows(state, renderer, &output_geometry, Scale::from(scale), 1.0);
        desktop_elements.extend(windows.into_iter().map(NativeSceneElements::Animated));
    }

    for (layer, geometry) in back_layers {
        if state.overview_open {
            continue;
        }
        let location = (geometry.loc - output_geometry.loc).to_physical_precise_round(scale);
        let rendered: Vec<_> = layer
            .render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
                renderer,
                location,
                Scale::from(scale),
                1.0,
            )
            .into_iter()
            .collect();

        if log_layer_diagnostics {
            info!(
                layer = ?layer.layer(),
                geometry = ?geometry,
                rendered_elements = rendered.len(),
                "Native back layer render"
            );
        }

        desktop_elements.extend(rendered.into_iter().map(NativeSceneElements::Surface));
    }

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
            desktop_elements.push(NativeSceneElements::Memory(element));
        }
    }

    use crate::handlers::session_lock::SessionLockPhase;

    let lock_phase = state.session_lock_controller.phase();
    let lock_blanking = lock_phase != SessionLockPhase::Unlocked;

    let elements = match lock_phase {
        SessionLockPhase::Unlocked => crate::scene::compose_front_to_back(
            overlay_elements,
            desktop_elements,
            wallpaper_element,
        ),
        SessionLockPhase::Locked => {
            let lock_surface = state.session_lock_surfaces.get(&output);

            match lock_surface {
                Some(surface)
                    if surface.alive()
                        && surface.with_committed_state(|committed| {
                            committed.is_some_and(|state| state.size.is_some())
                        }) =>
                {
                    render_elements_from_surface_tree::<
                        GlesRenderer,
                        WaylandSurfaceRenderElement<GlesRenderer>,
                    >(
                        renderer,
                        surface.wl_surface(),
                        Point::<i32, Logical>::from((0, 0)).to_physical_precise_round(scale),
                        Scale::from(scale),
                        1.0,
                        Kind::Unspecified,
                    )
                    .into_iter()
                    .map(NativeSceneElements::Surface)
                    .collect()
                }
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    };

    // An opaque black frame is used throughout every non-unlocked lock phase.
    let clear_color = if lock_blanking {
        [0.0, 0.0, 0.0, 1.0]
    } else if state.overview_open {
        [0.035, 0.052, 0.078, 1.0]
    } else {
        [0.05, 0.06, 0.09, 1.0]
    };

    let frame_result = match compositor.render_frame::<_, _>(
        renderer,
        &elements,
        clear_color,
        FrameFlags::empty(),
    ) {
        Ok(result) => result,
        Err(err) => {
            fail_lock_render_if_active(state, node, Some(crtc), "Native frame rendering failed");
            warn!(?node, ?crtc, ?err, "Failed to render native desktop scene");
            return;
        }
    };

    if frame_result.is_empty {
        if force_blank_update {
            fail_lock_render_if_active(
                state,
                node,
                crtc,
                "Forced blank frame unexpectedly produced no update",
            );
        }
        return;
    }

    let sync_result = match &frame_result.primary_element {
        PrimaryPlaneElement::Swapchain(primary) => primary.sync.wait(),
        PrimaryPlaneElement::Element(_) => Ok(()),
    };

    if let Err(err) = sync_result {
        fail_lock_render_if_active(
            state,
            node,
            Some(crtc),
            "Native frame synchronization failed",
        );
        warn!(
            ?node,
            ?crtc,
            ?err,
            "Native desktop frame synchronization failed"
        );
        return;
    }

    drop(frame_result);

    let frame_kind = if force_blank_update {
        NativeFrameKind::LockBlank
    } else {
        NativeFrameKind::Scene
    };

    if let Err(err) = compositor.queue_frame(frame_kind) {
        fail_lock_render_if_active(state, node, Some(crtc), "Native frame queueing failed");
        warn!(?node, ?crtc, ?err, "Failed to queue native desktop scene");
    } else {
        if force_blank_update && !state.session_lock_controller.queue_blank_frame(&output) {
            fail_lock_render_if_active(
                state,
                node,
                crtc,
                "Blank frame was queued but the lock controller rejected its pending state",
            );
            error!(
                ?node,
                ?crtc,
                "Blank frame was queued but the lock controller rejected its pending state"
            );
            return;
        }
        tracing::trace!(?node, ?crtc, "Queued native desktop scene");
    }
}

fn capture_gamma_ramps(
    drm: &DrmDevice,
    outputs: &[NativeOutput],
    existing: &[GammaRamp],
) -> Result<Vec<GammaRamp>, Box<dyn Error>> {
    let mut ramps = Vec::new();

    for output in outputs {
        if existing.iter().any(|ramp| ramp.crtc == output.crtc) {
            ramps.push(
                existing
                    .iter()
                    .find(|ramp| ramp.crtc == output.crtc)
                    .expect("checked gamma snapshot")
                    .clone(),
            );
            continue;
        }

        let info = drm.get_crtc(output.crtc)?;
        let length = info.gamma_length() as usize;
        if length == 0 {
            return Err(format!("CRTC {:?} has no gamma ramp", output.crtc).into());
        }

        let mut red = vec![0; length];
        let mut green = vec![0; length];
        let mut blue = vec![0; length];
        drm.get_gamma(output.crtc, &mut red, &mut green, &mut blue)?;

        ramps.push(GammaRamp {
            crtc: output.crtc,
            red,
            green,
            blue,
        });
    }

    Ok(ramps)
}

fn restore_gamma_ramps(device: &NativeDrmDevice) {
    if !device.drm.is_active() {
        return;
    }

    for ramp in &device.gamma_ramps {
        if let Err(error) = device
            .drm
            .set_gamma(ramp.crtc, &ramp.red, &ramp.green, &ramp.blue)
        {
            warn!(?error, crtc = ?ramp.crtc, "Failed to restore original display gamma ramp");
        }
    }
}

fn apply_saved_gamma_ramps(device: &NativeDrmDevice, settings: night_light::Settings) {
    if !device.drm.is_active() || !settings.enabled {
        return;
    }

    for ramp in &device.gamma_ramps {
        match night_light::transform_ramp(
            &ramp.red,
            &ramp.green,
            &ramp.blue,
            settings.temperature_kelvin,
        ) {
            Ok((red, green, blue)) => {
                if let Err(error) = device.drm.set_gamma(ramp.crtc, &red, &green, &blue) {
                    warn!(?error, crtc = ?ramp.crtc, "Failed to apply Night Light gamma ramp");
                }
            }
            Err(error) => warn!(%error, crtc = ?ramp.crtc, "Invalid Night Light gamma ramp"),
        }
    }
}

fn refresh_device_outputs(
    node: DrmNode,
    device: &mut NativeDrmDevice,
    settings: night_light::Settings,
) {
    if !device.drm.is_active() {
        return;
    }

    match discover_outputs(node, &device.drm) {
        Ok(outputs) => {
            let next_crtcs: HashSet<_> = outputs.iter().map(|output| output.crtc).collect();

            for ramp in &device.gamma_ramps {
                if !next_crtcs.contains(&ramp.crtc) {
                    if let Err(error) =
                        device
                            .drm
                            .set_gamma(ramp.crtc, &ramp.red, &ramp.green, &ramp.blue)
                    {
                        warn!(?error, crtc = ?ramp.crtc, "Failed to restore disconnected CRTC gamma");
                    }
                }
            }

            match capture_gamma_ramps(&device.drm, &outputs, &device.gamma_ramps) {
                Ok(ramps) => {
                    device.gamma_ramps = ramps;
                    device.outputs = outputs;
                    apply_saved_gamma_ramps(device, settings);
                }
                Err(error) => {
                    warn!(
                        ?node,
                        ?error,
                        "Failed to capture native display gamma ramps"
                    );
                    device.outputs = outputs;
                }
            }
        }
        Err(error) => warn!(?node, ?error, "Native DRM output discovery failed"),
    }
}

fn add_drm_device(
    node: DrmNode,
    path: &Path,
    session: &Rc<RefCell<LibSeatSession>>,
    handle: &LoopHandle<'_, Vanta>,
    devices_shared: &Rc<RefCell<HashMap<DrmNode, NativeDrmDevice>>>,
    night_light_settings: &Rc<RefCell<night_light::Settings>>,
    devices: &mut HashMap<DrmNode, NativeDrmDevice>,
) -> Result<(), Box<dyn Error>> {
    if devices.contains_key(&node) {
        info!(?node, "DRM device already registered");
        return Ok(());
    }

    let owned_fd = session.borrow_mut().open(
        path,
        OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
    )?;

    let session_fd = DeviceFd::from(owned_fd);
    let drm_fd = DrmDeviceFd::new(session_fd.clone());

    let (drm, notifier) = match DrmDevice::new(drm_fd.clone(), true) {
        Ok(result) => result,
        Err(err) => {
            drop(drm_fd);
            close_session_device(session, session_fd);
            return Err(Box::new(err));
        }
    };

    let gbm = match GbmDevice::new(drm_fd.clone()) {
        Ok(gbm) => gbm,
        Err(err) => {
            drop(notifier);
            drop(drm);
            drop(drm_fd);
            close_session_device(session, session_fd);
            return Err(Box::new(err));
        }
    };

    let (egl_display, renderer) = match initialize_native_renderer(node, &gbm) {
        Ok((display, renderer)) => (Some(display), Some(renderer)),
        Err(err) => {
            warn!(
                ?node,
                ?err,
                "Native EGL/GLES initialization failed; device will remain unavailable for output publication"
            );
            (None, None)
        }
    };

    let wallpaper = match crate::winit::load_wallpaper() {
        Ok(buffer) => Some(buffer),
        Err(err) => {
            warn!(?node, ?err, "Failed to load the Vanta desktop wallpaper");
            None
        }
    };

    let outputs = match discover_outputs(node, &drm) {
        Ok(outputs) => outputs,
        Err(err) => {
            warn!(?node, ?err, "Initial native DRM output discovery failed");
            Vec::new()
        }
    };

    let gamma_ramps = match capture_gamma_ramps(&drm, &outputs, &[]) {
        Ok(ramps) => ramps,
        Err(error) => {
            warn!(
                ?node,
                ?error,
                "Night Light gamma capture unavailable on this DRM device"
            );
            Vec::new()
        }
    };

    let devices_for_vblank = Rc::clone(devices_shared);
    let notifier_token = match handle.insert_source(
        notifier,
        move |event, _metadata, state: &mut Vanta| match event {
            DrmEvent::VBlank(crtc) => {
                static VBLANK_DIAGNOSTIC_COUNT: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(0);
                let vblank_sequence =
                    VBLANK_DIAGNOSTIC_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if vblank_sequence < 10 {
                    eprintln!(
                        "[NATIVE-VBLANK] event={} node={:?} crtc={:?}",
                        vblank_sequence, node, crtc
                    );
                }

                let mut devices = devices_for_vblank.borrow_mut();
                let mut completion_error = false;

                let completed_frame = if let Some(device) = devices.get_mut(&node) {
                    if let Some(output) =
                        device.outputs.iter_mut().find(|output| output.crtc == crtc)
                    {
                        if let Some(compositor) = output.compositor.as_mut() {
                            match compositor.frame_submitted() {
                                Ok(Some(frame_kind)) => {
                                    tracing::trace!(
                                        ?node,
                                        ?crtc,
                                        ?frame_kind,
                                        "Completed native DRM frame on vblank"
                                    );
                                    Some(frame_kind)
                                }
                                Ok(None) => {
                                    tracing::trace!(
                                        ?node,
                                        ?crtc,
                                        "VBlank received without a pending DRM frame"
                                    );
                                    None
                                }
                                Err(err) => {
                                    error!(
                                        ?node,
                                        ?crtc,
                                        ?err,
                                        "Failed to complete native DRM frame"
                                    );
                                    completion_error = true;
                                    None
                                }
                            }
                        } else {
                            completion_error = true;
                            None
                        }
                    } else {
                        completion_error = true;
                        None
                    }
                } else {
                    completion_error = true;
                    None
                };

                if let Some(frame_kind) = completed_frame {
                    if frame_kind == NativeFrameKind::LockBlank {
                        let completed_output = devices
                            .get(&node)
                            .and_then(|device| {
                                device.outputs.iter().find(|output| output.crtc == crtc)
                            })
                            .and_then(|native_output| native_output.output.clone());

                        if let Some(output) = completed_output {
                            use crate::handlers::session_lock::SessionLockPhase;

                            let phase = state.session_lock_controller.phase();
                            let was_blanking = phase == SessionLockPhase::Blanking;
                            let was_unlocking = phase == SessionLockPhase::Unlocking;

                            let all_outputs_blanked =
                                state.session_lock_controller.complete_blank_frame(&output);

                            if was_blanking && all_outputs_blanked {
                                if let Some(locker) = state.pending_session_locker.take() {
                                    if state.session_lock_controller.confirm_locked() {
                                        locker.lock();

                                        let redraw_scheduled = state
                                            .native_redraw_sender
                                            .as_ref()
                                            .is_some_and(|sender| sender.send(()).is_ok());

                                        if !redraw_scheduled {
                                            fail_lock_render_if_active(
                                                state,
                                                node,
                                                crtc,
                                                "Native DRM VBlank transition failed",
                                            );
                                            error!(
                                                "Session lock confirmed, but lock-surface redraw could not be scheduled"
                                            );
                                        }
                                    } else {
                                        drop(locker);
                                        fail_lock_render_if_active(
                                            state,
                                            node,
                                            crtc,
                                            "Native DRM VBlank transition failed",
                                        );
                                        error!(
                                            "All outputs blanked, but session-lock confirmation was rejected"
                                        );
                                    }
                                } else {
                                    fail_lock_render_if_active(
                                        state,
                                        node,
                                        crtc,
                                        "Native DRM VBlank transition failed",
                                    );
                                    error!(
                                        "All outputs blanked without a pending session-lock confirmation"
                                    );
                                }
                            }

                            if was_unlocking && all_outputs_blanked {
                                if state.session_lock_controller.finish_unlock() {
                                    if let Err(err) = state.restore_session_lock_input() {
                                        error!(
                                            ?err,
                                            "Failed to restore input after session unlock"
                                        );
                                        fail_lock_render_if_active(
                                            state,
                                            node,
                                            crtc,
                                            "Input restoration failed after session unlock",
                                        );
                                    } else if !state
                                        .session_lock_controller
                                        .complete_unlock_cleanup()
                                    {
                                        fail_lock_render_if_active(
                                            state,
                                            node,
                                            crtc,
                                            "Unlock cleanup rejected after input restoration",
                                        );
                                        error!("Session unlock cleanup was rejected");
                                    }
                                } else {
                                    fail_lock_render_if_active(
                                        state,
                                        node,
                                        crtc,
                                        "Unlock blank-frame barrier transition failed",
                                    );
                                    error!(
                                        "Unlock blank-frame barrier completed but unlock transition was rejected"
                                    );
                                }
                            }
                        } else if state.session_lock_controller.phase()
                            != crate::handlers::session_lock::SessionLockPhase::Unlocked
                        {
                            fail_lock_render_if_active(
                                state,
                                node,
                                crtc,
                                "Native DRM VBlank transition failed",
                            );
                            error!(
                                ?node,
                                ?crtc,
                                "Completed blank frame has no matching session-lock output"
                            );
                        }
                    }

                    render_native_scene(state, node, crtc, &mut devices);
                } else if completion_error
                    && state.session_lock_controller.phase()
                        != crate::handlers::session_lock::SessionLockPhase::Unlocked
                {
                    fail_lock_render_if_active(
                        state,
                        node,
                        crtc,
                        "Native DRM VBlank transition failed",
                    );
                }
            }
            DrmEvent::Error(err) => {
                error!(?node, ?err, "Native DRM event error");
                fail_lock_render_if_active(
                    state,
                    node,
                    None,
                    "Native DRM event failed during session lock",
                );
            }
        },
    ) {
        Ok(token) => token,
        Err(err) => {
            // Release dependent GPU resources before dropping the
            // underlying DRM/GBM device handles.
            drop(renderer);
            drop(egl_display);
            drop(outputs);
            drop(drm);
            drop(gbm);
            close_session_device(session, session_fd);
            return Err(Box::new(err));
        }
    };

    devices.insert(
        node,
        NativeDrmDevice {
            gamma_ramps,
            drm,
            _gbm: gbm,
            egl_display,
            renderer,
            wallpaper,
            outputs,
            session_fd,
            notifier_token,
        },
    );

    if let Some(device) = devices.get(&node) {
        apply_saved_gamma_ramps(device, *night_light_settings.borrow());
    }

    info!(?node, path = %path.display(), "Registered native DRM/GBM device");
    Ok(())
}

fn remove_drm_device(
    node: DrmNode,
    session: &Rc<RefCell<LibSeatSession>>,
    handle: &LoopHandle<'_, Vanta>,
    devices: &mut HashMap<DrmNode, NativeDrmDevice>,
) {
    let Some(device) = devices.remove(&node) else {
        return;
    };

    handle.remove(device.notifier_token);
    restore_gamma_ramps(&device);

    let NativeDrmDevice {
        drm,
        _gbm,
        egl_display,
        renderer,
        outputs,
        session_fd,
        notifier_token: _,
        ..
    } = device;

    // Destroy DRM compositors and surfaces before their renderer and devices.
    drop(outputs);
    drop(renderer);
    drop(egl_display);
    drop(drm);
    drop(_gbm);

    close_session_device(session, session_fd);
    info!(?node, "Removed native DRM/GBM device");
}

pub(crate) fn init_native(
    event_loop: &mut EventLoop<Vanta>,
    state: &mut Vanta,
) -> Result<NativeSession, Box<dyn Error>> {
    let (session, notifier) = LibSeatSession::new()?;
    let seat_name = session.seat();
    let session = Rc::new(RefCell::new(session));

    info!(seat = %seat_name, "Acquired native libseat session");

    // Route physical keyboard, pointer, and touch events through libinput.
    // The cloned session handle shares the existing libseat session.
    let mut libinput = smithay::reexports::input::Libinput::new_with_udev(
        LibinputSessionInterface::from(session.borrow().clone()),
    );
    libinput.udev_assign_seat(&seat_name).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::Other,
            "Failed to assign libinput to the active seat",
        )
    })?;

    event_loop.handle().insert_source(
        LibinputInputBackend::new(libinput),
        move |event, _, state: &mut Vanta| {
            state.process_input_event(event);
            if let Some(sender) = state.native_redraw_sender.as_ref() {
                let _ = sender.send(());
            }
        },
    )?;

    let udev_backend = UdevBackend::new(&seat_name)?;
    info!(seat = %seat_name, "Initialized native Udev backend");

    let devices: Rc<RefCell<HashMap<DrmNode, NativeDrmDevice>>> =
        Rc::new(RefCell::new(HashMap::new()));
    let night_light_settings = Rc::new(RefCell::new(night_light::Settings::load()));
    state.native_renderer_registry = Some(NativeRendererRegistry {
        devices: Rc::clone(&devices),
        active_node: Rc::new(RefCell::new(None)),
        night_light: Rc::clone(&night_light_settings),
    });
    let device_paths: Rc<RefCell<HashMap<DrmNode, PathBuf>>> =
        Rc::new(RefCell::new(HashMap::new()));

    let (redraw_sender, redraw_receiver) = channel::channel::<()>();
    state.native_redraw_sender = Some(redraw_sender);

    let devices_for_redraw = Rc::clone(&devices);
    event_loop
        .handle()
        .insert_source(redraw_receiver, move |event, _, state: &mut Vanta| {
            if let channel::Event::Msg(()) = event {
                let motion_active = state.advance_motion();
                if motion_active {
                    if let Some(sender) = state.native_redraw_sender.as_ref() {
                        let _ = sender.send(());
                    }
                }

                let mut devices = devices_for_redraw.borrow_mut();
                let targets: Vec<(DrmNode, crtc::Handle)> = devices
                    .iter()
                    .flat_map(|(node, device)| {
                        device
                            .outputs
                            .iter()
                            .map(move |output| (*node, output.crtc))
                    })
                    .collect();

                for (node, crtc) in targets {
                    render_native_scene(state, node, crtc, &mut devices);
                }
            }
        })?;

    let session_for_events = Rc::clone(&session);
    let devices_for_events = Rc::clone(&devices);
    let paths_for_events = Rc::clone(&device_paths);
    let native_output_global: Rc<RefCell<Vec<GlobalId>>> = Rc::new(RefCell::new(Vec::new()));
    let output_global_for_session = Rc::clone(&native_output_global);
    let output_global_for_udev = Rc::clone(&native_output_global);
    let night_light_settings_for_session = Rc::clone(&night_light_settings);
    let handle = event_loop.handle();

    event_loop
        .handle()
        .insert_source(
            notifier,
            move |event, &mut (), state: &mut Vanta| match event {
                SessionEvent::PauseSession => {
                    {
                        let mut devices = devices_for_events.borrow_mut();

                        for (node, device) in devices.iter_mut() {
                            // Restore hardware colour state before releasing the DRM session.
                            restore_gamma_ramps(device);
                            // Drop DRM surfaces/compositors before releasing EGL resources.
                            device.outputs.clear();
                            device.renderer.take();
                            device.egl_display.take();

                            if device.drm.is_active() {
                                device.drm.pause();
                                info!(?node, "Paused native DRM device");
                            }
                        }
                    }

                    sync_native_output(
                        state,
                        &mut devices_for_events.borrow_mut(),
                        &mut output_global_for_session.borrow_mut(),
                    );
                    warn!("Native libseat session paused");
                }
                SessionEvent::ActivateSession => {
                    {
                        let mut devices = devices_for_events.borrow_mut();

                        for (node, device) in devices.iter_mut() {
                            if !device.drm.is_active() {
                                match device.drm.activate(false) {
                                    Ok(()) => {
                                        info!(?node, "Reactivated native DRM device");

                                        match initialize_native_renderer(*node, &device._gbm) {
                                            Ok((display, renderer)) => {
                                                device.egl_display = Some(display);
                                                device.renderer = Some(renderer);
                                                refresh_device_outputs(
                                                    *node,
                                                    device,
                                                    *night_light_settings_for_session.borrow(),
                                                );
                                            }
                                            Err(err) => {
                                                device.renderer = None;
                                                device.egl_display = None;
                                                device.outputs.clear();
                                                error!(
                                                    ?node,
                                                    ?err,
                                                    "Failed to recreate native EGL/GLES renderer"
                                                );
                                            }
                                        }
                                    }
                                    Err(err) => {
                                        error!(
                                            ?node,
                                            ?err,
                                            "Failed to reactivate native DRM device"
                                        );
                                    }
                                }
                            }
                        }
                    }

                    // Devices added while the session was inactive have a path
                    // but no open DRM/GBM resources yet.
                    let pending_devices: Vec<(DrmNode, PathBuf)> = {
                        let paths = paths_for_events.borrow();
                        let devices = devices_for_events.borrow();

                        paths
                            .iter()
                            .filter(|(node, _)| !devices.contains_key(node))
                            .map(|(node, path)| (*node, path.clone()))
                            .collect()
                    };

                    {
                        let mut devices = devices_for_events.borrow_mut();

                        for (node, path) in pending_devices {
                            if let Err(err) = add_drm_device(
                                node,
                                &path,
                                &session_for_events,
                                &handle,
                                &devices_for_events,
                                &night_light_settings_for_session,
                                &mut devices,
                            ) {
                                warn!(
                                    ?node,
                                    path = %path.display(),
                                    ?err,
                                    "Failed to initialize deferred native DRM device"
                                );
                            }
                        }
                    }

                    sync_native_output(
                        state,
                        &mut devices_for_events.borrow_mut(),
                        &mut output_global_for_session.borrow_mut(),
                    );

                    info!("Native libseat session activated");
                }
            },
        )?;

    let session_for_udev = Rc::clone(&session);
    let devices_for_udev = Rc::clone(&devices);
    let paths_for_udev = Rc::clone(&device_paths);
    let device_event_loop = event_loop.handle();

    // Initialize DRM devices already present when Vanta starts.
    // UdevBackend only emits events for changes after its initial snapshot.
    let initial_devices: Vec<_> = udev_backend
        .device_list()
        .map(|(device_id, path)| (device_id, path.to_path_buf()))
        .collect();

    for (device_id, path) in initial_devices {
        match DrmNode::from_dev_id(device_id) {
            Ok(node) => {
                paths_for_udev.borrow_mut().insert(node, path.clone());

                if session_for_udev.borrow().is_active() {
                    let mut devices = devices_for_udev.borrow_mut();

                    if let Err(err) = add_drm_device(
                        node,
                        &path,
                        &session_for_udev,
                        &device_event_loop,
                        &devices_for_udev,
                        &night_light_settings,
                        &mut devices,
                    ) {
                        warn!(
                            ?node,
                            path = %path.display(),
                            ?err,
                            "Failed to initialize startup DRM device"
                        );
                    }
                } else {
                    info!(
                        ?node,
                        path = %path.display(),
                        "Deferred startup DRM device until session activation"
                    );
                }
            }
            Err(err) => {
                warn!(?device_id, ?err, "Startup device is not a usable DRM node");
            }
        }
    }

    sync_native_output(
        state,
        &mut devices_for_udev.borrow_mut(),
        &mut native_output_global.borrow_mut(),
    );

    event_loop.handle().insert_source(
        udev_backend,
        move |event, _, state: &mut Vanta| match event {
            UdevEvent::Added { device_id, path } => match DrmNode::from_dev_id(device_id) {
                Ok(node) => {
                    paths_for_udev.borrow_mut().insert(node, path.clone());

                    if session_for_udev.borrow().is_active() {
                        let mut devices = devices_for_udev.borrow_mut();

                        if let Err(err) = add_drm_device(
                            node,
                            &path,
                            &session_for_udev,
                            &device_event_loop,
                            &devices_for_udev,
                            &night_light_settings,
                            &mut devices,
                        ) {
                            warn!(
                                ?node,
                                path = %path.display(),
                                ?err,
                                "Failed to initialize native DRM device"
                            );
                        }
                    } else {
                        info!(
                            ?node,
                            path = %path.display(),
                            "Deferred native DRM device until session activation"
                        );
                    }

                    sync_native_output(
                        state,
                        &mut devices_for_udev.borrow_mut(),
                        &mut output_global_for_udev.borrow_mut(),
                    );
                }
                Err(err) => {
                    warn!(?device_id, ?err, "Udev device is not a usable DRM node");
                }
            },
            UdevEvent::Changed { device_id } => match DrmNode::from_dev_id(device_id) {
                Ok(node) => {
                    if !paths_for_udev.borrow().contains_key(&node) {
                        tracing::debug!(?node, "Change event for unregistered DRM device");
                        return;
                    }

                    {
                        let mut devices = devices_for_udev.borrow_mut();

                        if let Some(device) = devices.get_mut(&node) {
                            if device.drm.is_active() {
                                info!(?node, "Refreshing native DRM connector topology");
                                refresh_device_outputs(
                                    node,
                                    device,
                                    *night_light_settings.borrow(),
                                );
                            }
                        } else {
                            tracing::debug!(
                                ?node,
                                "DRM device is not open; skipping connector refresh"
                            );
                        }
                    }

                    sync_native_output(
                        state,
                        &mut devices_for_udev.borrow_mut(),
                        &mut output_global_for_udev.borrow_mut(),
                    );
                }
                Err(err) => {
                    warn!(?device_id, ?err, "Unable to identify changed DRM device");
                }
            },
            UdevEvent::Removed { device_id } => match DrmNode::from_dev_id(device_id) {
                Ok(node) => {
                    paths_for_udev.borrow_mut().remove(&node);
                    remove_drm_device(
                        node,
                        &session_for_udev,
                        &device_event_loop,
                        &mut devices_for_udev.borrow_mut(),
                    );
                    sync_native_output(
                        state,
                        &mut devices_for_udev.borrow_mut(),
                        &mut output_global_for_udev.borrow_mut(),
                    );
                }
                Err(err) => {
                    warn!(?device_id, ?err, "Unable to identify removed DRM device");
                }
            },
        },
    )?;

    Ok(NativeSession { _session: session })
}
