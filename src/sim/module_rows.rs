//! Builtin module rows (docs/zh-CN/Plan.md §2.5.1).
//!
//! The bit is the module's index; the payload is a row in that module's dense
//! pool, keyed by the entity's stable id. Installing or removing one owns both
//! at once — a row without its bit, or a bit without its row, is the defect the
//! gate in `debug_check_module_rows` looks for — so callers go through these
//! owners instead of touching `GameEntity::note_module` themselves.
//!
//! `behind_anim`, `ares_super`, `voxel_recoil`, `damage_fires` and
//! `low_bridge_tube` are the builtin payloads moved here so far.
//! The rest still live as `GameEntity` fields until their own move; a module
//! keeps a field and a row at the same time only while that move is in progress.

use std::hash::Hash;

use crate::rules::recoil::{RecoilConfig, RecoilControl};
use crate::sim::anim_class::{AnimId, DamageFires};
use crate::sim::entity_layout::BuiltinModule;
use crate::sim::module_pool::ModulePool;
use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
use crate::sim::world::ObjectSubstrate;

/// The per-match builtin module row tables, one pool per module.
///
/// Serialized with the substrate: an installed row is state (a behind
/// animation is playing on the map), so a save restores it rather than
/// rebuilding it from the entity's fields.
/// Ares TechnoExt::SuperWeapon (+0xA0) and SuperTarget (+0xA4) on one row:
/// a cannon that began firing and the cell its Super aimed it at are one
/// installation, so the module's bit covers both stores.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresSuperRow {
    pub(crate) origin: Option<crate::sim::hunter_seeker::AttachedSuper>,
    pub(crate) target: Option<(u16, u16)>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct ModuleRows {
    #[serde(default)]
    pub(crate) behind_anim: ModulePool<AnimId>,
    #[serde(default)]
    pub(crate) ares_super: ModulePool<AresSuperRow>,
    /// Presentation-only recoil, saved for visual continuity and excluded from
    /// the state hash (see `VoxelRecoil`).
    #[serde(default)]
    pub(crate) voxel_recoil: ModulePool<VoxelRecoil>,
    /// A building's damage-fire transition cache and eight Anim slots
    /// (`BuildingClass+0x5E8`, `+0x5C8..+0x5E4`), installed on the first damaged
    /// pass and kept until the entity leaves the store.
    #[serde(default)]
    pub(crate) damage_fires: ModulePool<DamageFires>,
    /// Foot's held tube (`FootClass+0x684`): the truncated byte, cursor and
    /// target while it is inside a tube, installed at entry and retired at exit.
    #[serde(default)]
    pub(crate) low_bridge_tube: ModulePool<LowBridgeTubeMovementState>,
}

impl ObjectSubstrate {
    /// The behind animation `id` shows, if it has one.
    pub(crate) fn behind_anim(&self, id: u64) -> Option<AnimId> {
        self.module_rows.behind_anim.get(id).copied()
    }

    /// Attach a behind animation to `id`. The row and its bit move together:
    /// the bit is what a module probe, the frame gate and the saved manifest
    /// read, so an installed row that left it clear would answer both ways.
    pub(crate) fn install_behind_anim(&mut self, id: u64, anim: AnimId) {
        if self.entities.get(id).is_none() {
            return;
        }
        self.note_behind_anim_row(id, true);
        self.module_rows.behind_anim.insert(id, anim);
    }

    /// Clear the behind animation only when it is the one `anim` names: an
    /// expired animation that already made way for a new one leaves that one.
    pub(crate) fn expire_behind_anim(&mut self, id: u64, anim: AnimId) {
        if self.behind_anim(id) == Some(anim) {
            self.take_behind_anim(id);
        }
    }

    /// Remove and return the behind animation, clearing its bit with the row.
    pub(crate) fn take_behind_anim(&mut self, id: u64) -> Option<AnimId> {
        let anim = self.module_rows.behind_anim.remove(id)?;
        self.note_behind_anim_row(id, false);
        Some(anim)
    }

