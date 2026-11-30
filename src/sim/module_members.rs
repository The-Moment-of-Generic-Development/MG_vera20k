//! The dense side table of the module bitmap (Plan §2.5.1, §2.5.7).
//!
//! The bitmap on the entity decides membership; this table is a derived index
//! that answers "which entities carry module N" without scanning the store. One
//! bucket per module index, ordered by [`SlotRef`] — `(class, slot)` — so a walk
//! visits its members in storage order, the order a module step reads rows
//! (§2.5.7). [`ModuleMembers::ids`] is derived from that same order, so an
//! existing caller that keys by stable id keeps one slice per bucket.
//!
//! A slot belongs to the store, and a bit can be stamped before the store has
//! the row: construction stamps a local `GameEntity` and inserts it afterwards.
//! A membership whose slot is not known yet therefore waits in the bucket's
//! `unplaced` list instead of panicking; [`ModuleMembers::adopt`] places it once
//! the store answers. [`ModuleMembers::ids`] names only placed members, and the
//! substrate's walks resolve the unplaced ones through
//! `EntityStore::slot_ref_of` and merge them into storage order.
//!
//! Three write rules keep it equal to the bitmap:
//! - an installer records a bit ([crate::sim::module_rows::ModuleRows::members]
//!   and the `note_*` paths),
//! - a stamp rewrites a whole mask ([Self::restamp]),
//! - a leaving entity is forgotten ([Self::forget]).
//!
//! It is never saved or hashed: a load recomputes every mask from the type
//! declarations and the module rows, and rebuilds the buckets from those
//! (`ObjectSubstrate::renote_moved_module_bits`).

use std::collections::HashMap;

use crate::sim::entity_layout::ModuleIndex;
use crate::sim::entity_layout_class::SlotRef;

/// The bitmap has 64 bits, so there are at most 64 module rows.
const MODULE_SLOTS: usize = 64;

/// One module's members: placed rows in storage order, their derived ids, and
/// the ids whose slot the store had not given when the bit was noted.
#[derive(Debug, Clone, Default)]
struct Bucket {
    /// `(slot, id)` ascending by `(class, slot)`: the order a walk visits.
    rows: Vec<(SlotRef, u64)>,
    /// [`Bucket::rows`]' ids, parallel to it, so a caller indexes by stable id.
    ids: Vec<u64>,
    /// Members noted before the store held a row for them (a constructor's
    /// local entity). [`ModuleMembers::adopt`] moves them into `rows`.
    unplaced: Vec<u64>,
}

/// The bits this table indexes for one id, plus where its row sits when known.
#[derive(Debug, Clone, Copy, Default)]
struct Entry {
    bits: u64,
    slot: Option<SlotRef>,
}

/// Insert one placed member at its `(class, slot)` position.
fn insert_placed(bucket: &mut Bucket, slot: SlotRef, id: u64) {
    debug_assert!(
        !bucket.ids.contains(&id),
        "member {id} already sits in this bucket"
    );
    let at = bucket
        .rows
        .binary_search_by_key(&slot, |&(probe, _)| probe)
        .unwrap_or_else(|at| at);
    bucket.rows.insert(at, (slot, id));
    bucket.ids.insert(at, id);
}

/// Take a member out of either list; `false` when it was in neither.
fn remove_member(bucket: &mut Bucket, id: u64) -> bool {
    let removed = match bucket.ids.iter().position(|&probe| probe == id) {
        Some(at) => {
            bucket.rows.remove(at);
            bucket.ids.remove(at);
            true
        }
        None => false,
    };
    let before = bucket.unplaced.len();
    bucket.unplaced.retain(|&probe| probe != id);
    removed || bucket.unplaced.len() != before
}

/// Per-module member buckets, plus the mask each indexed id carries.
#[derive(Debug, Clone, Default)]
pub(crate) struct ModuleMembers {
    /// `buckets[index]`: the entities carrying module `index`.
    buckets: Vec<Bucket>,
    /// Each indexed id's bits, so a stamp applies only the delta and a forget
    /// knows which buckets to touch without probing all 64. An id stays here
    /// while it holds a bit, placed or not.
    entries: HashMap<u64, Entry>,
}

