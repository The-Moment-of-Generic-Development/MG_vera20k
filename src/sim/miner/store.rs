//! The miner module's state: the harvest loop latches, cargo and dock state the
//! module owns, plus its capability registration.
//!
//! The row itself is the module table's (`ModuleRows::miner`, E44): one
//! `Miner` per harvester, restored with the substrate instead of a per-frame
//! mirror. This file is the module's face over it — the `miner.status`
//! capability and the release hook, which drops the row before the entity
//! leaves the store.
//!
//! Module face (ModuleTrail-proposal v2, M2): the module publishes one
//! capability over its row — `miner.status`, called by name with a plain `fn`
//! pointer. No `Any` and no manager table: the answer's type crosses the
//! boundary as a [`MinerStatusView`].
//!
//! Storage is the shared dense pool (§2.5.1): rows sit in one array, lookups
//! go through the id table, and freeing a row lets the next insert reuse its
//! slot under a fresh generation. Slot order is not authority — the frame
//! reaches rows by id — and writes never draw.

use crate::sim::miner::{MinerKind, MinerState};
use crate::sim::mod_api::{CallResult, Callee, ModuleRegistrar, QueryCtx, ReflectValue, Reflected};

/// The capability name the miner module publishes.
pub const STATUS_CAPABILITY: &str = "miner.status";

/// The answer to `miner.status`: a copy of the row's drawing and bookkeeping
/// facts, so a caller outside the module never holds a borrow of the row.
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

/// The miner module's cold-path registration: one named capability and the
/// release hook that drops the row (§2.5.3).
pub(crate) fn register_miner_sdk(reg: &mut ModuleRegistrar<'_>) {
    reg.provide(STATUS_CAPABILITY, Callee::Query(miner_status));
    reg.lifecycle(crate::sim::mod_api::LifecycleCaps::release(release_miner));
}

/// Release hook: the entity is `Releasing` and its row still exists, so drop
/// the row (and its bit) before the entity leaves the store.
pub(crate) fn release_miner(ctx: &mut crate::sim::mod_api::ReleaseCtx<'_>) {
    ctx.remove_miner();
}
