//! The dense side table of the module bitmap (Plan §2.5.1).
//!
//! The bitmap on the entity decides membership; this table is a derived index
//! that answers "which ids carry module N" without scanning the store. One list
//! per module index, ascending by id, so a walk is deterministic and a load
//! rebuild lands in the same order a live construction produced.
//!
//! Three write rules keep it equal to the bitmap:
//! - an installer records a bit ([crate::sim::module_rows::ModuleRows::members]
//!   and the `note_*` paths),
//! - a stamp rewrites a whole mask ([Self::restamp]),
//! - a leaving entity is forgotten ([Self::forget]).
//!
//! It is never saved or hashed: a load recomputes every mask from the type
//! declarations and the module rows, and rebuilds the lists from those
//! (`ObjectSubstrate::renote_moved_module_bits`).

use std::collections::HashMap;

use crate::sim::entity_layout::ModuleIndex;

/// The bitmap has 64 bits, so there are at most 64 module rows.
const MODULE_SLOTS: usize = 64;

/// Per-module id lists, plus the mask each indexed id carries.
#[derive(Debug, Clone, Default)]
pub(crate) struct ModuleMembers {
    /// `ids[index]`: the ids carrying module `index`, ascending.
    ids: Vec<Vec<u64>>,
    /// Each indexed id's bits, so a stamp applies only the delta and a forget
    /// knows which lists to touch without probing all 64.
    masks: HashMap<u64, u64>,
}

impl ModuleMembers {
    /// The ids carrying `module`, ascending.
    pub(crate) fn ids(&self, module: ModuleIndex) -> &[u64] {
        self.ids
            .get(module.get() as usize)
            .map_or(&[], Vec::as_slice)
    }

    /// The bits this table indexes for `id` (0 when it carries none).
    pub(crate) fn mask(&self, id: u64) -> u64 {
        self.masks.get(&id).copied().unwrap_or(0)
    }

    /// Record that `id` now carries (`present`) or no longer carries
    /// `module`'s bit.
    pub(crate) fn note(&mut self, id: u64, module: ModuleIndex, present: bool) {
        let index = module.get() as usize;
        if self.ids.len() <= index {
            self.ids.resize_with(MODULE_SLOTS, Vec::new);
        }
        let bit = 1u64 << module.get();
        let list = &mut self.ids[index];
        match (present, list.binary_search(&id)) {
            (true, Err(at)) => {
                list.insert(at, id);
                *self.masks.entry(id).or_insert(0) |= bit;
            }
            (false, Ok(at)) => {
                list.remove(at);
                let emptied = match self.masks.get_mut(&id) {
                    Some(mask) => {
                        *mask &= !bit;
                        *mask == 0
                    }
                    None => false,
                };
                if emptied {
                    self.masks.remove(&id);
                }
            }
            // Already in the state the caller names: no write, no cost.
            _ => {}
        }
    }

    /// Make `id`'s membership exactly `bits`: a stamp rewrites the whole mask,
    /// so only the bits that changed move a list.
    pub(crate) fn restamp(&mut self, id: u64, bits: u64) {
        let changed = self.mask(id) ^ bits;
        if changed == 0 {
            return;
        }
        for index in 0..MODULE_SLOTS {
            if changed & (1u64 << index) == 0 {
                continue;
            }
            self.note(
                id,
                ModuleIndex::from_u8(index as u8),
                bits & (1u64 << index) != 0,
            );
        }
    }

    /// Drop `id` from every list it is in: the entity is leaving the store, so
    /// nothing may walk it as a module owner.
    pub(crate) fn forget(&mut self, id: u64) {
        let Some(mask) = self.masks.remove(&id) else {
            return;
        };
        for index in 0..MODULE_SLOTS {
            if mask & (1u64 << index) == 0 {
                continue;
            }
            let list = &mut self.ids[index];
            if let Ok(at) = list.binary_search(&id) {
                list.remove(at);
            }
        }
    }

    /// Recompute every list from the entities' bitmaps, in ascending id order:
    /// the load path after the types and the rows re-named their bits.
    pub(crate) fn rebuild(&mut self, entities: &crate::sim::entity_store::EntityStore) {
        self.clear();
        for (id, entity) in entities.iter_sorted() {
            let bits = entity.modules.bits();
            if bits == 0 {
                continue;
            }
            for index in 0..MODULE_SLOTS {
                if bits & (1u64 << index) != 0 {
                    self.ids[index].push(id);
                }
            }
            self.masks.insert(id, bits);
        }
    }

    /// Empty every list, keeping the 64 buckets allocated.
    pub(crate) fn clear(&mut self) {
        self.ids.clear();
        self.ids.resize_with(MODULE_SLOTS, Vec::new);
        self.masks.clear();
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;

    fn index(value: u8) -> ModuleIndex {
        ModuleIndex::from_u8(value)
    }

    #[test]
    fn a_note_keeps_each_list_ascending_and_the_mask_in_step() {
        let mut members = ModuleMembers::default();
        for id in [7, 3, 5, 9] {
            members.note(id, index(2), true);
        }
        assert_eq!(members.ids(index(2)), [3, 5, 7, 9]);
        assert_eq!(members.mask(7), 1 << 2);
        // A repeated note changes nothing.
        members.note(5, index(2), true);
        assert_eq!(members.ids(index(2)), [3, 5, 7, 9]);
    }

    #[test]
    fn a_removal_leaves_the_rest_dense_and_ascending() {
        let mut members = ModuleMembers::default();
        for id in [1, 2, 3, 4] {
            members.note(id, index(0), true);
            members.note(id, index(3), true);
        }
        members.note(2, index(0), false);
        members.note(3, index(3), false);
        assert_eq!(members.ids(index(0)), [1, 3, 4]);
        assert_eq!(members.ids(index(3)), [1, 2, 4]);
        assert_eq!(members.mask(2), 1 << 3, "only the lost bit left the mask");
        members.note(2, index(3), false);
        assert_eq!(members.mask(2), 0, "a cleared id leaves no entry");
    }

    #[test]
    fn a_stamp_moves_only_the_bits_that_changed() {
        let mut members = ModuleMembers::default();
        members.note(4, index(0), true);
        members.note(4, index(1), true);
        // The new mask keeps bit 1, drops bit 0 and adds bit 5.
        members.restamp(4, 0b10_0010);
        assert_eq!(members.ids(index(0)), Vec::<u64>::new());
        assert_eq!(members.ids(index(1)), [4]);
        assert_eq!(members.ids(index(5)), [4]);
        assert_eq!(members.mask(4), 0b10_0010);
    }

    #[test]
    fn a_forget_takes_the_id_out_of_every_list() {
        let mut members = ModuleMembers::default();
        members.note(6, index(0), true);
        members.note(6, index(9), true);
        members.note(8, index(9), true);
        members.forget(6);
        assert!(members.ids(index(0)).is_empty());
        assert_eq!(members.ids(index(9)), [8]);
        assert_eq!(members.mask(6), 0);
        members.forget(6);
    }
}
