//! The miner module's state table (P1 pilot: module state outside the entity).
//!
//! `MinerStore` holds the [`Miner`] state of every entity whose `ModuleBits`
//! carry the miner bit, keyed by stable id. Phase one of the migration
//! (docs/zh-CN/Plan.md §2.3) runs dual-track: the entity field stays the
//! write authority, the store mirrors it — the construction phase installs
//! a row, `commit_frame_tail` re-syncs the whole table once at end of frame
//! (so in-place mutations need no per-write sync point), and snapshot load
//! rebuilds rows from the deserialized field. Readers migrate onto these
//! APIs in the later slices; when the last one moves, the field, the mirror
//! and the rebuild go away.
//!
//! Determinism: `BTreeMap` iteration is id-ordered; writes never draw.

use std::collections::BTreeMap;

/// `stable_id → Miner` rows. Only entities with the miner bit hold a row.
/// Not serialized: the entity field is the save authority this slice;
/// snapshot load rebuilds rows via `sync_miner_store`.
#[derive(Debug, Default, Clone)]
pub(crate) struct MinerStore {
    rows: BTreeMap<u64, crate::sim::miner::Miner>,
}

// Reader APIs (get/get_mut/iter/remove) serve the next P1 slices; this
// slice only writes.
#[allow(dead_code)]
impl MinerStore {
    /// Install (or replace) one entity's miner state.
    pub(crate) fn install(&mut self, stable_id: u64, miner: crate::sim::miner::Miner) {
        self.rows.insert(stable_id, miner);
    }

    /// Remove one entity's row. Dropping the entity drops its row with it.
    pub(crate) fn remove(&mut self, stable_id: u64) {
        self.rows.remove(&stable_id);
    }

    /// Read one entity's miner state.
    pub(crate) fn get(&self, stable_id: u64) -> Option<&crate::sim::miner::Miner> {
        self.rows.get(&stable_id)
    }

    /// Mutate one entity's miner state.
    pub(crate) fn get_mut(&mut self, stable_id: u64) -> Option<&mut crate::sim::miner::Miner> {
        self.rows.get_mut(&stable_id)
    }

    /// All rows, in stable-id order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (u64, &crate::sim::miner::Miner)> {
        self.rows.iter().map(|(id, miner)| (*id, miner))
    }

    /// Dual-track rebuild: mirror the authoritative entity fields into rows.
    /// Snapshot load calls this once, after the entity store deserializes.
    pub(crate) fn sync_miner_store(&mut self, entities: &crate::sim::entity_store::EntityStore) {
        self.rows.clear();
        for (stable_id, entity) in entities.iter_sorted() {
            if let Some(miner) = entity.miner.as_deref() {
                self.rows.insert(stable_id, miner.clone());
            }
        }
    }
}