impl ModuleMembers {
    /// The placed ids carrying `module`, in storage order.
    ///
    /// An unplaced id (its row is not in the store yet) is not here: it has no
    /// slot to order by. `ObjectSubstrate::ids_with_module` merges those in.
    pub(crate) fn ids(&self, module: ModuleIndex) -> &[u64] {
        self.buckets
            .get(module.get() as usize)
            .map_or(&[], |bucket| bucket.ids.as_slice())
    }

    /// The `(slot, id)` rows carrying `module`, ascending by `(class, slot)`.
    pub(crate) fn rows(&self, module: ModuleIndex) -> &[(SlotRef, u64)] {
        self.buckets
            .get(module.get() as usize)
            .map_or(&[], |bucket| bucket.rows.as_slice())
    }

    /// The ids carrying `module` whose slot the store had not given when the
    /// bit was noted (a constructor stamps its local entity before insertion).
    pub(crate) fn unplaced(&self, module: ModuleIndex) -> &[u64] {
        self.buckets
            .get(module.get() as usize)
            .map_or(&[], |bucket| bucket.unplaced.as_slice())
    }

    /// Whether `id` is a member of `module`, placed or waiting for its slot.
    pub(crate) fn contains(&self, module: ModuleIndex, id: u64) -> bool {
        self.buckets
            .get(module.get() as usize)
            .is_some_and(|bucket| bucket.ids.contains(&id) || bucket.unplaced.contains(&id))
    }

    /// The bits this table indexes for `id` (0 when it carries none).
    pub(crate) fn mask(&self, id: u64) -> u64 {
        self.entries.get(&id).map_or(0, |entry| entry.bits)
    }

    /// Record that `id` now carries (`present`) or no longer carries
    /// `module`'s bit.
    ///
    /// A bit stamped for an id the store does not hold yet goes to the bucket's
    /// unplaced list: construction notes the bit on a local entity, which is
    /// inserted after the stamp, so only a later [`Self::adopt`] can name its
    /// slot. The mask records the bit either way, so the frame gate still sees
    /// one truth.
    pub(crate) fn note(&mut self, id: u64, module: ModuleIndex, present: bool) {
        let index = module.get() as usize;
        if self.buckets.len() <= index {
            self.buckets.resize_with(MODULE_SLOTS, Bucket::default);
        }
        let bit = 1u64 << module.get();
        if (self.mask(id) & bit != 0) == present {
            // Already in the state the caller names: no write, no cost.
            return;
        }
        let entry = self.entries.entry(id).or_default();
        let slot = entry.slot;
        if present {
            entry.bits |= bit;
        } else {
            entry.bits &= !bit;
        }
        let bucket = &mut self.buckets[index];
        if present {
            match slot {
                Some(slot) => insert_placed(bucket, slot, id),
                None => {
                    if !bucket.unplaced.contains(&id) {
                        bucket.unplaced.push(id);
                    }
                }
            }
        } else {
            remove_member(bucket, id);
            if self.entries.get(&id).is_some_and(|entry| entry.bits == 0) {
                self.entries.remove(&id);
            }
        }
    }

    /// Record where the store put `id`, placing every membership it already
    /// holds at that slot. `None` forgets the placement (the store has no row
    /// for the id, or its slot moved), so the memberships wait in `unplaced`.
    pub(crate) fn adopt(&mut self, id: u64, slot: Option<SlotRef>) {
        let bits = match self.entries.get_mut(&id) {
            Some(entry) => {
                if entry.slot == slot {
                    return;
                }
                entry.slot = slot;
                entry.bits
            }
            None => return,
        };
        if bits == 0 {
            return;
        }
        for index in 0..MODULE_SLOTS {
            if bits & (1u64 << index) == 0 {
                continue;
            }
            let bucket = &mut self.buckets[index];
            remove_member(bucket, id);
            match slot {
                Some(slot) => insert_placed(bucket, slot, id),
                None => bucket.unplaced.push(id),
            }
        }
    }

    /// Make `id`'s membership exactly `bits`: a stamp rewrites the whole mask,
    /// so only the bits that changed move a bucket.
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

    /// Drop `id` from every bucket: the entity is leaving the store, so
    /// nothing may walk it as a module owner.
    pub(crate) fn forget(&mut self, id: u64) {
        let Some(entry) = self.entries.remove(&id) else {
            return;
        };
        for index in 0..MODULE_SLOTS {
            if entry.bits & (1u64 << index) == 0 {
                continue;
            }
            remove_member(&mut self.buckets[index], id);
        }
    }

