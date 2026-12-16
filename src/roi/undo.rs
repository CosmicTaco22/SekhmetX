//! ROI undo/redo queue policy and atomic multi-slice batch history (`IsiXROI`).
//!
//! Ported from IsiX (`ROIUndoQueuePolicy.swift` and `ViewROIEditing` batch undo rules) under
//! LGPL-3.0-or-later:
//! - Multi-slice ROI operations (interpolation, batch clear, batch paste) record a single atomic
//!   undo/redo step.
//! - Empty or no-op batches leave the undo and redo stacks untouched.
//! - Redo only applies while the live ROI state matches the signature left by the last undo/redo.

use std::collections::HashMap;
use std::hash::Hash;

/// Size and recording policy for the ROI undo queue (`ROIUndoQueuePolicy.swift`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoiUndoQueuePolicy {
    /// Maximum number of states kept; none when 0.
    pub size: usize,
    /// Whether ROI changes record undo states.
    pub records_rois: bool,
}

impl RoiUndoQueuePolicy {
    pub const fn new(size: usize, records_rois: bool) -> Self {
        Self { size, records_rois }
    }

    /// Whether the undo queue is enabled at all.
    pub const fn is_enabled(self) -> bool {
        self.size > 0
    }

    /// Whether a queue holding `count` states after pushing a new one should drop its oldest entry.
    pub const fn drops_oldest(self, count: usize) -> bool {
        count > self.size
    }

    /// Whether a previously undone step can still be redone: only while the current ROI signature
    /// matches `last_step` (or before any step has been recorded).
    pub const fn redo_still_applies(last_step: Option<u64>, now: u64) -> bool {
        match last_step {
            None => true,
            Some(prev) => prev == now,
        }
    }
}

/// One atomic undo/redo entry covering one or more slices `(key, before_list, after_list)`.
#[derive(Clone, Debug)]
pub struct RoiUndoBatch<K, T> {
    pub entries: Vec<(K, Vec<T>, Vec<T>)>,
}

/// Atomic multi-slice undo/redo stack for ROI edits, governed by `RoiUndoQueuePolicy`.
#[derive(Clone, Debug)]
pub struct RoiUndoStack<K, T> {
    policy: RoiUndoQueuePolicy,
    undo: Vec<RoiUndoBatch<K, T>>,
    redo: Vec<RoiUndoBatch<K, T>>,
    /// State signature after the last undo/redo step, used by `redo_still_applies`.
    last_step_signature: Option<u64>,
}

