//! Touch pointer emulation and two-contact pinch. Does not invent touchpad support.
use crate::js::events::{DomEvent, DomEventKind, GesturePhase};
use std::collections::BTreeMap;
#[derive(Debug, Default)]
/// Routes touch pointer contacts into pointer events and a two-contact pinch.
pub struct TouchGestureRouter {
    contacts: BTreeMap<u64, [f32; 2]>,
    primary: Option<u64>,
    pair: Option<(u64, u64, f32)>,
    suppress: bool,
}
impl TouchGestureRouter {
    /// Returns true while a contact or pinch is in progress.
    pub fn is_active(&self) -> bool {
        !self.contacts.is_empty()
    }
    /// Drops all tracked contacts and the pinch state.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    /// Cancels the active gesture and returns the cancellation events to dispatch.
    pub fn cancel(&mut self) -> Vec<DomEvent> {
        let mut events = vec![];
        if let Some((a, b, _)) = self.pair {
            if let Some((x, y, _)) = self.geometry(a, b) {
                events.push(pinch(1.0, x, y, GesturePhase::Cancelled));
            }
        }
        if self.primary.is_some() {
            events.push(DomEvent::pointer_cancel());
        }
        self.clear();
        events
    }
    fn geometry(&self, a: u64, b: u64) -> Option<(f32, f32, f32)> {
        let a = self.contacts.get(&a)?;
        let b = self.contacts.get(&b)?;
        Some((
            ((a[0] as f64 + b[0] as f64) * 0.5) as f32,
            ((a[1] as f64 + b[1] as f64) * 0.5) as f32,
            ((a[0] as f64 - b[0] as f64)
                .hypot(a[1] as f64 - b[1] as f64)
                .min(f32::MAX as f64)) as f32,
        ))
    }
    /// At most 32 contacts are retained; extra contacts never synthesize clicks.
    /// Ending a pinch suppresses pointer emulation until all tracked fingers lift.
    pub fn touch(&mut self, id: u64, phase: GesturePhase, x: f32, y: f32) -> Vec<DomEvent> {
        if !x.is_finite() || !y.is_finite() {
            if matches!(phase, GesturePhase::Ended | GesturePhase::Cancelled) {
                if let Some([x, y]) = self.contacts.get(&id).copied() {
                    return self.touch(id, GesturePhase::Cancelled, x, y);
                }
            }
            return vec![];
        }
        let mut events = vec![];
        match phase {
            GesturePhase::Started => {
                if self.contacts.contains_key(&id) || self.contacts.len() >= 32 {
                    return events;
                }
                self.contacts.insert(id, [x, y]);
                if self.suppress {
                    return events;
                }
                if self.contacts.len() == 1 {
                    self.primary = Some(id);
                    events.push(DomEvent::pointer_down(x, y, 0));
                } else if self.contacts.len() == 2 {
                    events.push(DomEvent::pointer_cancel());
                    self.primary = None;
                    let mut keys = self.contacts.keys();
                    if let (Some(a), Some(b)) = (keys.next().copied(), keys.next().copied()) {
                        if let Some((cx, cy, distance)) = self.geometry(a, b) {
                            self.pair = Some((a, b, distance));
                            events.push(pinch(1.0, cx, cy, phase));
                        }
                    }
                }
            }
            GesturePhase::Moved => {
                let Some(contact) = self.contacts.get_mut(&id) else {
                    return events;
                };
                *contact = [x, y];
                if let Some((a, b, previous)) = self.pair {
                    if id == a || id == b {
                        if let Some((cx, cy, distance)) = self.geometry(a, b) {
                            let ratio = if previous > 0.001 && distance > 0.001 {
                                (distance / previous).clamp(0.05, 20.0)
                            } else {
                                1.0
                            };
                            self.pair = Some((a, b, distance));
                            events.push(pinch(ratio, cx, cy, phase));
                        }
                    }
                } else if self.primary == Some(id) && !self.suppress {
                    events.push(DomEvent::pointer_move(x, y));
                }
            }
            GesturePhase::Ended | GesturePhase::Cancelled => {
                if !self.contacts.contains_key(&id) {
                    return events;
                }
                if let Some((a, b, _)) = self.pair {
                    if id == a || id == b {
                        if let Some((cx, cy, _)) = self.geometry(a, b) {
                            events.push(pinch(1.0, cx, cy, phase));
                        }
                        self.pair = None;
                        self.suppress = true;
                    }
                } else if self.primary == Some(id) && !self.suppress {
                    events.push(if phase == GesturePhase::Cancelled {
                        DomEvent::pointer_cancel()
                    } else {
                        DomEvent::pointer_up(x, y, 0)
                    });
                    self.primary = None;
                }
                self.contacts.remove(&id);
                if self.contacts.is_empty() {
                    self.clear();
                }
            }
        }
        events
    }
}
fn pinch(scale: f32, x: f32, y: f32, phase: GesturePhase) -> DomEvent {
    DomEvent::new(DomEventKind::Pinch { scale, x, y, phase })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn second_finger_cancels_click_and_ending_never_synthesizes_pointer_up() {
        let mut r = TouchGestureRouter::default();
        assert_eq!(r.touch(1, GesturePhase::Started, 10.0, 10.0).len(), 1);
        let e = r.touch(2, GesturePhase::Started, 30.0, 10.0);
        assert_eq!(e[0].kind, DomEventKind::PointerCancel);
        assert!(
            matches!(r.touch(2,GesturePhase::Moved,50.0,10.0)[0].kind,DomEventKind::Pinch {scale,..} if scale==2.0)
        );
        assert_eq!(r.touch(2, GesturePhase::Ended, 50.0, 10.0).len(), 1);
        assert!(r.touch(1, GesturePhase::Moved, 15.0, 10.0).is_empty());
        assert!(r.touch(1, GesturePhase::Ended, 15.0, 10.0).is_empty());
        assert!(!r.is_active());
    }
    #[test]
    fn cancellation_invalid_positions_and_extra_contacts_are_bounded() {
        let mut r = TouchGestureRouter::default();
        assert!(r.touch(0, GesturePhase::Started, f32::NAN, 0.0).is_empty());
        for id in 0..100 {
            r.touch(id, GesturePhase::Started, id as f32, 0.0);
        }
        assert_eq!(r.contacts.len(), 32);
        assert!(r.cancel().iter().any(|e| matches!(
            e.kind,
            DomEventKind::Pinch {
                phase: GesturePhase::Cancelled,
                ..
            }
        )));
        assert!(!r.is_active());
        assert!(r.touch(2, GesturePhase::Moved, 1.0, 0.0).is_empty());
    }
}
