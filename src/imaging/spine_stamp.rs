//! Spine & rib auto-numbering stamp state for rapid 3D anatomical labelling.
//!
//! Lets the radiologist click each vertebra or rib in order on any 2D or MPR slice
//! to drop persistent 3D patient-space landmarks (`C2→C7`, `T1→T12`, `L1→S1`,
//! `S1→L1`, `R1→R12`, `L1→L12`) visible simultaneously across Axial, Coronal,
//! Sagittal, and 3D VR viewports.

/// Anatomical numbering sequence for the spine & rib auto-stamp tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StampSequence {
    /// Cervical vertebrae top-down: C2 → C7.
    CervicalC2Down,
    /// Cervical vertebrae including atlas: C1 → C7.
    CervicalC1Down,
    /// Thoracic vertebrae top-down: T1 → T12.
    ThoracicDown,
    /// Thoracic vertebrae bottom-up: T12 → T1.
    ThoracicUp,
    /// Lumbar-sacral top-down: L1 → S1.
    LumbarDown,
    /// Lumbar-sacral bottom-up from sacrum: S1 → L1 (classic counting direction).
    #[default]
    LumbarUp,
    /// Full thoracolumbar/cervical spine top-down: C2 → S1.
    FullSpineDown,
    /// Right ribs: R1 → R12.
    RightRibs,
    /// Left ribs: L1 → L12.
    LeftRibs,
}

impl StampSequence {
    pub const ALL: [Self; 9] = [
        Self::LumbarUp,
        Self::LumbarDown,
        Self::ThoracicDown,
        Self::ThoracicUp,
        Self::CervicalC2Down,
        Self::CervicalC1Down,
        Self::FullSpineDown,
        Self::RightRibs,
        Self::LeftRibs,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::LumbarUp => "Lumbar (S1 → L1)",
            Self::LumbarDown => "Lumbar (L1 → S1)",
            Self::ThoracicDown => "Thoracic (T1 → T12)",
            Self::ThoracicUp => "Thoracic (T12 → T1)",
            Self::CervicalC2Down => "Cervical (C2 → C7)",
            Self::CervicalC1Down => "Cervical (C1 → C7)",
            Self::FullSpineDown => "Full Spine (C2 → S1)",
            Self::RightRibs => "Right Ribs (R1 → R12)",
            Self::LeftRibs => "Left Ribs (L1 → L12)",
        }
    }

    pub fn labels(self) -> &'static [&'static str] {
        const C2_DOWN: &[&str] = &["C2", "C3", "C4", "C5", "C6", "C7"];
        const C1_DOWN: &[&str] = &["C1", "C2", "C3", "C4", "C5", "C6", "C7"];
        const T_DOWN: &[&str] = &[
            "T1", "T2", "T3", "T4", "T5", "T6", "T7", "T8", "T9", "T10", "T11", "T12",
        ];
        const T_UP: &[&str] = &[
            "T12", "T11", "T10", "T9", "T8", "T7", "T6", "T5", "T4", "T3", "T2", "T1",
        ];
        const L_DOWN: &[&str] = &["L1", "L2", "L3", "L4", "L5", "S1"];
        const L_UP: &[&str] = &["S1", "L5", "L4", "L3", "L2", "L1"];
        const FULL_DOWN: &[&str] = &[
            "C2", "C3", "C4", "C5", "C6", "C7", "T1", "T2", "T3", "T4", "T5", "T6", "T7", "T8",
            "T9", "T10", "T11", "T12", "L1", "L2", "L3", "L4", "L5", "S1",
        ];
        const R_RIBS: &[&str] = &[
            "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12",
        ];
        const L_RIBS: &[&str] = &[
            "L Rib 1", "L Rib 2", "L Rib 3", "L Rib 4", "L Rib 5", "L Rib 6", "L Rib 7",
            "L Rib 8", "L Rib 9", "L Rib 10", "L Rib 11", "L Rib 12",
        ];
        match self {
            Self::CervicalC2Down => C2_DOWN,
            Self::CervicalC1Down => C1_DOWN,
            Self::ThoracicDown => T_DOWN,
            Self::ThoracicUp => T_UP,
            Self::LumbarDown => L_DOWN,
            Self::LumbarUp => L_UP,
            Self::FullSpineDown => FULL_DOWN,
            Self::RightRibs => R_RIBS,
            Self::LeftRibs => L_RIBS,
        }
    }

    /// Distinct, colour-blind-friendly RGB colour for a given anatomical label.
    pub fn color_for_label(label: &str) -> [u8; 3] {
        if label.starts_with('C') {
            [72, 188, 255] // Cervical: sky cyan
        } else if label.starts_with('T') {
            [250, 198, 64] // Thoracic: warm gold
        } else if label.starts_with("L Rib") {
            [184, 134, 255] // Left ribs: soft violet
        } else if label.starts_with('R') {
            [255, 114, 96] // Right ribs: coral
        } else {
            [86, 224, 146] // Lumbar / Sacral: emerald
        }
    }
}

/// Interactive state for sequential spine/rib landmark stamping.
#[derive(Debug, Clone, Default)]
pub struct SpineStampState {
    pub active: bool,
    pub sequence: StampSequence,
    pub next_index: usize,
}

impl SpineStampState {
    pub fn set_sequence(&mut self, seq: StampSequence) {
        self.sequence = seq;
        self.next_index = 0;
    }

    pub fn reset(&mut self) {
        self.next_index = 0;
    }

    /// Returns the label that will be stamped on the next click, or `None` if finished.
    pub fn peek_label(&self) -> Option<&'static str> {
        self.sequence.labels().get(self.next_index).copied()
    }

    /// Consumes and returns `(label, rgb_color)` for the next click, advancing the index.
    pub fn take_next(&mut self) -> Option<(&'static str, [u8; 3])> {
        let label = self.peek_label()?;
        self.next_index += 1;
        Some((label, StampSequence::color_for_label(label)))
    }

    /// Steps the counter back by one (paired with undoing the last stamped landmark).
    pub fn step_back(&mut self) {
        self.next_index = self.next_index.saturating_sub(1);
    }

    pub fn total(&self) -> usize {
        self.sequence.labels().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lumbar_up_counts_sacrum_to_l1_and_steps_back() {
        let mut st = SpineStampState::default();
        assert_eq!(st.sequence, StampSequence::LumbarUp);
        let got: Vec<&str> = (0..6).filter_map(|_| st.take_next().map(|(l, _)| l)).collect();
        assert_eq!(got, ["S1", "L5", "L4", "L3", "L2", "L1"]);
        assert_eq!(st.peek_label(), None);
        st.step_back();
        assert_eq!(st.peek_label(), Some("L1"));
        st.reset();
        assert_eq!(st.peek_label(), Some("S1"));
    }

    #[test]
    fn all_sequences_are_non_empty_and_coloured() {
        for seq in StampSequence::ALL {
            let labels = seq.labels();
            assert!(!labels.is_empty());
            for &lbl in labels {
                let c = StampSequence::color_for_label(lbl);
                assert!(c[0] > 0 || c[1] > 0 || c[2] > 0);
            }
        }
    }
}