impl<K, T> RoiUndoStack<K, T>
where
    K: Clone + Eq + Hash,
    T: Clone,
{
    pub fn new(policy: RoiUndoQueuePolicy) -> Self {
        Self {
            policy,
            undo: Vec::new(),
            redo: Vec::new(),
            last_step_signature: None,
        }
    }

    pub fn policy(&self) -> RoiUndoQueuePolicy {
        self.policy
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self, current_signature: u64) -> bool {
        !self.redo.is_empty()
            && RoiUndoQueuePolicy::redo_still_applies(self.last_step_signature, current_signature)
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// Records a multi-slice batch `(key, before, after)` as ONE atomic undo entry.
    ///
    /// - If `policy` disables ROI undo or `entries` is empty, does nothing and leaves existing
    ///   undo/redo stacks untouched.
    /// - Otherwise clears the redo stack, pushes the batch, and trims the oldest entry if needed.
    pub fn push_batch(&mut self, entries: Vec<(K, Vec<T>, Vec<T>)>) {
        if !self.policy.is_enabled() || !self.policy.records_rois || entries.is_empty() {
            return;
        }
        self.redo.clear();
        self.last_step_signature = None;
        self.undo.push(RoiUndoBatch { entries });
        while self.policy.drops_oldest(self.undo.len()) {
            self.undo.remove(0);
        }
    }

    /// Undoes the most recent atomic batch against `map`, returning the list of touched keys.
    pub fn undo<F>(&mut self, map: &mut HashMap<K, Vec<T>>, signature_of: F) -> Option<Vec<K>>
    where
        F: Fn(&HashMap<K, Vec<T>>) -> u64,
    {
        let batch = self.undo.pop()?;
        let mut touched = Vec::with_capacity(batch.entries.len());
        for (key, before, _) in &batch.entries {
            if before.is_empty() {
                map.remove(key);
            } else {
                map.insert(key.clone(), before.clone());
            }
            touched.push(key.clone());
        }
        self.redo.push(batch);
        self.last_step_signature = Some(signature_of(map));
        Some(touched)
    }

    /// Redoes the most recently undone atomic batch against `map` if `redo_still_applies` holds,
    /// returning the list of touched keys.
    pub fn redo<F>(&mut self, map: &mut HashMap<K, Vec<T>>, signature_of: F) -> Option<Vec<K>>
    where
        F: Fn(&HashMap<K, Vec<T>>) -> u64,
    {
        let now = signature_of(map);
        if !RoiUndoQueuePolicy::redo_still_applies(self.last_step_signature, now) {
            self.redo.clear();
            self.last_step_signature = None;
            return None;
        }
        let batch = self.redo.pop()?;
        let mut touched = Vec::with_capacity(batch.entries.len());
        for (key, _, after) in &batch.entries {
            if after.is_empty() {
                map.remove(key);
            } else {
                map.insert(key.clone(), after.clone());
            }
            touched.push(key.clone());
        }
        self.undo.push(batch);
        self.last_step_signature = Some(signature_of(map));
        Some(touched)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.last_step_signature = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(map: &HashMap<u32, Vec<i32>>) -> u64 {
        let mut keys: Vec<u32> = map.keys().copied().collect();
        keys.sort_unstable();
        let mut h: u64 = 1469598103934665603;
        for k in keys {
            h = (h ^ k as u64).wrapping_mul(1099511628211);
            for &v in &map[&k] {
                h = (h ^ v as u64).wrapping_mul(1099511628211);
            }
        }
        h
    }

    #[test]
    fn policy_enforces_size_and_redo_signature() {
        let disabled = RoiUndoQueuePolicy::new(0, true);
        assert!(!disabled.is_enabled());
        let active = RoiUndoQueuePolicy::new(2, true);
        assert!(active.is_enabled());
        assert!(!active.drops_oldest(2));
        assert!(active.drops_oldest(3));
        assert!(RoiUndoQueuePolicy::redo_still_applies(None, 42));
        assert!(RoiUndoQueuePolicy::redo_still_applies(Some(42), 42));
        assert!(!RoiUndoQueuePolicy::redo_still_applies(Some(42), 99));
    }

    #[test]
    fn empty_batch_leaves_undo_and_redo_untouched() {
        let mut map: HashMap<u32, Vec<i32>> = HashMap::new();
        let mut stack = RoiUndoStack::new(RoiUndoQueuePolicy::new(8, true));

        // Edit 1 on slice 1.
        map.insert(1, vec![10]);
        stack.push_batch(vec![(1, vec![], vec![10])]);
        assert_eq!(stack.undo_len(), 1);

        // Undo Edit 1 -> redo has 1 item.
        stack.undo(&mut map, sig);
        assert_eq!(stack.undo_len(), 0);
        assert_eq!(stack.redo_len(), 1);

        // Empty batch must NOT clear redo or push onto undo.
        stack.push_batch(vec![]);
        assert_eq!(stack.undo_len(), 0);
        assert_eq!(stack.redo_len(), 1);
        assert!(stack.can_redo(sig(&map)));
    }

    #[test]
    fn multi_slice_batch_undoes_and_redoes_atomically_in_one_step() {
        let mut map: HashMap<u32, Vec<i32>> = HashMap::new();
        map.insert(0, vec![1]);
        map.insert(4, vec![5]);
        let mut stack = RoiUndoStack::new(RoiUndoQueuePolicy::new(4, true));

        // Interpolate slices 1, 2, 3 in one atomic batch.
        let batch = vec![
            (1, vec![], vec![2]),
            (2, vec![], vec![3]),
            (3, vec![], vec![4]),
        ];
        map.insert(1, vec![2]);
        map.insert(2, vec![3]);
        map.insert(3, vec![4]);
        stack.push_batch(batch);
        assert_eq!(stack.undo_len(), 1);

        // One undo removes all 3 interpolated slices at once.
        let touched = stack.undo(&mut map, sig).unwrap();
        assert_eq!(touched, vec![1, 2, 3]);
        assert_eq!(map.len(), 2);
        assert!(!map.contains_key(&1) && !map.contains_key(&2) && !map.contains_key(&3));

        // One redo restores all 3 slices at once.
        let redone = stack.redo(&mut map, sig).unwrap();
        assert_eq!(redone, vec![1, 2, 3]);
        assert_eq!(map.get(&2), Some(&vec![3]));

        // External mutation after undo invalidates redo.
        stack.undo(&mut map, sig);
        map.insert(9, vec![99]);
        assert!(!stack.can_redo(sig(&map)));
        assert!(stack.redo(&mut map, sig).is_none());
    }
}
