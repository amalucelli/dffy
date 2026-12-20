//! Telling a key that's pressed again from one that's held down, for what a
//! second press does that nobody is to do by holding it: terminals send the
//! repeats of a key as presses too.

use std::time::{Duration, Instant};

/// The longest that keyboards take between two repeats of a key, unless
/// they're set to be very slow.
const REPEATS: Duration = Duration::from_millis(200);

/// The longest they take to start repeating it.
const STARTS: Duration = Duration::from_secs(1);

/// What a press of a key is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pressed {
    /// One that a person made.
    Own,
    /// The last one, held down.
    Held,
    /// Either: it's one that a person made unless another comes at once,
    /// which [`Presses::settles`] tells.
    Unsure,
}

/// The presses of one key.
#[derive(Debug, Clone, Default)]
pub(super) struct Presses {
    last: Option<Instant>,
    unsure: Option<Instant>,
}

impl Presses {
    /// It's pressed now.
    pub(super) fn press(&mut self) -> Pressed {
        let now = Instant::now();
        self.unsure = None;
        match self.last.replace(now).map(|last| now - last) {
            Some(gap) if gap < REPEATS => Pressed::Held,
            Some(gap) if gap < STARTS => {
                self.unsure = Some(now + REPEATS);
                Pressed::Unsure
            }
            _ => Pressed::Own,
        }
    }

    /// The last press does nothing, whatever it was.
    pub(super) fn unsettle(&mut self) {
        self.unsure = None;
    }

    /// When a press that may be the key held down is known not to be.
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.unsure
    }

    /// Whether the last press, which may have been the key held down, is
    /// known by now not to be. Once.
    pub(super) fn settles(&mut self) -> bool {
        let now = Instant::now();
        self.unsure.take_if(|at| *at <= now).is_some()
    }

    /// Has the last press be so much longer ago.
    #[cfg(test)]
    pub(super) fn age(&mut self, by: Duration) {
        for at in [&mut self.last, &mut self.unsure].into_iter().flatten() {
            *at -= by;
        }
    }
}

/// What a key does when it's pressed again, once its first press said so.
pub(super) struct Again {
    presses: Presses,
    /// The frame that was last drawn at the first press: what the second
    /// does shows in the next.
    frame: u64,
}

impl Again {
    /// The key was pressed, `frame` the last one drawn.
    pub(super) fn new(frame: u64) -> Self {
        let mut presses = Presses::default();
        presses.press();
        Self { presses, frame }
    }

    /// It's pressed with `frame` the last one drawn: whether that's the
    /// second press. One that may be the first held down is it once
    /// [`Again::settles`] says so.
    pub(super) fn press(&mut self, frame: u64) -> bool {
        let press = self.presses.press();
        if frame == self.frame {
            self.presses.unsettle();
            return false;
        }
        press == Pressed::Own
    }

    /// As [`Presses::deadline`].
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.presses.deadline()
    }

    /// As [`Presses::settles`].
    pub(super) fn settles(&mut self) -> bool {
        self.presses.settles()
    }

    /// As [`Presses::age`].
    #[cfg(test)]
    pub(super) fn age(&mut self, by: Duration) {
        self.presses.age(by);
    }
}
