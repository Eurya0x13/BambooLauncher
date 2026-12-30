//! GPUI only reports drag completion to its owner. Passive button feedback also
//! needs the actual end of a finger contact, including Android ACTION_CANCEL.
use gpui_kit::{PinchEvent, Pixels, Point, TouchEvent, TouchId, TouchPhase};

#[derive(Default)]
struct Contacts {
    primary: Option<(TouchId, Point<Pixels>)>,
    secondary: Option<(TouchId, Point<Pixels>)>,
    #[cfg(target_os = "android")]
    waiting: Vec<async_channel::Sender<(std::time::Instant, TouchPhase)>>,
}

impl Contacts {
    fn pair(&self) -> Option<(Point<Pixels>, f32)> {
        let (_, a) = self.primary?;
        let (_, b) = self.secondary?;
        let distance = f32::from(a.x - b.x).hypot(f32::from(a.y - b.y));

        Some(((a + b) * 0.5, distance.max(4.)))
    }

    // Only a clean primary up is a release. The second finger takes over for
    // pinch, so a passive list highlight must retire as a cancellation.
    fn contact_end(&self, event: &TouchEvent) -> Option<TouchPhase> {
        let (id, _) = self.primary?;
        match event.phase {
            TouchPhase::Started if event.id != id && self.secondary.is_none() => {
                Some(TouchPhase::Cancelled)
            }
            TouchPhase::Ended | TouchPhase::Cancelled if event.id == id => Some(event.phase),
            _ => None,
        }
    }

    fn input(&mut self, event: &TouchEvent) -> Option<PinchEvent> {
        let before = self.pair();
        let contact = (event.id, event.position);
        let primary = self.primary.is_some_and(|(id, _)| id == event.id);
        let secondary = self.secondary.is_some_and(|(id, _)| id == event.id);

        #[cfg(target_os = "android")]
        if let Some(phase) = self.contact_end(event) {
            let end = (std::time::Instant::now(), phase);
            for listener in self.waiting.drain(..) {
                let _ = listener.try_send(end);
            }
        }

        match event.phase {
            TouchPhase::Started if self.primary.is_none() => {
                self.primary = Some(contact);
                return None;
            }
            TouchPhase::Started if self.secondary.is_none() && !primary => {
                self.secondary = Some(contact);
            }
            TouchPhase::Moved if primary => self.primary = Some(contact),
            TouchPhase::Moved if secondary => self.secondary = Some(contact),
            TouchPhase::Ended | TouchPhase::Cancelled if primary => {
                self.primary = self.secondary.take();
            }
            TouchPhase::Ended | TouchPhase::Cancelled if secondary => {
                self.secondary = None;
            }
            _ => return None,
        }

        let (position, delta) = match (before, self.pair()) {
            (Some((_, old)), Some((center, new))) => (center, (new / old - 1.).clamp(-0.5, 1.)),
            (Some((center, _)), None) | (None, Some((center, _))) => (center, 0.),
            _ => return None,
        };

        Some(PinchEvent {
            position,
            delta,
            modifiers: Default::default(),
            phase: event.phase,
        })
    }
}

#[cfg(target_os = "android")]
thread_local! {
    static CONTACTS: std::cell::RefCell<Contacts> = Default::default();
}

#[cfg(target_os = "android")]
pub fn observe_touch(event: &TouchEvent) -> Option<PinchEvent> {
    CONTACTS.with_borrow_mut(|contacts| contacts.input(event))
}

#[cfg(target_os = "android")]
pub(crate) fn until_up() -> Option<async_channel::Receiver<(std::time::Instant, TouchPhase)>> {
    CONTACTS.with_borrow_mut(|contacts| {
        if contacts.primary.is_none() || contacts.secondary.is_some() {
            return None;
        }

        let (tx, rx) = async_channel::bounded(1);
        contacts.waiting.push(tx);
        Some(rx)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px};

    fn finger(id: u64, x: f32, phase: TouchPhase) -> TouchEvent {
        TouchEvent {
            id: TouchId(id),
            phase,
            position: point(px(x), px(25.)),
            predicted_position: None,
            force: None,
        }
    }

    #[test]
    fn passive_feedback_distinguishes_release_cancel_and_pinch_takeover() {
        use TouchPhase::*;
        let mut state = Contacts::default();
        state.input(&finger(1, 20., Started));
        assert_eq!(state.contact_end(&finger(1, 20., Moved)), None);
        assert_eq!(state.contact_end(&finger(1, 20., Ended)), Some(Ended));
        assert_eq!(
            state.contact_end(&finger(1, 20., Cancelled)),
            Some(Cancelled)
        );
        assert_eq!(state.contact_end(&finger(2, 70., Started)), Some(Cancelled));
        assert_eq!(state.contact_end(&finger(2, 70., Ended)), None);
    }

    #[test]
    fn pinch_tracks_two_contacts_and_ends_exactly_once() {
        use TouchPhase::*;
        let mut state = Contacts::default();
        assert!(state.input(&finger(1, 20., Started)).is_none());
        assert!(state.input(&finger(1, 30., Moved)).is_none());
        let start = state.input(&finger(2, 70., Started)).unwrap();
        assert_eq!(start.position.x, px(50.));
        assert_eq!(start.delta, 0.);
        assert!(state.input(&finger(3, 85., Started)).is_none());
        assert!(state.input(&finger(3, 85., Ended)).is_none());
        let moved = state.input(&finger(2, 90., Moved)).unwrap();
        assert_eq!(moved.delta, 0.5);
        assert_eq!(moved.position.x, px(60.));
        let cancel = state.input(&finger(1, 30., Cancelled)).unwrap();
        assert_eq!(cancel.phase, Cancelled);
        assert!(state.input(&finger(2, 90., Ended)).is_none());
        assert!(state.primary.is_none());
    }
}
