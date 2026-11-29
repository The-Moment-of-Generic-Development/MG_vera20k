//! The shared construction-hook context.
//!
//! Native phases and external-module construct hooks receive the same view
//! of the world and the entity under construction; no phase sees another
//! phase's locals. The type lives here (not in `construction_phases`) so
//! `sim::external_modules` can name the hook signature without reaching
//! into the phase table.

use super::construction::ComponentOrigin;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::miner::MinerStore;
use crate::sim::module_rows::ModuleRows;
use crate::sim::scenario_session::ScenarioSession;

/// Everything one construction phase or external construct hook needs.
/// The driver owns the entity and hands each pass the same view.
pub(crate) struct InstallCtx<'a> {
    pub(crate) interner: &'a mut StringInterner,
    pub(crate) session: &'a ScenarioSession,
    pub(crate) houses: &'a Houses,
    pub(crate) ge: &'a mut GameEntity,
    pub(crate) obj: Option<&'a crate::rules::object_type::ObjectType>,
    pub(crate) rules: &'a RuleSet,
    pub(crate) origin: ComponentOrigin,
    /// The miner module table (P1 dual-track): phases that write miner
    /// state mirror into it; the entity field remains the readers'
    /// authority until the store slice completes.
    pub(crate) miner_store: &'a mut MinerStore,
    /// The module table's rows (E30+): a phase that installs a row-bearing
    /// module writes it here, and the row records its own bit.
    pub(crate) module_rows: &'a mut ModuleRows,
}

impl InstallCtx<'_> {
    pub(crate) fn category(&self) -> crate::map::entities::EntityCategory {
        self.ge.category()
    }

    pub(crate) fn frame(&self) -> u32 {
        self.session.binary_frame()
    }

    /// Installs a recoil row (or removes it for a disabled type) through the
    /// module table's owner, which also records the module bit.
    pub(crate) fn install_voxel_recoil(&mut self, config: crate::rules::recoil::RecoilConfig) {
        crate::sim::module_rows::install_voxel_recoil_row(self.module_rows, self.ge, config);
    }
}