    fn note_behind_anim_row(&mut self, id: u64, installed: bool) {
        if let Some(entity) = self.entities.get_mut(id) {
            entity.note_module(BuiltinModule::BehindAnim, installed);
        }
    }

    /// The Ares attached-super row `id` carries, if any.
    pub(crate) fn ares_super(&self, id: u64) -> Option<AresSuperRow> {
        self.module_rows.ares_super.get(id).copied()
    }

    /// Ares TechnoExt::SuperWeapon (+0xA0): the Super attached to this Techno.
    pub(crate) fn ares_super_weapon(
        &self,
        id: u64,
    ) -> Option<crate::sim::hunter_seeker::AttachedSuper> {
        self.ares_super(id).and_then(|row| row.origin)
    }

    /// Ares TechnoExt::SuperTarget (+0xA4): the cell a cannon's Super aimed at.
    pub(crate) fn ares_super_target(&self, id: u64) -> Option<(u16, u16)> {
        self.ares_super(id).and_then(|row| row.target)
    }

    /// Record the attached Super, keeping any aimed cell on the same row.
    pub(crate) fn set_ares_super_weapon(
        &mut self,
        id: u64,
        origin: crate::sim::hunter_seeker::AttachedSuper,
    ) {
        let mut row = self.ares_super(id).unwrap_or_default();
        row.origin = Some(origin);
        self.install_ares_super_row(id, row);
    }

    /// SW_EMPulse::Activate's two stores (10071245..1007126C).
    pub(crate) fn attach_ares_super_target(
        &mut self,
        id: u64,
        origin: crate::sim::hunter_seeker::AttachedSuper,
        target: Option<(u16, u16)>,
    ) {
        self.install_ares_super_row(
            id,
            AresSuperRow {
                origin: Some(origin),
                target,
            },
        );
    }

    fn install_ares_super_row(&mut self, id: u64, row: AresSuperRow) {
        if self.entities.get(id).is_none() {
            return;
        }
        self.note_ares_super_row(id, true);
        self.module_rows.ares_super.insert(id, row);
    }

    fn note_ares_super_row(&mut self, id: u64, installed: bool) {
        if let Some(entity) = self.entities.get_mut(id) {
            entity.note_module(BuiltinModule::AresSuper, installed);
        }
    }

    /// The recoil row `id` carries, if its type declared `TurretRecoil=`.
    pub(crate) fn voxel_recoil(&self, id: u64) -> Option<&VoxelRecoil> {
        self.module_rows.voxel_recoil.get(id)
    }

    /// Install (or clear) the recoil row a type's `TurretRecoil=` selects.
    ///
    /// InitManagers6F4277..6F42E3: the two native components exist exactly when
    /// the type enables them, so a disabled type carries no row and no bit.
    pub(crate) fn install_voxel_recoil(&mut self, id: u64, config: RecoilConfig) {
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        let Some(entity) = entities.get_mut(id) else {
            return;
        };
        install_voxel_recoil_row(module_rows, entity, config);
    }

    /// FireAt6FF0DD..6FF15B: only a shot that dispatched HasTurret arms it.
    pub(crate) fn fire_voxel_recoil(&mut self, id: u64, has_turret: bool) {
        if let Some(row) = self.module_rows.voxel_recoil.get_mut(id) {
            row.fire(has_turret);
        }
    }

    /// Techno AI6FA4D1..6FA4FB, before ChargeTurret.
    pub(crate) fn update_voxel_recoil(&mut self, id: u64) {
        if let Some(row) = self.module_rows.voxel_recoil.get_mut(id) {
            row.update();
        }
    }

    /// Whether the next [`Self::update_voxel_recoil`] moves a part.
    pub(crate) fn voxel_recoil_moves(&self, id: u64) -> bool {
        self.voxel_recoil(id).is_some_and(VoxelRecoil::moves)
    }

    /// The drawing inputs of the row, or rest when there is none.
    pub fn voxel_recoil_pose(&self, id: u64) -> ([f32; 2], bool) {
        self.voxel_recoil(id)
            .map_or(([0.0; 2], false), VoxelRecoil::pose)
    }

