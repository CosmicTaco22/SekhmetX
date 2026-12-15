// SPDX-License-Identifier: LGPL-3.0-only
//! Trimming a cine loop (an ultrasound clip, a cardiac run) to the images
//! worth playing, often one cardiac cycle.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-core/src/trim.rs` (`LoopTrim` and its test). This file stays
//! under Ruthos's licence. The trim is kept in the library and never changes
//! the file: the series plays, and exports as a movie, between its first and
//! last image. (Ruthos's "save a trimmed copy" is not ported.)

/// The images of a series that play: `first` to `last`, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopTrim {
    pub first: u32,
    pub last: u32,
}

impl LoopTrim {
    /// A trim of a loop of `frames`, put in order and kept inside it; `None`
    /// when it would keep every frame (nothing is trimmed) or fewer than two.
    pub fn new(first: u32, last: u32, frames: u32) -> Option<Self> {
        if frames < 2 {
            return None;
        }
        let (a, b) = (first.min(last), first.max(last).min(frames - 1));
        (b > a && !(a == 0 && b == frames - 1)).then_some(Self { first: a, last: b })
    }

    /// How many frames play.
    pub fn len(&self) -> usize {
        (self.last - self.first + 1) as usize
    }

    /// The frame `by` after `frame`, going round inside the trim.
    pub fn after(&self, frame: u32, by: u32) -> u32 {
        let n = self.len() as u32;
        let at = frame.clamp(self.first, self.last) - self.first;
        self.first + (at + by) % n
    }

    /// The trim held to a series of `frames` images (it may have changed).
    pub fn within(self, frames: u32) -> Option<Self> {
        Self::new(self.first, self.last, frames)
    }

    /// The images to export, as a range of indices.
    pub fn range(&self) -> std::ops::RangeInclusive<usize> {
        self.first as usize..=self.last as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // From Ruthos trim.rs tests.
    #[test]
    fn a_trim_keeps_inside_the_loop_and_goes_round() {
        assert_eq!(LoopTrim::new(0, 9, 10), None, "the whole loop is no trim");
        assert_eq!(LoopTrim::new(4, 4, 10), None, "one frame is no loop");
        let t = LoopTrim::new(7, 3, 10).unwrap();
        assert_eq!((t.first, t.last, t.len()), (3, 7, 5));
        assert_eq!(LoopTrim::new(2, 40, 10).unwrap().last, 9);
        assert_eq!(t.after(3, 1), 4);
        assert_eq!(t.after(7, 1), 3, "round to the first");
        assert_eq!(t.after(6, 4), 5);
        assert_eq!(t.after(0, 0), 3, "a frame outside starts at the first");
        assert_eq!(t.within(6), Some(LoopTrim { first: 3, last: 5 }));
        assert_eq!(t.within(4), None, "3..=3 is one frame");
        assert_eq!(t.range(), 3..=7);
    }
}
