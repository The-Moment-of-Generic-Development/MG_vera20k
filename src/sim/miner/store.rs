//! The miner module's state table: the `id → Miner` rows the harvest, dock
//! and unload paths read, plus the module's capability registration.
//!
//! P1 pilot (docs/zh-CN/Plan.md §2.3). The `GameEntity::miner` field is still
//! the save authority this slice: `sync_miner_store` rebuilds the rows from
//! it once per frame, and every writer installs a row alongside the field.
//! The field's production readers are gone (slice 2), so deleting the field
//! retires the dual track.
//!
//! Module face (ModuleTrail-proposal v2, M2): the store is the miner module's
//! state, and the module publishes one capability over it — `miner.status`,
//! called by name with a plain `fn` pointer. No `Any` and no manager table:
//! the answer's type crosses the boundary as a [`MinerStatusView`].
//!
//! Determinism: `BTreeMap` iteration is id-ordered; writes never draw.

use std::collections::BTreeMap;

use crate::sim::miner::{Miner, MinerKind, MinerState};
use crate::sim::sdk::{CallResult, Callee, ModuleRegistrar, QueryCtx, ReflectValue, Reflected};

/// The capability name the miner module publishes.
pub const STATUS_CAPABILITY: &str = "miner.status";

/// The answer to `miner.status`: a copy of the row's drawing and bookkeeping
/// facts, so a caller outside the module never holds a borrow of the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinerStatusView {
    /// The Harvest FSM cursor of record.
    pub state: MinerState,
    /// Which kind of miner this is.
    pub kind: MinerKind,
    /// Bales currently in the hold.
    pub cargo: u32,
    /// Bale capacity.
    pub capacity: u16,
    /// Whether the harvest cycle is running.
    pub harvesting: bool,
}

impl Reflected for MinerStatusView {
    const TYPE_NAME: &'static str = "miner.status";
}

/// `miner.status` callee: one row's status, or `Declined` when the entity is
/// not a harvester.
fn miner_status(ctx: QueryCtx<'_>) -> CallResult {
    let stable_id = ctx.args.entity;
    let Some(miner) = ctx.stores.miner_row(stable_id) else {
        return CallResult::Declined;
    };
    CallResult::Value(ReflectValue::of(MinerStatusView {
        state: ctx
            .stores
            .miner_state(stable_id)
            .unwrap_or(MinerState::SearchOre),
        kind: miner.kind(),
        cargo: miner.cargo().len() as u32,
        capacity: miner.capacity_bales(),
        harvesting: miner.harvesting(),
    }))
}

/// The miner module's cold-path registration: one named capability.
pub(crate) fn register_miner_sdk(reg: &mut ModuleRegistrar<'_>) {
    reg.provide(STATUS_CAPABILITY, Callee::Query(miner_status));
}

/// `stable_id → Miner` rows. Only entities with a miner row hold one.
/// Not serialized: the entity field is the save authority this slice;
/// snapshot load rebuilds rows via `sync_miner_store`.
///
/// `pub` so the client crate's presentation can read drawing facts through the
/// substrate face; mutation stays crate-internal.
#[derive(Debug, Default, Clone)]
pub struct MinerStore {
    rows: BTreeMap<u64, Miner>,
}

impl MinerStore {
    /// Install (or replace) one entity's miner state.
    pub(crate) fn install(&mut self, stable_id: u64, miner: Miner) {
        self.rows.insert(stable_id, miner);
    }

    /// Remove one entity's row. Dropping the entity drops its row with it.
    pub(crate) fn remove(&mut self, stable_id: u64) {
        self.rows.remove(&stable_id);
    }

    /// Read one entity's miner state.
    pub fn get(&self, stable_id: u64) -> Option<&Miner> {
        self.rows.get(&stable_id)
    }

    /// Mutate one entity's miner state.
    pub(crate) fn get_mut(&mut self, stable_id: u64) -> Option<&mut Miner> {
        self.rows.get_mut(&stable_id)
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
