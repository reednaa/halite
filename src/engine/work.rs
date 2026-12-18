use super::{Action, Limits};
use crate::Batch;
use std::{
    collections::BTreeSet,
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};

/// One allocator for the CPU pool and all in-flight Metal command buffers.
/// A lock is taken once per batch, never in the hashing loop.
pub(super) struct Work {
    cursor: Mutex<Cursor>,
    resumed: Condvar,
}

struct Cursor {
    next: u128,
    end: u128,
    inflight: BTreeSet<u64>,
    started: Instant,
    paused_at: Option<Instant>,
    time_limit: Option<Duration>,
    stopped: bool,
    floor: u32,
}

impl Cursor {
    fn elapsed(&self) -> Duration {
        self.paused_at.unwrap_or_else(Instant::now) - self.started
    }

    fn done(&self) -> bool {
        self.stopped
            || self.next == self.end
            || self.time_limit.is_some_and(|lim| self.elapsed() >= lim)
    }

    fn allocate(&mut self, size: u32) -> Batch {
        // The high 32 bits enter the prep step once, not per salt. Split at
        // the carry boundary even for odd user-supplied starts and lengths.
        let start = self.next as u64;
        let left_in_word = (1u128 << 32) - u128::from(start as u32);
        let count = (self.end - self.next)
            .min(left_in_word)
            .min(u128::from(size));
        self.next += count;
        self.inflight.insert(start);
        Batch::new(start, count as u32)
    }
}

impl Work {
    pub(super) fn new(limits: &Limits, floor: u32) -> Self {
        let next = u128::from(limits.start);
        let end = limits
            .attempts
            .map_or(1u128 << 64, |count| next + u128::from(count));
        Self {
            cursor: Mutex::new(Cursor {
                next,
                end,
                inflight: BTreeSet::new(),
                started: Instant::now(),
                paused_at: None,
                time_limit: limits.duration,
                stopped: false,
                floor,
            }),
            resumed: Condvar::new(),
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn done(&self) -> bool {
        self.cursor.lock().unwrap().done()
    }

    /// GPU workers drain already-submitted work before waiting on pause.
    pub(super) fn take(&self, size: u32, wait: bool) -> Option<(Batch, u32)> {
        let mut cur = self.cursor.lock().unwrap();
        // A pause arriving as the deadline expires must not strand workers
        // waiting for a resume after the search has already finished.
        while !cur.done() {
            if cur.paused_at.is_none() {
                return Some((cur.allocate(size), cur.floor));
            }
            if !wait {
                return None;
            }
            cur = self.resumed.wait(cur).unwrap();
        }
        None
    }

    pub(super) fn complete(&self, batch: Batch, score: u32) {
        let mut cur = self.cursor.lock().unwrap();
        assert!(cur.inflight.remove(&batch.start));
        cur.floor = cur.floor.max(score);
    }

    /// `next` is a checkpoint: the earliest salt that is not known to have
    /// completed. A crash can repeat a few batches but cannot skip any.
    pub(super) fn progress(&self) -> (Duration, bool, u128) {
        let cur = self.cursor.lock().unwrap();
        let next = cur.inflight.first().map_or(cur.next, |&x| u128::from(x));
        (cur.elapsed(), cur.paused_at.is_some(), next)
    }

    pub(super) fn command(&self, action: Action) {
        if action == Action::Continue {
            return;
        }
        let mut cur = self.cursor.lock().unwrap();
        match action {
            Action::TogglePause if !cur.stopped => {
                if let Some(pause) = cur.paused_at.take() {
                    cur.started += pause.elapsed();
                } else {
                    cur.paused_at = Some(Instant::now());
                }
            }
            Action::Stop => cur.stopped = true,
            _ => {}
        }
        self.resumed.notify_all();
    }
}

/// Ensure workers always wake and finish, including on UI or file errors.
pub(super) struct Shutdown<'a>(pub &'a Work);
impl Drop for Shutdown<'_> {
    fn drop(&mut self) {
        self.0.command(Action::Stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_at_deadline_is_terminal() {
        let work = Work::new(
            &Limits {
                duration: Some(Duration::from_secs(1)),
                ..Default::default()
            },
            0,
        );
        let mut cur = work.cursor.lock().unwrap();
        cur.started -= Duration::from_secs(1);
        cur.paused_at = Some(Instant::now());
        assert!(cur.done());
    }

    #[test]
    fn carry_and_out_of_order_completion() {
        for high in [0, 1, 0xfffffffeu32] {
            let start = ((high as u64) << 32) + 0xfffffffd;
            let work = Work::new(
                &Limits {
                    start,
                    attempts: Some(14),
                    ..Default::default()
                },
                7,
            );
            let (a, floor) = work.take(8, true).unwrap();
            assert_eq!(a, Batch::new(start, 3));
            assert_eq!(floor, 7);
            let (b, _) = work.take(8, true).unwrap();
            let (c, _) = work.take(8, true).unwrap();
            assert_eq!(b, Batch::new(start + 3, 8));
            assert_eq!(c, Batch::new(start + 11, 3));
            assert!(work.take(1, true).is_none());
            work.complete(b, 9);
            assert_eq!(work.progress().2, start as u128);
            work.complete(a, 8);
            assert_eq!(work.progress().2, start as u128 + 11);
            work.complete(c, 6);
            assert_eq!(work.progress().2, start as u128 + 14);
        }
    }
    #[test]
    fn last_counter() {
        let work = Work::new(
            &Limits {
                start: u64::MAX,
                ..Default::default()
            },
            0,
        );
        let (batch, _) = work.take(u32::MAX, true).unwrap();
        assert_eq!(batch, Batch::new(u64::MAX, 1));
        work.complete(batch, 0);
        assert_eq!(work.progress().2, 1u128 << 64);
        assert!(work.take(1, true).is_none());
    }
}
