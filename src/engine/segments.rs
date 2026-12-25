//! The segment table: which byte ranges exist, who is working on them and how far they got.
//!
//! A download starts as N equal segments, one per connection. Whenever a connection finishes
//! its segment it takes over the second half of the largest unfinished one ("work stealing"),
//! so every connection stays busy until the very last megabyte and a slow connection never
//! holds the whole download back.

use serde::{Deserialize, Serialize};

/// Segments are never planned smaller than this.
pub const MIN_SEGMENT: u64 = 1024 * 1024;
/// A segment is only split when both halves stay at least this large.
pub const MIN_SPLIT: u64 = 1024 * 1024;
/// Marker for "the server did not tell us the size".
pub const UNKNOWN_END: u64 = u64::MAX;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Seg {
    /// First byte of the segment.
    pub start: u64,
    /// One past the last byte. Shrinks when another connection steals the tail.
    pub end: u64,
    /// Bytes below this offset are safely in the file.
    pub written: u64,
    /// Bytes below this offset have been received (written or still in the flush buffer).
    #[serde(skip)]
    pub claimed: u64,
    /// A connection is currently working on this segment.
    #[serde(skip)]
    pub active: bool,
}

impl Seg {
    pub fn remaining(&self) -> u64 {
        self.end.saturating_sub(self.claimed)
    }
    pub fn done(&self) -> bool {
        self.claimed >= self.end
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(transparent)]
pub struct SegTable {
    pub segs: Vec<Seg>,
}

impl SegTable {
    /// Split `total` bytes into up to `connections` equal segments.
    pub fn plan(total: Option<u64>, connections: usize) -> Self {
        let Some(total) = total else {
            return Self { segs: vec![Seg { start: 0, end: UNKNOWN_END, written: 0, claimed: 0, active: false }] };
        };
        let max_by_size = (total / MIN_SEGMENT).max(1) as usize;
        let n = connections.clamp(1, max_by_size) as u64;
        let base = total / n;
        let mut segs = Vec::with_capacity(n as usize);
        let mut start = 0;
        for i in 0..n {
            let end = if i == n - 1 { total } else { start + base };
            segs.push(Seg { start, end, written: start, claimed: start, active: false });
            start = end;
        }
        Self { segs }
    }

    /// Call after loading from disk: nothing is in flight, so `claimed` snaps back to `written`.
    pub fn reset_runtime(&mut self) {
        for s in &mut self.segs {
            s.claimed = s.written;
            s.active = false;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.segs.is_empty()
    }

    pub fn is_complete(&self) -> bool {
        !self.segs.is_empty() && self.segs.iter().all(|s| s.written >= s.end)
    }

    pub fn written_total(&self) -> u64 {
        self.segs.iter().map(|s| s.written.saturating_sub(s.start)).sum()
    }

    pub fn active_count(&self) -> usize {
        self.segs.iter().filter(|s| s.active).count()
    }

    /// Take a specific idle segment (used for segment 0, which reuses the probe response).
    pub fn acquire_index(&mut self, i: usize) -> bool {
        match self.segs.get_mut(i) {
            Some(s) if !s.active && !s.done() => {
                s.active = true;
                true
            }
            _ => false,
        }
    }

    /// Give a connection something to do: an orphaned segment first, otherwise the second half
    /// of the largest segment still in flight. `None` means there is nothing worth taking.
    pub fn acquire(&mut self, allow_split: bool) -> Option<usize> {
        // 1. Unfinished segment nobody is working on (fresh plan, or its connection failed).
        let orphan = self
            .segs
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.active && !s.done())
            .max_by_key(|(_, s)| s.remaining())
            .map(|(i, _)| i);
        if let Some(i) = orphan {
            self.segs[i].active = true;
            return Some(i);
        }
        if !allow_split {
            return None;
        }
        // 2. Steal half of the largest active segment.
        let (victim, remaining) = self
            .segs
            .iter()
            .enumerate()
            .filter(|(_, s)| s.active && s.end != UNKNOWN_END)
            .map(|(i, s)| (i, s.remaining()))
            .max_by_key(|&(_, r)| r)?;
        if remaining < MIN_SPLIT * 2 {
            return None;
        }
        let mid = self.segs[victim].claimed + remaining / 2;
        let old_end = self.segs[victim].end;
        self.segs[victim].end = mid;
        self.segs.push(Seg { start: mid, end: old_end, written: mid, claimed: mid, active: true });
        Some(self.segs.len() - 1)
    }

    /// Reserve up to `len` freshly received bytes for segment `i`. Returns how many of them
    /// belong to the segment (fewer than `len` once the end, possibly moved by a steal, is hit).
    pub fn claim(&mut self, i: usize, len: usize) -> usize {
        let s = &mut self.segs[i];
        let allowed = (s.end.saturating_sub(s.claimed)).min(len as u64);
        s.claimed += allowed;
        allowed as usize
    }