    /// The damage-fire row `id` carries, if it ever lit one.
    pub(crate) fn damage_fires(&self, id: u64) -> Option<&DamageFires> {
        self.module_rows.damage_fires.get(id)
    }

    /// The damage-fire row for `id`, installing the default one first: the
    /// first damaged pass is the installation, as the entity's `Sparse` field
    /// was, and the row names its bit.
    pub(crate) fn damage_fires_or_insert(&mut self, id: u64) -> Option<&mut DamageFires> {
        if self.entities.get(id).is_none() {
            return None;
        }
        if self.module_rows.damage_fires.get(id).is_none() {
            self.note_damage_fires_row(id, true);
            self.module_rows
                .damage_fires
                .insert(id, DamageFires::default());
        }
        self.module_rows.damage_fires.get_mut(id)
    }

    /// The damage-fire row for `id` if it exists.
    pub(crate) fn damage_fires_mut(&mut self, id: u64) -> Option<&mut DamageFires> {
        self.module_rows.damage_fires.get_mut(id)
    }

    /// The damage-fire row `id` carries, by value, or the field's default: a
    /// fixture that used to read `GameEntity::damage_fires` reads this.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn damage_fires_state(&self, id: u64) -> DamageFires {
        self.module_rows
            .damage_fires
            .get(id)
            .copied()
            .unwrap_or_default()
    }

    fn note_damage_fires_row(&mut self, id: u64, installed: bool) {
        if let Some(entity) = self.entities.get_mut(id) {
            entity.note_module(BuiltinModule::DamageFires, installed);
        }
    }

    /// The foot tube row `id` holds, if any.
    pub fn low_bridge_tube(&self, id: u64) -> Option<&LowBridgeTubeMovementState> {
        self.module_rows.low_bridge_tube.get(id)
    }

    /// The foot tube row while the stored byte still reads as a tube: Unit AI
    /// 7363A4 and Infantry AI 51BAB8 require a nonnegative signed byte, and
    /// GetDestinationCoords 4DBDF7 / ShouldBeOnBridge 4DDC40 use the same gate.
    pub fn active_tube(&self, id: u64) -> Option<&LowBridgeTubeMovementState> {
        self.low_bridge_tube(id)
            .filter(|state| state.tube_id().0 <= i8::MAX as u16)
    }

    /// Install the foot tube row and record its bit (§2.5.5).
    ///
    /// A foot enters a tube after the construction stamp (`walk_tube_head`,
    /// Drive's track arm), so the installer names the `LowBridgeTube` bit itself.
    /// `None` is the out-of-range arm of `LowBridgeTubeMovementState::entered`:
    /// no row, so the bit goes too.
    pub(crate) fn install_low_bridge_tube(
        &mut self,
        id: u64,
        state: Option<LowBridgeTubeMovementState>,
    ) {
        let Some(entity) = self.entities.get_mut(id) else {
            return;
        };
        install_low_bridge_tube_row(&mut self.module_rows, entity, state);
    }

    /// Retire the foot tube row and its bit: the foot left the tube.
    pub(crate) fn retire_low_bridge_tube(&mut self, id: u64) {
        self.install_low_bridge_tube(id, None);
    }

    /// Client tests put a foot in a tube through the substrate: the installer
    /// stays inside the simulation, and the app crate sees only this door.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_low_bridge_tube_for_test(
        &mut self,
        id: u64,
        state: Option<LowBridgeTubeMovementState>,
    ) {
        self.install_low_bridge_tube(id, state);
    }

    /// Drop every row `id` owned. Called once the entity leaves the store: a
    /// row that outlives it names an entity the gate no longer finds.
    pub(crate) fn forget_module_rows(&mut self, id: u64) {
        self.module_rows.behind_anim.remove(id);
        self.module_rows.ares_super.remove(id);
        self.module_rows.voxel_recoil.remove(id);
        self.module_rows.damage_fires.remove(id);
        self.module_rows.low_bridge_tube.remove(id);
    }

    /// Re-name the bits of every row that moved to the module table.
    ///
    /// A save carries the table's rows, not the bit masks (§2.5.5), so the load
    /// re-stamps declarations first (`Simulation::restamp_module_bits`) and then
    /// lets each moved row name its own bit again: the row *is* the installation,
    /// and a stamp that only knows type declarations would leave bit 0, row 1.
    pub(crate) fn renote_moved_module_bits(&mut self) {
        let behind_anims: Vec<u64> = self.module_rows.behind_anim.ids().collect();
        let ares_supers: Vec<u64> = self.module_rows.ares_super.ids().collect();
        let voxel_recoils: Vec<u64> = self.module_rows.voxel_recoil.ids().collect();
        let damage_fires: Vec<u64> = self.module_rows.damage_fires.ids().collect();
        let tubes: Vec<u64> = self.module_rows.low_bridge_tube.ids().collect();
        for id in behind_anims {
            self.note_behind_anim_row(id, true);
        }
        for id in ares_supers {
            self.note_ares_super_row(id, true);
        }
        for id in voxel_recoils {
            if let Some(entity) = self.entities.get_mut(id) {
                entity.note_module(BuiltinModule::VoxelRecoil, true);
            }
        }
        for id in damage_fires {
            self.note_damage_fires_row(id, true);
        }
        for id in tubes {
            if let Some(entity) = self.entities.get_mut(id) {
                entity.note_module(BuiltinModule::LowBridgeTube, true);
            }
        }
    }
}

