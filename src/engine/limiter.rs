//! Optional global speed cap shared by every connection.

use parking_lot::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub struct Limiter {
    /// Bytes per second; 0 = unlimited.
    rate: AtomicU64,
    /// When the next byte may be delivered.
    next: Mutex<Instant>,
}

impl Limiter {
    pub fn new(bytes_per_sec: u64) -> Self {
        Self { rate: AtomicU64::new(bytes_per_sec), next: Mutex::new(Instant::now()) }
    }

    pub fn set_rate(&self, bytes_per_sec: u64) {
        self.rate.store(bytes_per_sec, Ordering::Relaxed);
    }

    /// How long the caller must wait before using `n` bytes.
    pub fn reserve(&self, n: usize) -> Duration {
        let rate = self.rate.load(Ordering::Relaxed);
        if rate == 0 || n == 0 {
            return Duration::ZERO;
        }
        let now = Instant::now();
        let mut next = self.next.lock();
        // Unused capacity is only carried over for a short burst.
        let floor = now.checked_sub(Duration::from_millis(120)).unwrap_or(now);
        if *next < floor {
            *next = floor;
        }
        let start = *next;
        *next += Duration::from_secs_f64(n as f64 / rate as f64);
        start.saturating_duration_since(now)
    }
}
