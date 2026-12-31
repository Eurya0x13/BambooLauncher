//! Android sends a preference snapshot at load or on edits, never per input event.
use crate::control_binding;

pub(crate) const DEADZONE: (i32, i32) = (0, 50);
pub(crate) const SPEED: (i32, i32) = (20, 300);

/// One bit per valid preference, ordered as GameInputKeys.Settings. The host owns
/// the Android physical keys and defaults, which are also used by the rendering probe.
pub(crate) fn valid_slots(values: &[i32]) -> u64 {
    if !(2..=64).contains(&values.len()) {
        return 0;
    }
    let bindings = control_binding::keys();
    let mut valid = 0;
    for (i, value) in values.iter().enumerate() {
        let allowed = match i {
            0 => (DEADZONE.0..=DEADZONE.1).contains(value),
            1 => (SPEED.0..=SPEED.1).contains(value),
            _ => bindings.iter().any(|(id, _, _)| id == value),
        };
        if allowed {
            valid |= 1 << i;
        }
    }
    valid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_unsupported_codes_and_independent_bad_preferences() {
        assert_eq!(
            valid_slots(&[51, 20, -3, -4, 0, 342, 300, 65, i32::MAX]),
            0b1000_0110
        );
        assert_eq!(valid_slots(&[0, -1, 32, 256, 340]), 0b11101);
        assert_eq!(valid_slots(&[18]), 0);
        assert_eq!(valid_slots(&[32; 65]), 0);
    }

    #[test]
    fn allow_catalog_bindings_at_the_range_boundaries() {
        let mut values = vec![50, 300];
        values.extend(control_binding::keys().map(|item| item.0));
        assert_eq!(valid_slots(&values), (1 << values.len()) - 1);
    }
}
