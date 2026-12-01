use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

/// Event names shared with the frontend (`src/api.ts` mirrors these).
pub mod events {
    pub const TREE_PROGRESS: &str = "tree:progress";
    pub const TREE_DONE: &str = "tree:done";
    pub const CLEAN_SCAN_PROGRESS: &str = "clean-scan:progress";
    pub const CLEAN_SCAN_DONE: &str = "clean-scan:done";
    pub const CLEAN_PROGRESS: &str = "clean:progress";
}

/// Lock-free rate limiter usable from many rayon workers at once.
///
/// Emitting an IPC event per file would flood the webview (a drive has millions
/// of entries); ~8 updates a second is smooth enough for a progress bar.
pub struct Throttle {
    start: Instant,
    interval_ms: u64,
    next_ms: AtomicU64,
}

impl Throttle {
    pub fn new(interval: Duration) -> Self {
        Self {
            start: Instant::now(),
            interval_ms: interval.as_millis() as u64,
            next_ms: AtomicU64::new(0),
        }
    }

    /// Returns true for exactly one caller per interval.
    pub fn ready(&self) -> bool {
        let now = self.elapsed_ms();
        let next = self.next_ms.load(Ordering::Relaxed);
        if now < next {
            return false;
        }
        self.next_ms
            .compare_exchange(
                next,
                now + self.interval_ms,
                Ordering::Relaxed,
                Ordering::Relaxed,
            )
            .is_ok()
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}

impl Default for Throttle {
    fn default() -> Self {
        Self::new(Duration::from_millis(120))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_call_is_ready_then_throttled() {
        let t = Throttle::new(Duration::from_secs(60));
        assert!(t.ready());
        assert!(!t.ready());
    }
}
