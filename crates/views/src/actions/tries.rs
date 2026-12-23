//! When to ask again for a log that GitHub doesn't have yet.

use std::time::{Duration, Instant};

/// Seconds between the first requests. After the last one it's up to the user.
const WAITS: [u64; 2] = [3, 10];

/// How asking for one log went so far.
#[derive(Debug, Default)]
pub struct Tries {
    asked: usize,
    again: Option<Instant>,
    over: bool,
}

impl Tries {
    /// Whether to ask now. `failed` says how the last request ended, and is false while it's under
    /// way. `hope` is false for a log that should have been there long ago.
    pub fn ask_now(&mut self, failed: bool, hope: bool, now: Instant) -> bool {
        if self.asked > 0 {
            if !failed || self.over {
                return false;
            }
            let Some(wait) = WAITS.get(self.asked - 1).filter(|_| hope) else {
                self.over = true;
                return false;
            };
            if now < *self.again.get_or_insert(now + Duration::from_secs(*wait)) {
                return false;
            }
        }
        self.again = None;
        self.asked += 1;
        true
    }

    /// The next request is still to come.
    pub fn is_waiting(&self) -> bool {
        self.again.is_some()
    }

    /// Nobody asks any more.
    pub fn is_over(&self) -> bool {
        self.over
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn asks_three_times_and_then_gives_up() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut tries = Tries::default();
        assert!(tries.ask_now(false, true, at(0)));
        assert!(!tries.ask_now(false, true, at(1)), "the answer isn't here yet");
        assert!(!tries.ask_now(true, true, at(2)) && tries.is_waiting());
        assert!(!tries.ask_now(true, true, at(4)));
        assert!(tries.ask_now(true, true, at(5)) && !tries.is_waiting());
        assert!(!tries.ask_now(true, true, at(6)));
        assert!(!tries.ask_now(true, true, at(15)));
        assert!(tries.ask_now(true, true, at(16)));
        assert!(!tries.ask_now(true, true, at(17)) && tries.is_over() && !tries.is_waiting());
        assert!(!tries.ask_now(true, true, at(99)));
    }

    #[test]
    fn asks_once_for_an_old_log() {
        let (mut tries, now) = (Tries::default(), Instant::now());
        assert!(tries.ask_now(false, false, now));
        assert!(!tries.ask_now(true, false, now) && tries.is_over());
    }
}