    /// Recompute every bucket from the entities' bitmaps, in storage order:
    /// the load path after the types and the rows re-named their bits.
    ///
    /// The store's own index answers each entity's slot, so a rebuild lands in
    /// the `(class, slot)` order a live walk produces, not the id order the
    /// store iterates.
    pub(crate) fn rebuild(&mut self, entities: &crate::sim::entity_store::EntityStore) {
        self.clear();
        let mut indexed: Vec<(SlotRef, u64, u64)> = Vec::new();
        for (id, entity) in entities.iter_sorted() {
            let bits = entity.modules.bits();
            if bits == 0 {
                continue;
            }
            let Some(slot) = entities.slot_ref_of(id) else {
                continue;
            };
            indexed.push((slot, id, bits));
        }
        indexed.sort_unstable_by_key(|&(slot, _, _)| slot);
        for (slot, id, bits) in indexed {
            self.entries.insert(
                id,
                Entry {
                    bits,
                    slot: Some(slot),
                },
            );
            for index in 0..MODULE_SLOTS {
                if bits & (1u64 << index) != 0 {
                    insert_placed(&mut self.buckets[index], slot, id);
                }
            }
        }
    }

    /// Empty every bucket, keeping the 64 buckets allocated.
    pub(crate) fn clear(&mut self) {
        self.buckets.clear();
        self.buckets.resize_with(MODULE_SLOTS, Bucket::default);
        self.entries.clear();
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::sim::entity_layout::BuiltinModule;
    use crate::sim::entity_layout_class::EntityLayoutClass;
    use crate::sim::entity_store::EntityStore;
    use crate::sim::game_entity::GameEntity;

    fn index(value: u8) -> ModuleIndex {
        ModuleIndex::from_u8(value)
    }

    fn slot(class: EntityLayoutClass, slot: u32) -> SlotRef {
        SlotRef { class, slot }
    }

    /// Note `id` for `module` knowing where the store put it.
    fn noted(members: &mut ModuleMembers, id: u64, at: SlotRef, module: u8) {
        // Note first: `adopt` holds no entry for an id the table has not seen.
        members.note(id, index(module), true);
        members.adopt(id, Some(at));
    }

    #[test]
    fn a_note_keeps_each_bucket_in_storage_order_and_the_mask_in_step() {
        let mut members = ModuleMembers::default();
        // The ids do not follow the slots: a walk must follow `(class, slot)`.
        noted(&mut members, 9, slot(EntityLayoutClass::Unit, 5), 2);
        noted(&mut members, 2, slot(EntityLayoutClass::Infantry, 9), 2);
        noted(&mut members, 5, slot(EntityLayoutClass::Unit, 2), 2);
        noted(&mut members, 1, slot(EntityLayoutClass::Building, 1), 2);
        assert_eq!(
            members.ids(index(2)),
            [2, 5, 9, 1],
            "Infantry, then Unit by slot, then Building: class before slot"
        );
        assert_eq!(
            members.rows(index(2)),
            [
                (slot(EntityLayoutClass::Infantry, 9), 2),
                (slot(EntityLayoutClass::Unit, 2), 5),
                (slot(EntityLayoutClass::Unit, 5), 9),
                (slot(EntityLayoutClass::Building, 1), 1),
            ]
        );
        assert_eq!(members.mask(9), 1 << 2);
        // A repeated note changes nothing.
        members.note(5, index(2), true);
        assert_eq!(members.ids(index(2)), [2, 5, 9, 1]);
    }

    #[test]
    fn a_removal_leaves_the_rest_dense_and_in_storage_order() {
        let mut members = ModuleMembers::default();
        for (id, unit_slot) in [(1, 0), (2, 1), (3, 2), (4, 3)] {
            noted(
                &mut members,
                id,
                slot(EntityLayoutClass::Unit, unit_slot),
                0,
            );
            noted(
                &mut members,
                id,
                slot(EntityLayoutClass::Unit, unit_slot),
                3,
            );
        }
        members.note(2, index(0), false);
        members.note(3, index(3), false);
        assert_eq!(members.ids(index(0)), [1, 3, 4]);
        assert_eq!(members.ids(index(3)), [1, 2, 4]);
        assert_eq!(members.mask(2), 1 << 3, "only the lost bit left the mask");
        members.note(2, index(3), false);
        assert_eq!(members.mask(2), 0, "a cleared id leaves no entry");
        assert!(!members.contains(index(3), 2));
    }

    #[test]
    fn a_stamp_moves_only_the_bits_that_changed() {
        let mut members = ModuleMembers::default();
        noted(&mut members, 4, slot(EntityLayoutClass::Aircraft, 7), 0);
        noted(&mut members, 4, slot(EntityLayoutClass::Aircraft, 7), 1);
        // The new mask keeps bit 1, drops bit 0 and adds bit 5.
        members.restamp(4, 0b10_0010);
        assert_eq!(members.ids(index(0)), Vec::<u64>::new());
        assert_eq!(members.ids(index(1)), [4]);
        assert_eq!(members.ids(index(5)), [4]);
        assert_eq!(
            members.rows(index(5)),
            [(slot(EntityLayoutClass::Aircraft, 7), 4)]
        );
        assert_eq!(members.mask(4), 0b10_0010);
    }

    #[test]
    fn a_forget_takes_the_id_out_of_every_bucket() {
        let mut members = ModuleMembers::default();
        noted(&mut members, 6, slot(EntityLayoutClass::Unit, 0), 0);
        noted(&mut members, 6, slot(EntityLayoutClass::Unit, 0), 9);
        noted(&mut members, 8, slot(EntityLayoutClass::Unit, 1), 9);
        members.forget(6);
        assert!(members.ids(index(0)).is_empty());
        assert_eq!(members.ids(index(9)), [8]);
        assert_eq!(members.mask(6), 0);
        assert!(!members.contains(index(9), 6));
    }

    #[test]
    fn a_bit_stamped_before_the_row_waits_for_the_slot() {
        let mut members = ModuleMembers::default();
        // Construction stamps the local entity before the store inserts it.
        members.note(42, index(1), true);
        assert_eq!(members.mask(42), 1 << 1, "the mask records the bit at once");
        assert!(members.ids(index(1)).is_empty(), "no slot, no placed row");
        assert_eq!(members.unplaced(index(1)), [42]);
        // The store answers, so the door adopts the slot and the row is ordered.
        members.adopt(42, Some(slot(EntityLayoutClass::Unit, 3)));
        assert_eq!(members.ids(index(1)), [42]);
        assert!(members.unplaced(index(1)).is_empty());
        assert_eq!(
            members.rows(index(1)),
            [(slot(EntityLayoutClass::Unit, 3), 42)]
        );
        // A slot that moves forgets the placement rather than keeping a stale one.
        members.adopt(42, None);
        assert!(members.ids(index(1)).is_empty());
        assert_eq!(members.unplaced(index(1)), [42]);
    }

    #[test]
    fn a_rebuild_orders_by_slot_and_not_by_id() {
        let mut store = EntityStore::default();
        // Each class hands out its own locals in insertion order, so a row's
        // slot follows the class, not the id. The order below is read back from
        // the store: the property under test is that the rebuild sorts by
        // (class, slot) and not by id.
        for (id, category) in [
            (9, EntityCategory::Unit),
            (3, EntityCategory::Unit),
            (5, EntityCategory::Infantry),
        ] {
            let mut entity =
                GameEntity::test_default_of_category(id, "MTNK", "Americans", 10, 10, category);
            entity.note_module(BuiltinModule::Miner, true);
            store.insert(entity);
        }
        let mut members = ModuleMembers::default();
        members.rebuild(&store);
        let miner = BuiltinModule::Miner.index();
        let slot_of = |id: u64| store.slot_ref_of(id).expect("every row has a slot");
        let mut expected = [9u64, 3, 5];
        expected.sort_by_key(|id| (slot_of(*id).class.index(), slot_of(*id).slot));
        assert_eq!(
            members.ids(miner),
            expected,
            "the walk follows (class, slot), not id order"
        );
        assert_ne!(
            expected,
            [3, 5, 9],
            "and that is not the ascending id order"
        );
        let rows: Vec<(SlotRef, u64)> = expected.iter().map(|id| (slot_of(*id), *id)).collect();
        assert_eq!(
            members.rows(miner),
            rows,
            "each member carries the slot it sits in"
        );
        assert_eq!(members.mask(9), 1 << miner.get());
    }
}
