use std::collections::HashSet;

use smithay::output::Output;

/// Lifecycle for secure session locking.
/// Lock requests remain rejected until rendering and input inhibition are ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum SessionLockPhase {
    #[default]
    Unlocked,
    Blanking,
    Blanked,
    Locked,
    Unlocking,
    FailedClosed,
}

#[derive(Default)]
#[allow(dead_code)]
pub(crate) struct SessionLockController {
    phase: SessionLockPhase,
    outputs: HashSet<Output>,
    blanked_outputs: HashSet<Output>,
    pending_blank_outputs: HashSet<Output>,
}

#[allow(dead_code)]
impl SessionLockController {
    pub(crate) fn phase(&self) -> SessionLockPhase {
        self.phase
    }

    pub(crate) fn tracks_output(&self, output: &Output) -> bool {
        self.outputs.contains(output)
    }

    pub(crate) fn begin_blanking(&mut self, outputs: impl IntoIterator<Item = Output>) -> bool {
        if self.phase != SessionLockPhase::Unlocked {
            return false;
        }

        self.outputs = outputs.into_iter().collect();
        self.blanked_outputs.clear();
        self.pending_blank_outputs.clear();

        if self.outputs.is_empty() {
            self.phase = SessionLockPhase::FailedClosed;
            return false;
        }

        self.phase = SessionLockPhase::Blanking;
        true
    }

    pub(crate) fn add_output(&mut self, output: Output) -> bool {
        if !matches!(
            self.phase,
            SessionLockPhase::Blanking | SessionLockPhase::Blanked
        ) {
            return false;
        }

        if self.outputs.insert(output) {
            self.phase = SessionLockPhase::Blanking;
            true
        } else {
            false
        }
    }

    pub(crate) fn remove_output(&mut self, output: &Output) {
        self.outputs.remove(output);
        self.blanked_outputs.remove(output);
        self.pending_blank_outputs.remove(output);

        if self.phase == SessionLockPhase::Blanking && self.blanked_outputs == self.outputs {
            self.phase = if self.outputs.is_empty() {
                SessionLockPhase::FailedClosed
            } else {
                SessionLockPhase::Blanked
            };
        }
    }

    pub(crate) fn reconcile_outputs(&mut self, outputs: impl IntoIterator<Item = Output>) {
        let current: HashSet<Output> = outputs.into_iter().collect();

        match self.phase {
            SessionLockPhase::Unlocked | SessionLockPhase::FailedClosed => {}
            SessionLockPhase::Blanking | SessionLockPhase::Blanked => {
                if current.is_empty() {
                    self.fail_closed();
                    return;
                }

                self.blanked_outputs
                    .retain(|output| current.contains(output));
                self.pending_blank_outputs
                    .retain(|output| current.contains(output));
                self.outputs = current;

                self.phase = if self.blanked_outputs == self.outputs {
                    SessionLockPhase::Blanked
                } else {
                    SessionLockPhase::Blanking
                };
            }
            SessionLockPhase::Locked | SessionLockPhase::Unlocking => {
                if current != self.outputs {
                    self.fail_closed();
                }
            }
        }
    }

    /// Whether this output needs its first blank frame queued.
    pub(crate) fn needs_blank_frame(&self, output: &Output) -> bool {
        matches!(
            self.phase,
            SessionLockPhase::Blanking | SessionLockPhase::Unlocking
        ) && self.outputs.contains(output)
            && !self.blanked_outputs.contains(output)
            && !self.pending_blank_outputs.contains(output)
    }

    /// Record that an opaque blank frame was successfully queued for an output.
    pub(crate) fn queue_blank_frame(&mut self, output: &Output) -> bool {
        if !matches!(
            self.phase,
            SessionLockPhase::Blanking | SessionLockPhase::Unlocking
        ) || !self.outputs.contains(output)
        {
            return false;
        }

        self.pending_blank_outputs.insert(output.clone())
    }

    /// Acknowledge a queued blank frame only after its DRM completion event.
    pub(crate) fn complete_blank_frame(&mut self, output: &Output) -> bool {
        if !matches!(
            self.phase,
            SessionLockPhase::Blanking | SessionLockPhase::Unlocking
        ) || !self.pending_blank_outputs.remove(output)
        {
            return false;
        }

        self.blanked_outputs.insert(output.clone());

        if self.blanked_outputs == self.outputs {
            if self.phase == SessionLockPhase::Blanking {
                self.phase = SessionLockPhase::Blanked;
            }
            return true;
        }

        false
    }

    pub(crate) fn confirm_locked(&mut self) -> bool {
        if self.phase != SessionLockPhase::Blanked {
            return false;
        }

        self.phase = SessionLockPhase::Locked;
        true
    }

    pub(crate) fn begin_unlock(&mut self) -> bool {
        if self.phase != SessionLockPhase::Locked {
            return false;
        }

        // Require a fresh completed black frame from every output.
        self.blanked_outputs.clear();
        self.pending_blank_outputs.clear();
        self.phase = SessionLockPhase::Unlocking;
        true
    }

