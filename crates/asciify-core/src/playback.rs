use std::collections::BTreeSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::clock::PlaybackClock;

/// Independent reasons that can freeze the logical timeline. Manual hold is
/// cleared only by an explicit user action; the other holds are managed by the
/// Windows event layer in stage 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldReason {
    Manual,
    Fullscreen,
    SessionLocked,
    Suspended,
    DisplayOff,
}

impl HoldReason {
    pub const ALL: [HoldReason; 5] = [
        HoldReason::Manual,
        HoldReason::Fullscreen,
        HoldReason::SessionLocked,
        HoldReason::Suspended,
        HoldReason::DisplayOff,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            HoldReason::Manual => "manual",
            HoldReason::Fullscreen => "fullscreen",
            HoldReason::SessionLocked => "session_locked",
            HoldReason::Suspended => "suspended",
            HoldReason::DisplayOff => "display_off",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HoldSet {
    reasons: BTreeSet<HoldReason>,
}

impl HoldSet {
    pub fn insert(&mut self, reason: HoldReason) -> bool {
        self.reasons.insert(reason)
    }

    pub fn remove(&mut self, reason: HoldReason) -> bool {
        self.reasons.remove(&reason)
    }

    pub fn contains(&self, reason: HoldReason) -> bool {
        self.reasons.contains(&reason)
    }

    pub fn is_paused(&self) -> bool {
        !self.reasons.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.reasons.is_empty()
    }

    pub fn len(&self) -> usize {
        self.reasons.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = HoldReason> + '_ {
        self.reasons.iter().copied()
    }

    pub fn clear(&mut self) {
        self.reasons.clear();
    }
}

impl FromIterator<HoldReason> for HoldSet {
    fn from_iter<T: IntoIterator<Item = HoldReason>>(iter: T) -> Self {
        Self {
            reasons: iter.into_iter().collect(),
        }
    }
}

/// Playback state shared by the worker and (later) the UI controller.
#[derive(Debug, Default)]
pub struct Playback {
    holds: HoldSet,
    clock: PlaybackClock,
}

impl Playback {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add the elapsed wall time to the logical timeline only while no hold is
    /// active. Call once per event-loop tick.
    pub fn advance(&mut self, wall_delta: Duration) {
        if !self.holds.is_paused() {
            self.clock.advance(wall_delta);
        }
    }

    pub const fn position(&self) -> Duration {
        self.clock.position()
    }

    pub fn hold(&mut self, reason: HoldReason) -> bool {
        self.holds.insert(reason)
    }

    pub fn release(&mut self, reason: HoldReason) -> bool {
        self.holds.remove(reason)
    }

    /// Returns true when manual pause is now active after the toggle.
    pub fn toggle_manual(&mut self) -> bool {
        if self.holds.contains(HoldReason::Manual) {
            self.holds.remove(HoldReason::Manual);
            false
        } else {
            self.holds.insert(HoldReason::Manual);
            true
        }
    }

    pub fn is_paused(&self) -> bool {
        self.holds.is_paused()
    }

    pub fn holds(&self) -> &HoldSet {
        &self.holds
    }

    pub fn paused_reasons(&self) -> impl Iterator<Item = HoldReason> + '_ {
        self.holds.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_hold_pauses_the_clock_and_paused_time_is_not_replayed() {
        let mut playback = Playback::new();
        playback.advance(Duration::from_millis(500));
        assert_eq!(playback.position(), Duration::from_millis(500));

        playback.hold(HoldReason::Manual);
        playback.advance(Duration::from_secs(5));
        assert_eq!(playback.position(), Duration::from_millis(500));
        assert!(playback.is_paused());

        // A second automatic hold keeps the pause active after manual resume.
        playback.hold(HoldReason::Fullscreen);
        assert!(!playback.toggle_manual());
        playback.advance(Duration::from_secs(3));
        assert!(playback.is_paused());
        assert_eq!(playback.position(), Duration::from_millis(500));

        playback.release(HoldReason::Fullscreen);
        assert!(!playback.is_paused());
        playback.advance(Duration::from_millis(250));
        assert_eq!(playback.position(), Duration::from_millis(750));
    }

    #[test]
    fn hold_set_is_order_independent() {
        let a: HoldSet = [HoldReason::DisplayOff, HoldReason::Manual]
            .into_iter()
            .collect();
        let b: HoldSet = [HoldReason::Manual, HoldReason::DisplayOff]
            .into_iter()
            .collect();
        assert_eq!(a, b);
        assert_eq!(
            a.iter().collect::<Vec<_>>(),
            vec![HoldReason::Manual, HoldReason::DisplayOff]
        );
    }
}