/// The one place a recoil row and its bit are installed together.
///
/// The store calls this for an existing id and [`InstallCtx`] for an entity
/// under construction, so a construction and a runtime grant record the bit
/// the same way (E32).
///
/// [`InstallCtx`]: crate::sim::world::world_spawn::install_ctx::InstallCtx
pub(crate) fn install_voxel_recoil_row(
    rows: &mut ModuleRows,
    entity: &mut crate::sim::game_entity::GameEntity,
    config: RecoilConfig,
) {
    let id = entity.stable_id();
    if config.enabled() {
        rows.voxel_recoil.insert(id, VoxelRecoil::new(config));
    } else {
        rows.voxel_recoil.remove(id);
    }
    entity.note_module(BuiltinModule::VoxelRecoil, config.enabled());
}

/// The one place a foot tube row and its bit are installed together: the entry
/// paths hold the id, the step holds the store and the rows.
pub(crate) fn install_low_bridge_tube_row(
    rows: &mut ModuleRows,
    entity: &mut crate::sim::game_entity::GameEntity,
    state: Option<LowBridgeTubeMovementState>,
) {
    let id = entity.stable_id();
    match state {
        Some(state) => {
            rows.low_bridge_tube.insert(id, state);
            entity.note_module(BuiltinModule::LowBridgeTube, true);
        }
        None => {
            rows.low_bridge_tube.remove(id);
            entity.note_module(BuiltinModule::LowBridgeTube, false);
        }
    }
}

// --- Voxel recoil: one owner for Techno's turret/barrel recoil (+3D8/+3F8) ---
//
// Copied from type controls by InitManagers6F4277..6F42E3, armed after a
// successful FireAt6FF0B7, and advanced before ChargeTurret by Techno
// AI6FA4D1..6FA4FB. Recoil changes drawing only: no RNG, clock timer, detach,
// targeting or shot coordinate consumer, so it is saved for visual continuity
// and excluded from simulation hashes, as is the neighboring turret animation
// frame. Use f32 presentation arithmetic; stock 8/3 travel differs from native
// x87 chop by at most 0.00002 model units in the pinned histories (recoil.json).
// State and countdown transitions match exactly. No gameplay math reads these.

/// TurretRecoil's eight native keys as one control: `rules::recoil` owns the
/// parse, this row only advances the state machine.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Recoil {
    control: RecoilControl,
    step: f32,
    travel: f32,
    state: i32,
    left: i32,
}

impl Recoil {
    fn new(control: RecoilControl) -> Self {
        Self {
            control,
            step: 0.0,
            travel: 0.0,
            state: 0,
            left: 0,
        }
    }

