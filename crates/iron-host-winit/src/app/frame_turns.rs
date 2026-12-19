//! The windows that wait for the display to take their next frame (see
//! `renderer/frame_turn.rs`), served by the event loop.
use super::renderer::TurnState;
use super::scene::request_redraw;
use super::*;

/// What the event loop has to wait for.
#[derive(Debug, Default)]
pub(super) struct TurnWait {
    pub(super) signals: Vec<isize>,
    pub(super) deadline: Option<crate::HostInstant>,
}

impl WinitApp {
    /// The wait of the loop ended with a signal: the turn of its window came.
    pub(super) fn note_frame_signal(&mut self, signal: isize) {
        let others = self.secondary_windows.values_mut().map(|s| &mut s.surface);
        for surface in std::iter::once(&mut self.surface).chain(others) {
            if surface.frame_signal() == Some(signal) {
                surface.note_turn();
            }
        }
    }

    /// Whether the window may draw now. If not, its frame comes when the
    /// display takes it. Inside a loop of the system (a window being moved or
    /// resized, an open menu) nothing would bring it back, so the frame waits
    /// by itself, as it does where there is no signal.
    pub(super) fn frame_turn(&mut self, event_loop: &ActiveEventLoop, id: WindowId) -> bool {
        let now = crate::HostInstant::now();
        let surface = match self.secondary_windows.get_mut(&id) {
            Some(sec) => &mut sec.surface,
            None => &mut self.surface,
        };
        surface.ask_turn(now) || event_loop.in_modal_loop()
    }

    /// A frame of `id` waits for the display.
    pub(super) fn turn_waiting(&self, id: WindowId) -> bool {
        match self.secondary_windows.get(&id) {
            Some(sec) => sec.surface.waits_turn(),
            None => self.main_window_id == Some(id) && self.surface.waits_turn(),
        }
    }

    /// Asks again for the frames whose turn came and returns what the others
    /// wait for. Runs after the host step, so that the frame shows its tick.
    pub(super) fn service_frame_turns(&mut self, now: crate::HostInstant) -> TurnWait {
        let mut wait = TurnWait::default();
        if let Some(window) = &self.window {
            let active = self.lifecycle.is_active();
            let (surface, gate) = (&mut self.surface, &mut self.acquire_gate);
            serve(surface, gate, active, now, &mut wait, || {
                request_redraw(window, &self.diagnostics);
            });
        }
        for sec in self.secondary_windows.values_mut() {
            let active = sec.lifecycle.is_active();
            let (surface, gate) = (&mut sec.surface, &mut sec.acquire_gate);
            serve(surface, gate, active, now, &mut wait, || {
                request_redraw(&sec.window, &self.diagnostics);
            });
        }
        wait
    }
}

fn serve(
    surface: &mut super::renderer::WindowSurface,
    gate: &mut super::acquire_gate::AcquireGate,
    active: bool,
    now: crate::HostInstant,
    wait: &mut TurnWait,
    redraw: impl FnOnce(),
) {
    // A hidden window is drawn again when it is shown.
    if !active || !surface.is_open() {
        surface.forget_turn();
        return;
    }
    match surface.look_turn(now) {
        TurnState::Idle => {}
        TurnState::Came => redraw(),
        TurnState::Waiting { signal, until } => {
            wait.signals.push(signal);
            wait.deadline = super::acquire_gate::earliest(wait.deadline, Some(until));
        }
        TurnState::Resting(until) => {
            wait.deadline = super::acquire_gate::earliest(wait.deadline, Some(until));
        }
        // Tried again after the gate's backoff.
        TurnState::Late => gate.note(super::acquire_gate::AcquireOutcome::Failed, now),
    }
}
