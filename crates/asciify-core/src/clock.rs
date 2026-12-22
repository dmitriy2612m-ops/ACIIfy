use std::time::Duration;

/// Logical playback position. It advances only by deltas explicitly passed to
/// [`PlaybackClock::advance`], so wall-clock time spent in holds never leaks
/// into the animation timeline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaybackClock {
    position: Duration,
}

impl PlaybackClock {
    pub const fn new() -> Self {
        Self {
            position: Duration::ZERO,
        }
    }

    pub fn advance(&mut self, delta: Duration) {
        self.position = self.position.saturating_add(delta);
    }

    pub const fn position(&self) -> Duration {
        self.position
    }

    pub fn set_position(&mut self, position: Duration) {
        self.position = position;
    }

    pub fn reset(&mut self) {
        self.position = Duration::ZERO;
    }
}