    pub(crate) fn finish_unlock(&mut self) -> bool {
        if self.phase != SessionLockPhase::Unlocking
            || self.outputs.is_empty()
            || self.blanked_outputs != self.outputs
            || !self.pending_blank_outputs.is_empty()
        {
            return false;
        }

        self.outputs.clear();
        self.blanked_outputs.clear();
        self.phase = SessionLockPhase::Unlocked;
        true
    }

    pub(crate) fn fail_closed(&mut self) {
        self.phase = SessionLockPhase::FailedClosed;
    }
}

use crate::Vanta;
use smithay::{
    backend::input::InputTime,
    input::{
        keyboard::KeyboardSource,
        pointer::{Focus, GrabStartData},
    },
    reexports::wayland_server::{protocol::wl_output::WlOutput, Resource},
    utils::SERIAL_COUNTER,
    wayland::session_lock::{
        LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker,
    },
};

use smithay::{
    input::pointer::{
        AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent,
        GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent,
        GestureSwipeEndEvent, GestureSwipeUpdateEvent, GrabStartData as PointerGrabStartData,
        MotionEvent, PointerGrab, PointerInnerHandle, RelativeMotionEvent,
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
};

/// Absorbs pointer input while a secure session lock is active.
/// It deliberately forwards no pointer or gesture events to clients.
pub(crate) struct LockPointerGrab {
    start_data: PointerGrabStartData<Vanta>,
}

impl LockPointerGrab {
    pub(crate) fn new(start_data: PointerGrabStartData<Vanta>) -> Self {
        Self { start_data }
    }
}

impl PointerGrab<Vanta> for LockPointerGrab {
    fn motion(
        &mut self,
        _data: &mut Vanta,
        _handle: &mut PointerInnerHandle<'_, Vanta>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        _event: &MotionEvent,
    ) {
    }

    fn relative_motion(
        &mut self,
        _data: &mut Vanta,
        _handle: &mut PointerInnerHandle<'_, Vanta>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        _event: &RelativeMotionEvent,
    ) {
    }

    fn button(
        &mut self,
        _data: &mut Vanta,
        _handle: &mut PointerInnerHandle<'_, Vanta>,
        _event: &ButtonEvent,
    ) {
    }

    fn axis(
        &mut self,
        _data: &mut Vanta,
        _handle: &mut PointerInnerHandle<'_, Vanta>,
        _details: AxisFrame,
    ) {
    }

    fn frame(&mut self, _data: &mut Vanta, _handle: &mut PointerInnerHandle<'_, Vanta>) {}

    fn gesture_swipe_begin(
        &mut self,
        _data: &mut Vanta,
        _handle: &mut PointerInnerHandle<'_, Vanta>,
        _event: &GestureSwipeBeginEvent,
    ) {
    }

    fn gesture_swipe_update(
        &mut self,
        _data: &mut Vanta,
        _handle: &mut PointerInnerHandle<'_, Vanta>,
        _event: &GestureSwipeUpdateEvent,
    ) {
    }

    fn gesture_swipe_end(
        &mut self,
        _data: &mut Vanta,
        _handle: &mut PointerInnerHandle<'_, Vanta>,
        _event: &GestureSwipeEndEvent,
    ) {
    }

    fn gesture_pinch_begin(
        &mut self,
        _data: &mut Vanta,
        _handle: &mut PointerInnerHandle<'_, Vanta>,
        _event: &GesturePinchBeginEvent,
    ) {
    }

    fn gesture_pinch_update(
        &mut self,
        _data: &mut Vanta,
        _handle: &mut PointerInnerHandle<'_, Vanta>,
        _event: &GesturePinchUpdateEvent,
    ) {
    }

    fn gesture_pinch_end(
        &mut self,
        _data: &mut Vanta,
        _handle: &mut PointerInnerHandle<'_, Vanta>,
        _event: &GesturePinchEndEvent,
    ) {
    }

    fn gesture_hold_begin(
        &mut self,
        _data: &mut Vanta,
        _handle: &mut PointerInnerHandle<'_, Vanta>,
        _event: &GestureHoldBeginEvent,
    ) {
    }

    fn gesture_hold_end(
        &mut self,
        _data: &mut Vanta,
        _handle: &mut PointerInnerHandle<'_, Vanta>,
        _event: &GestureHoldEndEvent,
    ) {
    }

    fn start_data(&self) -> &PointerGrabStartData<Vanta> {
        &self.start_data
    }

    fn unset(&mut self, _data: &mut Vanta) {}
}

impl Vanta {
    /// Remove ordinary client input paths before a lock transition begins.
    /// The lock protocol remains unavailable until secure surface rendering
    /// and presentation confirmation are implemented.
    pub(crate) fn inhibit_session_lock_input(&mut self) {
        // Preserve only a live, mapped application window. Layer surfaces
        // and stale/unmapped windows are deliberately not restoration targets.
        let focused_surface = self
            .seat
            .get_keyboard()
            .and_then(|keyboard| keyboard.current_focus());

        self.session_lock_restore_window = focused_surface.as_ref().and_then(|surface| {
            self.windows.iter().find_map(|(&id, window)| {
                let toplevel = window.toplevel()?;
                (toplevel.alive()
                    && toplevel.wl_surface() == surface
                    && self.space.elements().any(|mapped| mapped == window))
                .then_some(id)
            })
        });

        let serial = SERIAL_COUNTER.next_serial();

        if let Some(keyboard) = self.seat.get_keyboard() {
            // Release held physical keys to the old focus before clearing it.
            keyboard.release_source(self, KeyboardSource::MAIN);
            keyboard.unset_grab(self);
            keyboard.set_focus(self, None, serial);
        }

        if let Some(pointer) = self.seat.get_pointer() {
            let start_data = GrabStartData {
                focus: None,
                button: 0,
                location: pointer.current_location(),
            };

            // Replacing the current grab invokes its unset cleanup.
            pointer.set_grab(self, LockPointerGrab::new(start_data), serial, Focus::Clear);
        }

        self.touch_gesture = None;
        self.app_touch_slots.clear();
        self.overview_open = false;
        self.hot_corner_hint_visible = false;
    }

    /// Restore ordinary pointer and application focus after the unlock
    /// presentation barrier has completed and the controller is Unlocked.
    pub(crate) fn restore_session_lock_input(&mut self) -> Result<(), String> {
        if self.session_lock_controller.phase() != SessionLockPhase::Unlocked {
            return Err("Cannot restore input before the session is unlocked".to_string());
        }

        let serial = SERIAL_COUNTER.next_serial();

        if let Some(pointer) = self.seat.get_pointer() {
            pointer.unset_grab(self, serial, InputTime::now());

            let location = pointer.current_location();
            let focus = self.surface_under(location);

            pointer.motion(
                self,
                focus,
                &MotionEvent {
                    location,
                    serial,
                    time: InputTime::now(),
                },
            );
            pointer.frame(self);
        }

        if let Some(window_id) = self.session_lock_restore_window.take() {
            self.focus_window_with_serial(window_id, serial)?;
        }

        Ok(())
    }
}

impl SessionLockHandler for Vanta {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.session_lock_state
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        use crate::handlers::session_lock::SessionLockPhase;

        if self.pending_session_locker.is_some()
            || self.session_lock_controller.phase() != SessionLockPhase::Unlocked
        {
            drop(confirmation);
            return;
        }

        let outputs: Vec<Output> = self.space.outputs().cloned().collect();

        let native_ready = self
            .native_renderer_registry
            .as_ref()
            .is_some_and(|registry| registry.supports_session_lock(&outputs));

        if !native_ready || self.native_redraw_sender.is_none() {
            drop(confirmation);
            return;
        }

        if !self.session_lock_controller.begin_blanking(outputs) {
            drop(confirmation);
            return;
        }

        self.session_lock_resource_id = Some(confirmation.ext_session_lock().id());

        self.inhibit_session_lock_input();
        self.pending_session_locker = Some(confirmation);

        let redraw_result = self
            .native_redraw_sender
            .as_ref()
            .map(|sender| sender.send(()));

        if !matches!(redraw_result, Some(Ok(()))) {
            self.session_lock_controller.fail_closed();
            self.pending_session_locker.take();
            self.session_lock_resource_id = None;
            self.session_lock_surfaces.clear();
            tracing::error!("Failed to schedule native blank frames for session lock");
        }
    }

    fn unlock(&mut self) {}

    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        // Only surfaces belonging to the selected lock request may be
        // associated with compositor outputs.
        let selected_lock =
            self.session_lock_resource_id.as_ref() == Some(&surface.ext_session_lock().id());
        if !selected_lock {
            drop((surface, output));
            return;
        }

        let Some(output_model) = Output::from_resource(&output) else {
            self.session_lock_controller.fail_closed();
            drop(surface);
            return;
        };

        if !output_model.owns(&output) || !self.session_lock_controller.tracks_output(&output_model)
        {
            self.session_lock_controller.fail_closed();
            drop(surface);
            return;
        }

        let Some(geometry) = self.space.output_geometry(&output_model) else {
            self.session_lock_controller.fail_closed();
            drop(surface);
            return;
        };

        let (Ok(width), Ok(height)) = (
            u32::try_from(geometry.size.w),
            u32::try_from(geometry.size.h),
        ) else {
            self.session_lock_controller.fail_closed();
            drop(surface);
            return;
        };

        if width == 0 || height == 0 || !surface.alive() {
            self.session_lock_controller.fail_closed();
            drop(surface);
            return;
        }

        if self.session_lock_surfaces.contains_key(&output_model) {
            self.session_lock_controller.fail_closed();
            drop(surface);
            return;
        }

        // Smithay sends the initial configure after this callback returns.
        surface.with_pending_state(|pending| {
            pending.size = Some((width, height).into());
        });
        self.session_lock_surfaces.insert(output_model, surface);
    }
}
