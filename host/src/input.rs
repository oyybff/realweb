//! Pure state machine for the mouse half of the native input bridge.
//!
//! Keeps the last button mask and filters the single-click->double-pulse artefact seen
//! through VODKA's input layer (one physical click arriving as 0->1->0->1->0 on back to
//! back frames). All state lives here, so the Host only executes the returned transitions.

/// Two presses at the same position within this window are treated as one click.
pub const DEBOUNCE_MS: i64 = 60;
/// Normalized cursor movement tolerated for a repeat to count as the same position.
pub const POSITION_EPSILON: f64 = 0.004;
const NEVER_PRESSED: i64 = -1_000_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    pub const ALL: [Button; 3] = [Button::Left, Button::Right, Button::Middle];
    pub const MASK: u32 = 1 | 2 | 4;

    pub fn bit(self) -> u32 {
        match self {
            Button::Left => 1,
            Button::Right => 2,
            Button::Middle => 4,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Button::Left => "left",
            Button::Right => "right",
            Button::Middle => "middle",
        }
    }

    fn index(self) -> usize {
        match self {
            Button::Left => 0,
            Button::Right => 1,
            Button::Middle => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transition {
    pub button: Button,
    pub down: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SuppressedPress {
    pub button: Button,
    /// Time since the previous accepted press at this position.
    pub waited_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub prior_buttons: u32,
    /// Mask after filtering duplicate pulses.
    pub effective_buttons: u32,
    pub transitions: Vec<Transition>,
    pub suppressed: Vec<SuppressedPress>,
}

#[derive(Debug)]
pub struct MouseState {
    buttons: u32,
    last_down_ms: [i64; 3],
    last_down_nx: [f64; 3],
    last_down_ny: [f64; 3],
    last_nx: f64,
    last_ny: f64,
}

impl Default for MouseState {
    fn default() -> Self {
        Self::new()
    }
}

impl MouseState {
    pub fn new() -> Self {
        Self {
            buttons: 0,
            last_down_ms: [NEVER_PRESSED; 3],
            last_down_nx: [-1.0; 3],
            last_down_ny: [-1.0; 3],
            last_nx: 0.5,
            last_ny: 0.5,
        }
    }

    pub fn buttons(&self) -> u32 {
        self.buttons
    }

    /// Last cursor position in normalized coordinates (0..=1).
    pub fn last_position(&self) -> (f64, f64) {
        (self.last_nx, self.last_ny)
    }

    /// The cursor left the game view (or native mode turned off): release everything.
    pub fn leave(&mut self) -> Update {
        let prior = self.buttons;
        let mut transitions = Vec::new();
        for button in Button::ALL {
            if prior & button.bit() != 0 {
                transitions.push(Transition { button, down: false });
            }
        }
        self.buttons = 0;
        self.last_down_ms = [NEVER_PRESSED; 3];
        Update {
            prior_buttons: prior,
            effective_buttons: 0,
            transitions,
            suppressed: Vec::new(),
        }
    }

    /// New mouse sample from the game. `nx`/`ny` are normalized to 0..=1.
    pub fn update(&mut self, nx: f64, ny: f64, requested_buttons: u32, now_ms: i64) -> Update {
        self.last_nx = nx;
        self.last_ny = ny;
        let prior = self.buttons;
        let mut next = requested_buttons & Button::MASK;
        let mut suppressed = Vec::new();

        for button in Button::ALL {
            let bit = button.bit();
            let idx = button.index();
            if next & bit != 0 && prior & bit == 0 {
                let waited = now_ms - self.last_down_ms[idx];
                let same_place =
                    (nx - self.last_down_nx[idx]).abs() < POSITION_EPSILON
                        && (ny - self.last_down_ny[idx]).abs() < POSITION_EPSILON;
                if waited < DEBOUNCE_MS && same_place {
                    next &= !bit;
                    suppressed.push(SuppressedPress { button, waited_ms: waited });
                } else {
                    self.last_down_ms[idx] = now_ms;
                    self.last_down_nx[idx] = nx;
                    self.last_down_ny[idx] = ny;
                }
            }
        }

        let mut transitions = Vec::new();
        for button in Button::ALL {
            let bit = button.bit();
            if (prior & bit) != (next & bit) {
                transitions.push(Transition { button, down: next & bit != 0 });
            }
        }
        self.buttons = next;
        Update {
            prior_buttons: prior,
            effective_buttons: next,
            transitions,
            suppressed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NX: f64 = 0.5;
    const NY: f64 = 0.5;

    #[test]
    fn single_click_produces_press_then_release() {
        let mut s = MouseState::new();
        let down = s.update(NX, NY, 1, 1000);
        assert_eq!(down.transitions, vec![Transition { button: Button::Left, down: true }]);
        assert_eq!(down.effective_buttons, 1);

        let up = s.update(NX, NY, 0, 1030);
        assert_eq!(up.transitions, vec![Transition { button: Button::Left, down: false }]);
        assert_eq!(up.effective_buttons, 0);
    }

    #[test]
    fn repeat_pulse_at_same_position_is_suppressed() {
        // 0->1->0->1->0 from one physical click: second press is swallowed, its release
        // produces nothing.
        let mut s = MouseState::new();
        assert_eq!(s.update(NX, NY, 1, 1000).transitions.len(), 1);
        assert!(s.update(NX, NY, 0, 1010).transitions.len() == 1); // release
        let dup = s.update(NX, NY, 1, 1020);
        assert!(dup.transitions.is_empty());
        assert_eq!(dup.suppressed, vec![SuppressedPress { button: Button::Left, waited_ms: 20 }]);
        assert_eq!(dup.effective_buttons, 0);
        assert!(s.update(NX, NY, 0, 1030).transitions.is_empty());
    }

    #[test]
    fn press_elsewhere_is_not_suppressed() {
        let mut s = MouseState::new();
        s.update(0.2, 0.2, 1, 1000);
        s.update(0.2, 0.2, 0, 1010);
        let other = s.update(0.6, 0.6, 1, 1020);
        assert_eq!(other.transitions, vec![Transition { button: Button::Left, down: true }]);
        assert!(other.suppressed.is_empty());
    }

    #[test]
    fn deliberate_second_click_is_kept() {
        let mut s = MouseState::new();
        s.update(NX, NY, 1, 1000);
        s.update(NX, NY, 0, 1050);
        let second = s.update(NX, NY, 1, 1200);
        assert_eq!(second.transitions, vec![Transition { button: Button::Left, down: true }]);
    }

    #[test]
    fn leaving_releases_held_buttons() {
        let mut s = MouseState::new();
        s.update(NX, NY, 1, 1000); // left held
        let left = s.leave();
        assert_eq!(left.transitions, vec![Transition { button: Button::Left, down: false }]);
        assert_eq!(left.effective_buttons, 0);
        assert_eq!(s.buttons(), 0);
        // Leaving twice is harmless.
        assert!(s.leave().transitions.is_empty());
    }

    #[test]
    fn right_and_middle_buttons_are_tracked_independently() {
        let mut s = MouseState::new();
        let u = s.update(NX, NY, 2 | 4, 1000);
        assert_eq!(u.effective_buttons, 6);
        assert_eq!(
            u.transitions,
            vec![
                Transition { button: Button::Right, down: true },
                Transition { button: Button::Middle, down: true },
            ]
        );
        let u = s.update(NX, NY, 2, 1050);
        assert_eq!(u.effective_buttons, 2);
        assert_eq!(u.transitions, vec![Transition { button: Button::Middle, down: false }]);
    }
}
