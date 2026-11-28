//! The SDK's read boundary: what a capability callee may look at.
//!
//! A query callee receives a [`StoreSet`] by value. It is a read-only façade
//! over the substrate's module stores — the store stays the single owner of its
//! data, and the boundary is the method list here: a callee cannot reach a
//! store it was not given, and every method returns `&` or a copy.
//!
//! Widening the boundary is a deliberate edit to this file, reviewed like any
//! other API change (proposal §8.4: a hook does not get the whole world).
//!
//! Ownership: the substrate outlives the call, `StoreSet` never does.

use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::miner::{CargoBale, Miner, MinerState};
use crate::sim::world::ObjectSubstrate;

/// The read view a capability call may use, borrowed for one call.
///
/// `Copy`: it is one reference, so a callee passes it on without ceremony.
#[derive(Clone, Copy)]
pub struct StoreSet<'a> {
    substrate: &'a ObjectSubstrate,
}

impl<'a> StoreSet<'a> {
    /// Borrow the substrate's module stores for one call.
    pub fn new(substrate: &'a ObjectSubstrate) -> Self {
        Self { substrate }
    }

    /// The entity store (stable id → object). Whole-store access is here
    /// because a query often has to answer "which entities satisfy X"; the
    /// store's own API decides what that means.
    pub fn entities(&self) -> &'a EntityStore {
        &self.substrate.entities
    }

    /// One entity by stable id.
    pub fn entity(&self, stable_id: u64) -> Option<&'a GameEntity> {
        self.substrate.entities.get(stable_id)
    }

    /// The type's `Harvester=` (`+0xE0E`).
    pub fn is_harvester(&self, stable_id: u64) -> bool {
        self.substrate.is_harvester(stable_id)
    }

    /// The Harvest FSM cursor of record for one entity's miner row.
    pub fn miner_state(&self, stable_id: u64) -> Option<MinerState> {
        self.substrate.miner_state(stable_id)
    }

    /// One miner row by stable id, when the entity is a harvester.
    pub fn miner_row(&self, stable_id: u64) -> Option<&'a Miner> {
        self.substrate.miner_store().get(stable_id)
    }

    /// The whole bales in this object's Storage (Techno `+0x33C`).
    pub fn storage_bales(&self, stable_id: u64) -> &'a [CargoBale] {
        self.substrate.storage_bales(stable_id)
    }
}

impl ObjectSubstrate {
    /// The read boundary over this substrate's module stores.
    pub fn store_set(&self) -> StoreSet<'_> {
        StoreSet::new(self)
    }
}