    /// RecoilData70ECE0; FireAt6FF0DD..6FF15B inlines the same state change.
    /// A repeated shot preserves current displacement, even during recovery.
    fn fire(&mut self) {
        let [travel, compress, _, _] = self.control.parameters();
        if travel != 0 {
            self.state = 1;
            self.left = compress.max(1);
            self.step = (f64::from(travel) / f64::from(self.left)) as f32;
        }
    }

    /// RecoilData70ED10. A one-frame hold transitions to recovery immediately.
    fn update(&mut self) {
        if self.state == 0 {
            return;
        }
        self.left = self.left.wrapping_sub(1);
        self.travel += self.step;
        if self.left > 0 {
            return;
        }
        let [travel, _, recover, hold] = self.control.parameters();
        match self.state {
            1 => {
                self.state = 2;
                self.left = hold;
                self.step = 0.0;
                if hold > 1 {
                    return;
                }
            }
            2 => {}
            3 => {
                self.state = 0;
                self.travel = 0.0;
                return;
            }
            _ => return,
        }
        self.state = 3;
        self.left = recover.max(1);
        self.step = (-f64::from(travel) / f64::from(self.left)) as f32;
    }
}

/// The two native components of a type that enables TurretRecoil. The row
/// leaves with its entity (`forget_module_rows`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct VoxelRecoil {
    parts: [Recoil; 2],
}

impl VoxelRecoil {
    /// InitManagers6F4277..6F42E3: one control per native component.
    fn new(config: RecoilConfig) -> Self {
        Self {
            parts: config.controls().map(Recoil::new),
        }
    }

    /// FireAt6FF0DD..6FF15B: only a shot that dispatched HasTurret arms it.
    fn fire(&mut self, has_turret: bool) {
        if has_turret {
            for part in &mut self.parts {
                part.fire();
            }
        }
    }

    /// Techno AI6FA4D1..6FA4FB, before ChargeTurret.
    fn update(&mut self) {
        for part in &mut self.parts {
            part.update();
        }
    }

    /// Whether [`Self::update`] moves a part: one is recoiling. A part at rest
    /// (state 0) keeps its values.
    fn moves(&self) -> bool {
        self.parts.iter().any(|part| part.state != 0)
    }

    /// Immutable drawing inputs: turret/barrel displacement and cache bypass.
    fn pose(&self) -> ([f32; 2], bool) {
        (self.parts.each_ref().map(|part| part.travel), self.moves())
    }
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "module_rows_tests.rs"]
mod tests;

/// Hash the behind-animation row where the entity's own fields are hashed, so
/// a save/load that moved the row changes nothing in the state digest.
pub(crate) fn hash_behind_anim(anim: Option<AnimId>, hasher: &mut impl std::hash::Hasher) {
    if let Some(anim) = anim {
        b"behind-anim".hash(hasher);
        anim.hash(hasher);
    }
}

/// Hash the attached-super row where the entity's own fields are hashed, so a
/// save that moved the row keeps the same state digest.
pub(crate) fn hash_ares_super(row: Option<AresSuperRow>, hasher: &mut impl std::hash::Hasher) {
    let Some(row) = row else {
        return;
    };
    if let Some(origin) = row.origin {
        b"hunter-seeker-source-v1".hash(hasher);
        origin.hash(hasher);
    }
    if let Some(target) = row.target {
        b"ares-super-target-v1".hash(hasher);
        target.hash(hasher);
    }
}

/// Hash the damage-fire row exactly where the entity's own `Sparse` field was
/// hashed (cache, then the eight slots), so moving the row keeps the state
/// digest byte for byte: an absent row hashes the field's default.
pub(crate) fn hash_damage_fires(row: Option<DamageFires>, hasher: &mut impl std::hash::Hasher) {
    let row = row.unwrap_or_default();
    row.is_active().hash(hasher);
    row.anim_ids().hash(hasher);
}

/// Hash the foot tube row exactly as the entity field was hashed: the same
/// `Option<LowBridgeTubeMovementState>` bytes, so the digest does not move.
pub(crate) fn hash_low_bridge_tube(
    state: Option<LowBridgeTubeMovementState>,
    hasher: &mut impl std::hash::Hasher,
) {
    state.hash(hasher);
}
