//! Progressive cinematic 3D volume rendering accumulator (`IsiXVolumeRendering` — `CinematicSequence.swift`).
//!
//! Ported from IsiX 6.1.5 under LGPL-3.0-or-later:
//! - Accumulates progressively sampled single-scattering volumetric frames up to `STILL` (64)
//!   samples for still frames and `MOVIE` (16) samples for animations/movies.
//! - Sums premultiplied 15-bit RGBA `u16` channels in `f32` (exact up to 64 samples) and outputs
//!   the running mean after each sample, resetting cleanly whenever the camera or scene changes.

#![allow(dead_code)]

/// Progressive sample accumulator matching IsiX 6.1.5 `CinematicSequence`.
#[derive(Clone, Debug, Default)]
pub struct CinematicSequence {
    sum: Vec<f32>,
    count: usize,
}

impl CinematicSequence {
    /// Target sample count for a still 3D cinematic frame (`CinematicSequence.still`).
    pub const STILL: usize = 64;
    /// Target sample count for a movie / turntable frame (`CinematicSequence.movie`).
    pub const MOVIE: usize = 16;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn is_complete(&self) -> bool {
        self.count >= Self::STILL
    }

    pub fn reset(&mut self) {
        self.count = 0;
    }

    /// Appends one premultiplied 15-bit RGBA (`u16` × 4 = 8 bytes per pixel, little-endian) sample
    /// frame and returns the running mean image, or `None` when empty, misaligned, or already at
    /// `STILL` (64) samples.
    pub fn append(&mut self, picture: &[u8]) -> Option<Vec<u8>> {
        if picture.is_empty() || !picture.len().is_multiple_of(8) || self.count >= Self::STILL {
            return None;
        }
        let words = picture.len() / 2;
        if self.sum.len() != words {
            self.reset();
            self.sum.resize(words, 0.0);
        }
        let (pairs, _) = picture.as_chunks::<2>();
        if self.count == 0 {
            for (dst, &chunk) in self.sum.iter_mut().zip(pairs) {
                *dst = u16::from_le_bytes(chunk) as f32;
            }
        } else {
            for (dst, &chunk) in self.sum.iter_mut().zip(pairs) {
                *dst += u16::from_le_bytes(chunk) as f32;
            }
        }
        self.count += 1;
        let scale = 1.0 / self.count as f32;
        let mut out = Vec::with_capacity(picture.len());
        for &acc in &self.sum {
            let v = (acc * scale).round().clamp(0.0, u16::MAX as f32) as u16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_u16s(vals: &[u16]) -> Vec<u8> {
        let mut out = Vec::with_capacity(vals.len() * 2);
        for &v in vals {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    #[test]
    fn cinematic_sequence_averages_colour_and_opacity() {
        let mut seq = CinematicSequence::new();
        let sample = pack_u16s(&[24000, 6000, 800, 32000]);
        let zero = vec![0u8; 8];
        let mean = pack_u16s(&[12000, 3000, 400, 16000]);
        for idx in 1..=CinematicSequence::STILL {
            let result = seq.append(if idx % 2 == 1 { &sample } else { &zero });
            if idx == CinematicSequence::MOVIE || idx == CinematicSequence::STILL {
                assert_eq!(result.as_deref(), Some(mean.as_slice()));
            }
        }
        assert!(seq.append(&sample).is_none());
        seq.reset();
        assert_eq!(seq.append(&sample).as_deref(), Some(sample.as_slice()));
        let two_pixels = vec![0u8; 16];
        assert_eq!(seq.append(&two_pixels).as_deref(), Some(two_pixels.as_slice()));
        assert_eq!(seq.count(), 1);
    }
}
