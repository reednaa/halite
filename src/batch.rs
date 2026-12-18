/// A contiguous range within one precomputed high word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Batch {
    pub(crate) start: u64,
    pub(crate) len: u32,
}

impl Batch {
    pub fn new(start: u64, len: u32) -> Self {
        assert!(len > 0 && (start as u32).checked_add(len - 1).is_some());
        Self { start, len }
    }

    pub(crate) fn high(self) -> u32 {
        (self.start >> 32) as u32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub counter: u64,
    /// Zero for pattern matches.
    pub score: u32,
}