    pub fn mark_written(&mut self, i: usize, n: usize) {
        let s = &mut self.segs[i];
        s.written = (s.written + n as u64).min(s.claimed);
    }

    /// The connection for segment `i` stopped. Anything received but not flushed is forgotten.
    /// Returns the number of bytes rolled back.
    pub fn release(&mut self, i: usize) -> u64 {
        let s = &mut self.segs[i];
        let lost = s.claimed.saturating_sub(s.written);
        s.claimed = s.written;
        s.active = false;
        lost
    }

    /// Byte range still to fetch for segment `i`.
    pub fn range(&self, i: usize) -> (u64, u64) {
        let s = &self.segs[i];
        (s.claimed, s.end)
    }

    /// Stream of unknown length finished: pin the end to what was received.
    pub fn finish_unknown(&mut self, i: usize) -> u64 {
        let s = &mut self.segs[i];
        s.end = s.claimed;
        s.end
    }

    /// Start over from byte 0 (server cannot resume).
    pub fn rewind(&mut self, i: usize) {
        let s = &mut self.segs[i];
        s.claimed = s.start;
        s.written = s.start;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1024 * 1024;

    #[test]
    fn plan_covers_everything_without_gaps() {
        for (total, conns) in [(100 * MB + 123, 8), (3 * MB, 16), (10, 8), (MB, 1), (64 * MB, 32)] {
            let t = SegTable::plan(Some(total), conns);
            assert_eq!(t.segs[0].start, 0);
            assert_eq!(t.segs.last().unwrap().end, total);
            for w in t.segs.windows(2) {
                assert_eq!(w[0].end, w[1].start);
            }
            assert!(t.segs.len() <= conns);
        }
        assert_eq!(SegTable::plan(Some(10), 8).segs.len(), 1);
        assert_eq!(SegTable::plan(Some(3 * MB), 16).segs.len(), 3);
    }

    #[test]
    fn stealing_splits_the_largest_and_keeps_coverage() {
        let total = 64 * MB;
        let mut t = SegTable::plan(Some(total), 2);
        let a = t.acquire(true).unwrap();
        let b = t.acquire(true).unwrap();
        assert_ne!(a, b);
        // a races ahead, b is slow
        assert_eq!(t.claim(a, (30 * MB) as usize), (30 * MB) as usize);
        t.mark_written(a, (30 * MB) as usize);
        t.claim(b, MB as usize);
        t.mark_written(b, MB as usize);
        // a third connection steals from b (31 MB left) rather than a (2 MB left)
        let b_end = t.segs[b].end;
        let c = t.acquire(true).unwrap();
        assert_eq!(t.segs[c].end, b_end);
        assert_eq!(t.segs[b].end, t.segs[c].start);
        assert!(t.segs[c].remaining() >= 15 * MB);
        // b can no longer run past its new end
        let left = t.segs[b].remaining() as usize;
        assert_eq!(t.claim(b, left + 12345), left);
        // coverage is still exact
        let mut sorted = t.segs.clone();
        sorted.sort_by_key(|s| s.start);
        assert_eq!(sorted[0].start, 0);
        assert_eq!(sorted.last().unwrap().end, total);
        for w in sorted.windows(2) {
            assert_eq!(w[0].end, w[1].start);
        }
    }

    #[test]
    fn small_tails_are_not_split() {
        let mut t = SegTable::plan(Some(MB + MB / 2), 4);
        assert_eq!(t.segs.len(), 1);
        assert!(t.acquire(true).is_some());
        assert!(t.acquire(true).is_none());
    }

    #[test]
    fn release_rolls_back_unflushed_bytes_and_orphans_are_picked_up() {
        let mut t = SegTable::plan(Some(8 * MB), 2);
        let a = t.acquire(true).unwrap();
        t.claim(a, 1000);
        t.mark_written(a, 600);
        assert_eq!(t.release(a), 400);
        assert_eq!(t.segs[a].claimed, t.segs[a].written);
        let again = t.acquire(false).unwrap();
        assert!(again == a || t.segs[again].remaining() >= t.segs[a].remaining());
    }

    #[test]
    fn completion() {
        let mut t = SegTable::plan(Some(2 * MB), 2);
        assert!(!t.is_complete());
        for i in 0..t.segs.len() {
            assert!(t.acquire_index(i));
            let n = t.segs[i].remaining() as usize;
            t.claim(i, n);
            t.mark_written(i, n);
        }
        assert!(t.is_complete());
        assert_eq!(t.written_total(), 2 * MB);
    }
}
