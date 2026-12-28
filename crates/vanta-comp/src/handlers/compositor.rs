use crate::{grabs::resize_grab, state::ClientState, Vanta};
use smithay::{
    backend::{allocator::dmabuf::Dmabuf, renderer::utils::on_commit_buffer_handler},
    desktop::layer_map_for_output,
    reexports::wayland_server::{
        protocol::{wl_buffer, wl_surface::WlSurface},
        Client, Resource,
    },
    wayland::{
        buffer::BufferHandler,
        compositor::{
            get_parent, is_sync_subsurface, CompositorClientState, CompositorHandler,
            CompositorState,
        },
        dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        shell::wlr_layer::{Layer, WlrLayerShellHandler},
        shm::{ShmHandler, ShmState},
    },
};

use super::xdg_shell;

impl CompositorHandler for Vanta {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor_state
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);

        let known_layer_surfaces: Vec<_> = self.shell_state().layer_surfaces().collect();

        let layer_surface = known_layer_surfaces
            .into_iter()
            .find(|layer| layer.wl_surface() == surface);

        if let Some(layer_surface) = layer_surface {
            layer_surface.send_pending_configure();

            let mut exclusive_focus = None;

            for output in self.space.outputs() {
                let mut map = layer_map_for_output(output);

                let layer = map
                    .layers()
                    .find(|layer| layer.layer_surface() == &layer_surface)
                    .cloned();

                if let Some(layer) = layer {
                    map.arrange();
                }

                // Prefer Overlay, then Top; select the topmost Exclusive surface.
                exclusive_focus = map
                    .layers_on(Layer::Overlay)
                    .rev()
                    .chain(map.layers_on(Layer::Top).rev())
                    .find(|candidate| {
                        candidate.cached_state().keyboard_interactivity
                            == smithay::wayland::shell::wlr_layer::KeyboardInteractivity::Exclusive
                    })
                    .map(|candidate| candidate.wl_surface().clone());

                if exclusive_focus.is_some() {
                    break;
                }
            }

            // Apply focus after the output iteration releases its immutable borrow.
            if let Some(target) = exclusive_focus.filter(|_| {
                self.session_lock_controller.phase()
                    == crate::handlers::session_lock::SessionLockPhase::Unlocked
            }) {
                let current = self
                    .seat
                    .get_keyboard()
                    .and_then(|keyboard| keyboard.current_focus());

                if current.as_ref() != Some(&target) {
                    if let Some(keyboard) = self.seat.get_keyboard() {
                        let mapped_windows: Vec<_> = self.space.elements().cloned().collect();

                        for window in mapped_windows {
                            window.set_activated(false);
                            if let Some(toplevel) = window.toplevel() {
                                toplevel.send_pending_configure();
                            }
                        }

                        keyboard.set_focus(
                            self,
                            Some(target),
                            smithay::utils::SERIAL_COUNTER.next_serial(),
                        );
                        eprintln!("vanta-comp: exclusive layer received keyboard focus");
                    }
                }
            }
        }
        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            // Resolve against the persistent window registry, not Space:
            // inactive workspace windows are unmapped from Space but must
            // continue processing commits for live overview previews.
            if let Some(window) = self
                .windows
                .values()
                .find(|w| w.toplevel().unwrap().wl_surface() == &root)
                .cloned()
            {
                window.on_commit();
            }
        };

        xdg_shell::handle_commit(&mut self.popups, &self.space, surface);
        resize_grab::handle_commit(&mut self.space, surface);

        let mut committed_root = surface.clone();
        while let Some(parent) = get_parent(&committed_root) {
            committed_root = parent;
        }

        let is_lock_surface = self
            .session_lock_surfaces
            .values()
            .any(|lock_surface| lock_surface.wl_surface() == &committed_root);

        let redraw_failed = self
            .native_redraw_sender
            .as_ref()
            .map(|sender| sender.send(()).is_err())
            .unwrap_or(true);

        if is_lock_surface && redraw_failed {
            self.fail_closed_session_lock();
            eprintln!(
                "vanta-comp: lock-surface redraw failed or unavailable; keeping session fail-closed"
            );
        }
    }
}

impl BufferHandler for Vanta {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl DmabufHandler for Vanta {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }

    fn dmabuf_imported(
        &mut self,
        _global: &DmabufGlobal,
        dmabuf: Dmabuf,
        notifier: ImportNotifier,
    ) {
        let imported = self
            .native_renderer_registry
            .as_ref()
            .is_some_and(|registry| registry.import_dmabuf(&dmabuf));

        if imported {
            let _ = notifier.successful::<Vanta>();
        } else {
            notifier.failed();
        }
    }
}

impl ShmHandler for Vanta {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}
