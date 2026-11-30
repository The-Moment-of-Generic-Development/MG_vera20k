//! Builtin module rows (docs/zh-CN/Plan.md §2.5.1).
//!
//! The bit is the module's index; the payload is a row in that module's dense
//! pool, keyed by the entity's stable id. Installing or removing one owns both
//! at once — a row without its bit, or a bit without its row, is the defect the
//! gate in `debug_check_module_rows` looks for — so callers go through these
//! owners instead of touching `GameEntity::note_module` themselves.
//!
//! `behind_anim`, `ares_super`, `voxel_recoil`, `damage_fires`,
//! `low_bridge_tube`, `rocking`, `invulnerability`, `bomb`,
//! `capture_manager`, `slave_manager`, `cloak`, `spawn_manager`, `disguise`
//! and `miner` are the builtin payloads moved here so far.
//! The rest still live as `GameEntity` fields until their own move; a module
//! keeps a field and a row at the same time only while that move is in progress.

use std::hash::Hash;

use crate::rules::object_type::ObjectType;
use crate::rules::recoil::{RecoilConfig, RecoilControl};
use crate::sim::anim_class::{AnimId, DamageFires};
use crate::sim::bomb::Bomb;
use crate::sim::capture_manager::CaptureManagerState;
use crate::sim::cloak_disguise::{CloakRuntime, DisguiseRuntime};
use crate::sim::entity_layout::BuiltinModule;
use crate::sim::miner::Miner;
use crate::sim::module_pool::ModulePool;
use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
use crate::sim::rocking::RockingState;
use crate::sim::slave_manager::SlaveManager;
use crate::sim::spawn_manager::SpawnManagerState;
use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};
use crate::sim::timer::CdTimer;
use crate::sim::world::ObjectSubstrate;
use crate::util::fixed_math::SimFixed;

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
    /// Techno's four retained body-rocking words (`+0x328..+0x334`), materialized
    /// at their native zero by the first producer and kept until the entity
    /// leaves the store. Native notes: docs/zh-CN/game-entity-native-notes.md §rocking
    #[serde(default)]
    pub(crate) rocking: ModulePool<RockingState>,
    /// Techno's Iron Curtain / Force Shield row: the curtain timer
    /// (`TechnoClass::IronCurtain @ 0x0070E2B0` starts it), the kind, and the
    /// tint stage/timer it walks (`+0x1A4`, `+0x198`). Installed when a curtain
    /// lands or a Phobos timer write first names the object; kept for the
    /// entity's life once installed — its timer says whether it still protects.
    #[serde(default)]
    pub(crate) invulnerability: ModulePool<InvulnerabilityState>,
    /// The Crazy Ivan bomb a carrier holds (`ObjectClass+0x38`), installed by
    /// `BombListClass::Attach @ 0x00438E70` and removed when it goes off, is
    /// defused or the object changes hands. Native notes:
    /// docs/zh-CN/game-entity-native-notes.md §bomb
    #[serde(default)]
    pub(crate) bomb: ModulePool<Bomb>,
    /// The mind-control manager a controller owns (`TechnoClass+0x2BC`),
    /// installed by `TechnoClass::Init_Managers`' manager descriptors from the
    /// weapon's mind-control warhead. It holds the control links, the captive
    /// slots and the Mastermind overload timers, and stays with the entity once
    /// installed. Native notes: docs/zh-CN/game-entity-native-notes.md
    #[serde(default)]
    pub(crate) capture_manager: ModulePool<CaptureManagerState>,
    /// The slave manager a master owns (`TechnoClass+0x2D8`), installed by
    /// `TechnoClass::Init_Managers` for an `Enslaves=` type (constructor
    /// `0x006AF1A0`). It holds the slave nodes in walk order, the manager's own
    /// AI state and the reload/regen rates, and it moves with the manager when a
    /// deployed refinery or the undeployed Slave Miner takes it over.
    /// Native notes: docs/zh-CN/game-entity-native-notes.md §slave_manager
    #[serde(default)]
    pub(crate) slave_manager: ModulePool<SlaveManager>,
    /// Techno's runtime cloak (state, `CloakProgress +0x224`, the re-cloak
    /// `+0x240/+0x248` pair and a Building's fade stage `+0x6ED`): installed by
    /// the constructor/Unlimbo and by the cloak AI when a rank, crate or Ares
    /// attached effect first grants the ability, and kept for the entity's life
    /// once installed. Native notes: docs/zh-CN/game-entity-native-notes.md §cloak
    #[serde(default)]
    pub(crate) cloak: ModulePool<CloakRuntime>,
    /// A `Spawns=` parent's pool (`TechnoClass+0x2D8` region, native
    /// `SpawnManagerClass`): child type, the missile family's post-launch wait,
    /// regen/reload rates, slots, the UpdateTimer (`+0x50`) and SpawnTimer
    /// (`+0x5C`), the current/queued target and the manager mode. The manager
    /// exists iff the type's `Spawns=` resolves to an aircraft type
    /// (`Init_Managers`, `0x006F3FF4`; constructor `0x006B6C90`). Native notes:
    /// docs/zh-CN/game-entity-native-notes.md §spawn_manager
    #[serde(default)]
    pub(crate) spawn_manager: ModulePool<SpawnManagerState>,
    /// A Techno's disguise identity (`+0x1D8` flag, `+0x1EC`/`+0x1F4` the
    /// reveal pair, the worn type and house plus the blink timer): created on
    /// the first disguise write, as native keeps the fields inline. Native
    /// notes: docs/zh-CN/game-entity-native-notes.md §disguise
    #[serde(default)]
    pub(crate) disguise: ModulePool<DisguiseRuntime>,
    /// A harvester's Harvest loop state (the harvest latches, cargo and the
    /// retired dock fields): installed when the type declares `Harvester=`
    /// and kept when an in-place conversion drops the role (kind `Inactive`).
    /// Native notes: docs/zh-CN/game-entity-native-notes.md §miner
    #[serde(default)]
    pub(crate) miner: ModulePool<Miner>,
    /// The dense side table of the bitmap (§2.5.1, §2.5.7): per module, the
    /// (slot, id) members that carry its bit, ascending by (class, slot), so a
    /// step walks its own objects in storage order instead of filtering the
    /// store. Derived from the entity bitmaps, never saved or hashed — a load
    /// rebuilds it (`renote_moved_module_bits`).
    #[serde(skip)]
    pub(crate) members: crate::sim::module_members::ModuleMembers,
}

impl ModuleRows {
    /// The capture manager row, for readers that hold the table alone (the
    /// pointer-expiry listener index).
    pub(crate) fn capture_manager(&self, id: u64) -> Option<&CaptureManagerState> {
        self.capture_manager.get(id)
    }
    /// The slave manager row, for readers that hold the table alone (the
    /// slave deposit query).
    pub(crate) fn slave_manager(&self, id: u64) -> Option<&SlaveManager> {
        self.slave_manager.get(id)
    }
    /// The cloak row, for readers that hold the table alone (the threat
    /// scan's candidate facts).
    pub(crate) fn cloak(&self, id: u64) -> Option<&CloakRuntime> {
        self.cloak.get(id)
    }
    /// The spawn pool row, for readers that hold the table alone (the
    /// pointer-expiry listener index).
    pub(crate) fn spawn_manager(&self, id: u64) -> Option<&SpawnManagerState> {
        self.spawn_manager.get(id)
    }
    /// The disguise row, for readers that hold the table alone.
    pub(crate) fn disguise(&self, id: u64) -> Option<&DisguiseRuntime> {
        self.disguise.get(id)
    }
    /// The miner row, for readers that hold the table alone (the module gate
    /// and the state hash).
    pub(crate) fn miner(&self, id: u64) -> Option<&Miner> {
        self.miner.get(id)
    }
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

    /// Write one module bit and the side table's membership together (§2.5.1).
    ///
    /// The entity's bitmap stays the source of truth; the table is its index, so
    /// one call writes both and the frame gate checks they agree.
    pub(crate) fn note_module_index(
        &mut self,
        id: u64,
        module: crate::sim::entity_layout::ModuleIndex,
        present: bool,
    ) {
        if let Some(entity) = self.entities.get_mut(id) {
            entity.modules.set(module, present);
        }
        // Keep the member table's slot in step with the bit and the store
        // (§2.5.7). A stored entity answers its slot here; an id the store does
        // not hold yet (a constructor stamps its local `GameEntity` before the
        // insert) adopts `None`, so the note waits in the bucket's unplaced list
        // instead of panicking, and a later `adopt_module_slots` places it.
        self.adopt_module_slots(id);
        self.module_rows.members.note(id, module, present);
    }

    /// Place `id`'s existing memberships at the store's current slot (§2.5.7).
    ///
    /// A row installed after construction names its bit while the store already
    /// holds the entity, so the door runs this before the installer's note; a
    /// constructor's local entity has no row yet and adopts `None`, leaving the
    /// membership unplaced until the storage calls this after inserting it.
    pub(crate) fn adopt_module_slots(&mut self, id: u64) {
        let slot = self.entities.slot_ref_of(id);
        self.module_rows.members.adopt(id, slot);
    }

    fn note_behind_anim_row(&mut self, id: u64, installed: bool) {
        self.note_module_index(id, BuiltinModule::BehindAnim.index(), installed);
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
        self.note_module_index(id, BuiltinModule::AresSuper.index(), installed);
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
        self.adopt_module_slots(id);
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
        self.note_module_index(id, BuiltinModule::DamageFires.index(), installed);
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
        self.adopt_module_slots(id);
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

    /// The body-rocking row `id` carries, if any. Presentation reads it for
    /// the roll and pitch it draws, so the door is public like the recoil pose.
    pub fn rocking(&self, id: u64) -> Option<&RockingState> {
        self.module_rows.rocking.get(id)
    }

    /// Install (or clear) the rocking row and record its bit (§2.5.5).
    pub(crate) fn install_rocking(&mut self, id: u64, state: Option<RockingState>) {
        if self.entities.get(id).is_none() {
            return;
        }
        match state {
            Some(state) => {
                self.note_rocking_row(id, true);
                self.module_rows.rocking.insert(id, state);
            }
            None => {
                self.module_rows.rocking.remove(id);
                self.note_rocking_row(id, false);
            }
        }
    }

    /// The body-rocking row for `id`, materialized at its native zero first: the
    /// first producer's write is the installation, as the entity's `Option`
    /// field was.
    pub(crate) fn rocking_or_insert(&mut self, id: u64) -> Option<&mut RockingState> {
        if self.entities.get(id).is_none() {
            return None;
        }
        if self.module_rows.rocking.get(id).is_none() {
            self.note_rocking_row(id, true);
            self.module_rows.rocking.insert(id, RockingState::default());
        }
        self.module_rows.rocking.get_mut(id)
    }

    /// The body-rocking row for `id` if a producer already installed it.
    pub(crate) fn rocking_mut(&mut self, id: u64) -> Option<&mut RockingState> {
        self.module_rows.rocking.get_mut(id)
    }

    /// Client tests set a body's rocking state through the substrate: the state
    /// stays a simulation row, and the app crate sees only this door.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_rocking_for_test(&mut self, id: u64, state: Option<RockingState>) {
        self.install_rocking(id, state);
    }

    /// The curtain row `id` carries, if any. Presentation reads it for the
    /// Iron Curtain tint, and the damage reads gate on its timer.
    pub fn invulnerability(&self, id: u64) -> Option<&InvulnerabilityState> {
        self.module_rows.invulnerability.get(id)
    }

    /// The curtain row `id` carries, mutably, without materializing one
    /// (`common_body`'s tint step only steps an existing row).
    pub(crate) fn invulnerability_mut(&mut self, id: u64) -> Option<&mut InvulnerabilityState> {
        self.module_rows.invulnerability.get_mut(id)
    }

    /// Install the curtain row and record its module bit (§2.5.5).
    ///
    /// The construction stamp runs before a superweapon lands, so the installer
    /// names the `Invulnerability` bit. The row stays for the entity's life once
    /// installed (its timer says whether it still protects), so the bit stays
    /// too; there is no uninstall.
    pub(crate) fn install_invulnerability(&mut self, id: u64, state: InvulnerabilityState) {
        self.adopt_module_slots(id);
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        let Some(entity) = entities.get_mut(id) else {
            return;
        };
        install_invulnerability_row(module_rows, entity, state);
    }

    /// The curtain row for `id`, materialized at IronCurtain's zero first:
    /// Phobos `ares_write_curtain_timer` writes a timer on an object never
    /// curtained, and that first write is the installation, so the row names
    /// its bit as it appears.
    pub(crate) fn invulnerability_or_insert(
        &mut self,
        id: u64,
    ) -> Option<&mut InvulnerabilityState> {
        if self.entities.get(id).is_none() {
            return None;
        }
        if self.module_rows.invulnerability.get(id).is_none() {
            self.note_invulnerability_row(id, true);
            self.module_rows.invulnerability.insert(
                id,
                InvulnerabilityState::new(CdTimer::default(), InvulnKind::IronCurtain),
            );
        }
        self.module_rows.invulnerability.get_mut(id)
    }

    /// Client tests stand an object under a curtain through the substrate.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_invulnerability_for_test(
        &mut self,
        id: u64,
        state: Option<InvulnerabilityState>,
    ) {
        match state {
            Some(state) => self.install_invulnerability(id, state),
            None => {
                self.module_rows.invulnerability.remove(id);
                self.note_invulnerability_row(id, false);
            }
        }
    }

    fn note_invulnerability_row(&mut self, id: u64, installed: bool) {
        self.note_module_index(id, BuiltinModule::Invulnerability.index(), installed);
    }

    /// The bomb row `id` carries, if any: its fuse, planter and retained cue.
    pub fn bomb(&self, id: u64) -> Option<&Bomb> {
        self.module_rows.bomb.get(id)
    }

    /// The ids carrying a bomb row, in slot order. The carrier index sorts them.
    pub(crate) fn bomb_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.module_rows.bomb.ids()
    }

    /// The bomb row `id` carries, mutably: `BombListClass::UpdateAll`'s
    /// visibility pass and the planter-expiry null write it.
    pub(crate) fn bomb_mut(&mut self, id: u64) -> Option<&mut Bomb> {
        self.module_rows.bomb.get_mut(id)
    }

    /// Install or clear the bomb row and its module bit (§2.5.5).
    ///
    /// `BombClass::Attach` runs after the construction stamp, and a bomb leaves
    /// on detonate, defuse, a hand change or the carrier's death, so the bit
    /// follows the row both ways. A replaced bomb keeps the bit (both are one
    /// installation).
    pub(crate) fn install_bomb(&mut self, id: u64, bomb: Option<Bomb>) {
        self.adopt_module_slots(id);
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        let Some(entity) = entities.get_mut(id) else {
            return;
        };
        install_bomb_row(module_rows, entity, bomb);
    }

    /// Take the carrier's bomb out: `BombClass::Detonate` and `Defuse` remove
    /// the record first, so the row and its bit go with it.
    pub(crate) fn take_bomb(&mut self, id: u64) -> Option<Bomb> {
        let bomb = self.module_rows.bomb.remove(id);
        if bomb.is_some() {
            self.note_bomb_row(id, false);
        }
        bomb
    }

    /// Client tests arm a bomb through the substrate: the row stays a
    /// simulation row, and the app crate sees only this door.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_bomb_for_test(&mut self, id: u64, bomb: Option<Bomb>) {
        self.install_bomb(id, bomb);
    }

    fn note_bomb_row(&mut self, id: u64, installed: bool) {
        self.note_module_index(id, BuiltinModule::Bomb.index(), installed);
    }

    /// The mind-control manager `id` owns, if any: its control links, captives
    /// and overload timers.
    pub fn capture_manager(&self, id: u64) -> Option<&CaptureManagerState> {
        self.module_rows.capture_manager.get(id)
    }

    /// The mind-control manager `id` owns, mutably: a released captive, a new
    /// link and the overload counts all rewrite the same row.
    pub(crate) fn capture_manager_mut(&mut self, id: u64) -> Option<&mut CaptureManagerState> {
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        module_rows.capture_manager.get(id)?;
        // The pointer-expiry listener index derives each listener's victim
        // list from this row, so a row write must ask it to re-read `id`.
        entities.note_row_touch(id);
        module_rows.capture_manager.get_mut(id)
    }

    /// Install or clear the mind-control manager and its module bit (§2.5.5).
    ///
    /// `TechnoClass::Init_Managers` runs inside the construction stamp, so the
    /// row and the bit are written together there; a manager the type never
    /// builds leaves both absent.
    pub(crate) fn install_capture_manager(
        &mut self,
        id: u64,
        manager: Option<CaptureManagerState>,
    ) {
        self.adopt_module_slots(id);
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        let Some(entity) = entities.get_mut(id) else {
            return;
        };
        install_capture_manager_row(module_rows, entity, manager);
    }

    /// Client tests install a manager through the substrate: the row stays a
    /// simulation row, and the app crate sees only this door.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_capture_manager_for_test(
        &mut self,
        id: u64,
        manager: Option<CaptureManagerState>,
    ) {
        self.install_capture_manager(id, manager);
    }

    fn note_capture_manager_row(&mut self, id: u64, installed: bool) {
        self.note_module_index(id, BuiltinModule::Capture.index(), installed);
    }

    /// The slave manager `id` owns, if any: its nodes, slaves and state.
    pub fn slave_manager(&self, id: u64) -> Option<&SlaveManager> {
        self.module_rows.slave_manager.get(id)
    }

    /// The slave manager `id` owns, mutably: the AI timer, the node list and the
    /// manager state all rewrite the same row.
    pub(crate) fn slave_manager_mut(&mut self, id: u64) -> Option<&mut SlaveManager> {
        self.module_rows.slave_manager.get_mut(id)
    }

    /// Install or clear the slave manager and its module bit (§2.5.5).
    ///
    /// `None` clears both: a master that hands its manager to a refinery clears
    /// its own row, and the receiver installs the same manager.
    pub(crate) fn install_slave_manager(&mut self, id: u64, manager: Option<SlaveManager>) {
        self.adopt_module_slots(id);
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        let Some(entity) = entities.get_mut(id) else {
            return;
        };
        install_slave_manager_row(module_rows, entity, manager);
    }

    /// Take the manager out of `id`, clearing its row and bit: FreeSlaves keeps
    /// the same manager for a later reattach (the Ares driver change), so the
    /// caller owns it now.
    pub(crate) fn take_slave_manager(&mut self, id: u64) -> Option<SlaveManager> {
        let manager = self.module_rows.slave_manager.remove(id)?;
        self.note_slave_manager_row(id, false);
        Some(manager)
    }

    /// Client tests install a manager through the substrate: the row stays a
    /// simulation row, and the app crate sees only this door.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_slave_manager_for_test(&mut self, id: u64, manager: Option<SlaveManager>) {
        self.install_slave_manager(id, manager);
    }

    fn note_slave_manager_row(&mut self, id: u64, installed: bool) {
        self.note_module_index(id, BuiltinModule::Slave.index(), installed);
    }

    /// The cloak row of `id`, if any: state, progress, timers and fade stage.
    pub fn cloak(&self, id: u64) -> Option<&CloakRuntime> {
        self.module_rows.cloak.get(id)
    }

    /// The cloak row of `id`, mutably: every state and timer write rewrites it.
    pub(crate) fn cloak_mut(&mut self, id: u64) -> Option<&mut CloakRuntime> {
        self.module_rows.cloak.get_mut(id)
    }

    /// Install (or materialize) the constructor/unlimbo cloak row and its bit.
    ///
    /// An existing row keeps its progress; `fully_cloaked` sets Unlimbo's state 2
    /// only (`UnitClass::Unlimbo @ 0x00737BD7..0x00737BEB`), and re-installing
    /// never restarts the timers.
    pub(crate) fn install_cloak(&mut self, id: u64, current_frame: i32, fully_cloaked: bool) {
        self.adopt_module_slots(id);
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        let Some(entity) = entities.get_mut(id) else {
            return;
        };
        let mut cloak = module_rows
            .cloak
            .get(id)
            .copied()
            .unwrap_or_else(|| CloakRuntime::new(current_frame));
        if fully_cloaked {
            cloak.establish_unlimbo_fully_cloaked();
        }
        install_cloak_row(module_rows, entity, Some(cloak));
    }

    /// The cloak AI's install for a row gained after construction (rank, crate or
    /// Ares attached effect): create it only when absent, and record the bit.
    pub(crate) fn install_cloak_if_absent(&mut self, id: u64, current_frame: i32) {
        self.adopt_module_slots(id);
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        let Some(entity) = entities.get_mut(id) else {
            return;
        };
        let cloak = module_rows
            .cloak
            .get(id)
            .copied()
            .unwrap_or_else(|| CloakRuntime::new(current_frame));
        install_cloak_row(module_rows, entity, Some(cloak));
    }

    /// Client tests install the row through the substrate: `None` clears it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_cloak_for_test(&mut self, id: u64, cloak: Option<CloakRuntime>) {
        self.adopt_module_slots(id);
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        let Some(entity) = entities.get_mut(id) else {
            return;
        };
        install_cloak_row(module_rows, entity, cloak);
    }

    fn note_cloak_row(&mut self, id: u64, installed: bool) {
        self.note_module_index(id, BuiltinModule::Cloak.index(), installed);
    }

    /// The spawn-manager pool `id` owns, if any: its slots, timers and target.
    pub fn spawn_manager(&self, id: u64) -> Option<&SpawnManagerState> {
        self.module_rows.spawn_manager.get(id)
    }

    /// The spawn-manager pool `id` owns, mutably: launches, returns and the AI
    /// target all rewrite the same row.
    /// The entity and its spawn-manager row, borrowed apart from one
    /// substrate. A write set that spans both (Assign_Target) uses this.
    pub(crate) fn entity_and_spawn_manager_mut(
        &mut self,
        id: u64,
    ) -> (
        Option<&mut crate::sim::game_entity::GameEntity>,
        Option<&mut SpawnManagerState>,
    ) {
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        if module_rows.spawn_manager.get(id).is_none() {
            return (entities.get_mut(id), None);
        }
        entities.note_row_touch(id);
        (entities.get_mut(id), module_rows.spawn_manager.get_mut(id))
    }

    pub(crate) fn spawn_manager_mut(&mut self, id: u64) -> Option<&mut SpawnManagerState> {
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        module_rows.spawn_manager.get(id)?;
        // The pointer-expiry listener index derives each listener's held child
        // ids from this row, so a row write must ask it to re-read `id`.
        entities.note_row_touch(id);
        module_rows.spawn_manager.get_mut(id)
    }

    /// Install or clear the spawn manager and its module bit (§2.5.5).
    ///
    /// `None` clears both: a parent whose `Spawns=` type no longer resolves has
    /// no pool, and the construction stamp must not leave bit 0, row 1.
    pub(crate) fn install_spawn_manager(&mut self, id: u64, manager: Option<SpawnManagerState>) {
        self.adopt_module_slots(id);
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        let Some(entity) = entities.get_mut(id) else {
            return;
        };
        install_spawn_manager_row(module_rows, entity, manager);
    }

    /// Client tests install a pool through the substrate: the row stays a
    /// simulation row, and the app crate sees only this door.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_spawn_manager_for_test(&mut self, id: u64, manager: Option<SpawnManagerState>) {
        self.install_spawn_manager(id, manager);
    }

    fn note_spawn_manager_row(&mut self, id: u64, installed: bool) {
        self.note_module_index(id, BuiltinModule::Spawn.index(), installed);
    }

    /// The disguise row `id` carries, if any.
    pub fn disguise(&self, id: u64) -> Option<&DisguiseRuntime> {
        self.module_rows.disguise.get(id)
    }

    /// The disguise row `id` carries, mutably: native keeps the disguise fields
    /// inline, so the first disguise write creates the row (and its bit) here
    /// rather than at construction.
    pub(crate) fn disguise_mut(&mut self, id: u64, frame: u32) -> Option<&mut DisguiseRuntime> {
        self.adopt_module_slots(id);
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        let entity = entities.get_mut(id)?;
        Some(disguise_row_mut(module_rows, entity, frame))
    }

    /// Install or clear the disguise row and its module bit (§2.5.5).
    pub(crate) fn install_disguise(&mut self, id: u64, disguise: Option<DisguiseRuntime>) {
        self.adopt_module_slots(id);
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        let Some(entity) = entities.get_mut(id) else {
            return;
        };
        install_disguise_row(module_rows, entity, disguise);
    }

    /// Client tests install the row through the substrate: `None` clears it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_disguise_for_test(&mut self, id: u64, disguise: Option<DisguiseRuntime>) {
        self.install_disguise(id, disguise);
    }

    fn note_disguise_row(&mut self, id: u64, installed: bool) {
        self.note_module_index(id, BuiltinModule::Disguise.index(), installed);
    }

    /// The miner row `id` carries (the harvest FSM latches, cargo and the
    /// dock state).
    pub fn miner(&self, id: u64) -> Option<&Miner> {
        self.module_rows.miner.get(id)
    }

    /// The miner row `id` carries, mutably. Writes land in place: no derived
    /// index reads the row, so the frame observer is not asked to re-read it.
    pub(crate) fn miner_mut(&mut self, id: u64) -> Option<&mut Miner> {
        self.module_rows.miner.get_mut(id)
    }

    /// Install or clear the miner row and its module bit (§2.5.5).
    pub(crate) fn install_miner(&mut self, id: u64, miner: Option<Miner>) {
        self.adopt_module_slots(id);
        let ObjectSubstrate {
            entities,
            module_rows,
            ..
        } = self;
        let Some(entity) = entities.get_mut(id) else {
            return;
        };
        install_miner_row(module_rows, entity, miner);
    }

    /// Client tests install the row through the substrate: `None` clears it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_miner_for_test(&mut self, id: u64, miner: Option<Miner>) {
        self.install_miner(id, miner);
    }

    fn note_miner_row(&mut self, id: u64, installed: bool) {
        self.note_module_index(id, BuiltinModule::Miner.index(), installed);
    }

    fn note_rocking_row(&mut self, id: u64, installed: bool) {
        self.note_module_index(id, BuiltinModule::Rocking.index(), installed);
    }

    /// One `RockingUpdate70B570` visit on `id`'s row; `true` requests the C4
    /// damage the host applies after releasing its entity borrow.
    ///
    /// The visit runs only while the entity sinks or its row crashes or is not
    /// at rest, so a resting body pays nothing. Sinking is the first native
    /// producer of the words, so its row is materialized before the visit even
    /// when no impulse created it.
    pub(crate) fn update_rocking(
        &mut self,
        id: u64,
        object_type: &ObjectType,
        fallback: SimFixed,
        frame: u32,
    ) -> bool {
        let rocking = self.module_rows.rocking.get(id);
        let eligible = self
            .entities
            .get(id)
            .is_some_and(|entity| crate::sim::rocking::updates(entity, rocking));
        if !eligible {
            return false;
        }
        if self
            .entities
            .get(id)
            .is_some_and(|entity| entity.sinking.is_active())
            && self.module_rows.rocking.get(id).is_none()
        {
            let _ = self.rocking_or_insert(id);
        }
        let rocking = self.module_rows.rocking.get_mut(id);
        let Some(entity) = self.entities.get_mut(id) else {
            return false;
        };
        crate::sim::rocking::update(entity, rocking, object_type, fallback, frame)
    }

    /// Drop every row `id` owned. Called once the entity leaves the store: a
    /// row that outlives it names an entity the gate no longer finds.
    pub(crate) fn forget_module_rows(&mut self, id: u64) {
        self.module_rows.behind_anim.remove(id);
        self.module_rows.ares_super.remove(id);
        self.module_rows.voxel_recoil.remove(id);
        self.module_rows.damage_fires.remove(id);
        self.module_rows.low_bridge_tube.remove(id);
        self.module_rows.rocking.remove(id);
        self.module_rows.invulnerability.remove(id);
        self.module_rows.bomb.remove(id);
        self.module_rows.capture_manager.remove(id);
        self.module_rows.slave_manager.remove(id);
        self.module_rows.cloak.remove(id);
        self.module_rows.spawn_manager.remove(id);
        self.module_rows.disguise.remove(id);
        self.module_rows.miner.remove(id);
        // The dense side table is derived state: it must forget the id with the
        // rows, or a walk would name an entity the store no longer holds.
        self.module_rows.members.forget(id);
    }

    /// The ids that carry `module`, in storage order `(class, slot)` (§2.5.1,
    /// §2.5.7): the module's own dense list, so a walk costs the module's size
    /// and not the store's.
    ///
    /// A slot whose release began is left out: it is leaving the store, and its
    /// hooks have already run (§2.5.3). A member noted before the store held its
    /// row is resolved through `slot_ref_of` and merged into the same order.
    pub(crate) fn ids_with_module(
        &self,
        module: crate::sim::entity_layout::ModuleIndex,
    ) -> Vec<u64> {
        self.module_members_in_storage_order(module)
            .into_iter()
            .map(|(_, id)| id)
            .collect()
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
        let rockings: Vec<u64> = self.module_rows.rocking.ids().collect();
        let invulnerabilities: Vec<u64> = self.module_rows.invulnerability.ids().collect();
        let bombs: Vec<u64> = self.module_rows.bomb.ids().collect();
        let capture_managers: Vec<u64> = self.module_rows.capture_manager.ids().collect();
        let slave_managers: Vec<u64> = self.module_rows.slave_manager.ids().collect();
        let cloaks: Vec<u64> = self.module_rows.cloak.ids().collect();
        let spawn_managers: Vec<u64> = self.module_rows.spawn_manager.ids().collect();
        let disguises: Vec<u64> = self.module_rows.disguise.ids().collect();
        let miners: Vec<u64> = self.module_rows.miner.ids().collect();
        for id in behind_anims {
            self.note_behind_anim_row(id, true);
        }
        for id in ares_supers {
            self.note_ares_super_row(id, true);
        }
        for id in voxel_recoils {
            self.note_module_index(id, BuiltinModule::VoxelRecoil.index(), true);
        }
        for id in damage_fires {
            self.note_damage_fires_row(id, true);
        }
        for id in tubes {
            self.note_module_index(id, BuiltinModule::LowBridgeTube.index(), true);
        }
        for id in rockings {
            self.note_rocking_row(id, true);
        }
        for id in invulnerabilities {
            self.note_invulnerability_row(id, true);
        }
        for id in bombs {
            self.note_bomb_row(id, true);
        }
        for id in capture_managers {
            self.note_capture_manager_row(id, true);
        }
        for id in slave_managers {
            self.note_slave_manager_row(id, true);
        }
        for id in cloaks {
            self.note_cloak_row(id, true);
        }
        for id in spawn_managers {
            self.note_spawn_manager_row(id, true);
        }
        for id in disguises {
            self.note_disguise_row(id, true);
        }
        for id in miners {
            self.note_miner_row(id, true);
        }
        // The rows and the stamps above re-named every bit; the dense table is
        // rebuilt from the finished bitmaps, in storage order `(class, slot)`, so
        // a load walks in the order a live construction produced.
        self.module_rows.members.rebuild(&self.entities);
        debug_assert!(
            self.check_module_members().is_ok(),
            "the member table disagrees with the store after a load rebuild"
        );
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
    rows.members
        .note(id, BuiltinModule::VoxelRecoil.index(), config.enabled());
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
            rows.members
                .note(id, BuiltinModule::LowBridgeTube.index(), true);
        }
        None => {
            rows.low_bridge_tube.remove(id);
            entity.note_module(BuiltinModule::LowBridgeTube, false);
            rows.members
                .note(id, BuiltinModule::LowBridgeTube.index(), false);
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

/// Hash the body-rocking row exactly where the entity's `Option` field was
/// hashed (a presence tag, then the four retained binary32 words), so moving
/// the row keeps the state digest byte for byte.
pub(crate) fn hash_rocking(state: Option<RockingState>, hasher: &mut impl std::hash::Hasher) {
    match state {
        Some(state) => {
            1u8.hash(hasher);
            state.native_bits().hash(hasher);
        }
        None => 0u8.hash(hasher),
    }
}

/// The one place a bomb row and its bit are written together: `Attach` holds
/// the carrier's id, the step holds the store and the rows.
pub(crate) fn install_bomb_row(
    rows: &mut ModuleRows,
    entity: &mut crate::sim::game_entity::GameEntity,
    bomb: Option<Bomb>,
) {
    let id = entity.stable_id();
    entity.note_module(BuiltinModule::Bomb, bomb.is_some());
    rows.members
        .note(id, BuiltinModule::Bomb.index(), bomb.is_some());
    match bomb {
        Some(bomb) => rows.bomb.insert(id, bomb),
        None => {
            rows.bomb.remove(id);
        }
    }
}

/// Hash the bomb row where the entity's `Option<Box<Bomb>>` field was hashed:
/// the `+0x38` fold only while a bomb is carried, so an unbombed object keeps
/// its established stream and moving the row keeps the state digest byte for
/// byte.
pub(crate) fn hash_bomb(bomb: Option<&Bomb>, hasher: &mut impl std::hash::Hasher) {
    if let Some(bomb) = bomb {
        0x38_u32.hash(hasher);
        bomb.hash(hasher);
    }
}

/// The one place a mind-control manager row and its bit are installed
/// together: `Init_Managers` runs while the entity is still under construction,
/// so the row lands beside the bit the constructor stamp records.
pub(crate) fn install_capture_manager_row(
    rows: &mut ModuleRows,
    entity: &mut crate::sim::game_entity::GameEntity,
    manager: Option<CaptureManagerState>,
) {
    let id = entity.stable_id();
    entity.note_module(BuiltinModule::Capture, manager.is_some());
    rows.members
        .note(id, BuiltinModule::Capture.index(), manager.is_some());
    match manager {
        Some(manager) => rows.capture_manager.insert(id, manager),
        None => {
            rows.capture_manager.remove(id);
        }
    }
}

/// Hash the mind-control manager row exactly where the entity's `Option` field
/// was hashed (`3u8`, then the manager), so moving the row keeps the state
/// digest byte for byte; a controller with no manager folds nothing.
pub(crate) fn hash_capture_manager(
    manager: Option<&CaptureManagerState>,
    hasher: &mut impl std::hash::Hasher,
) {
    if let Some(manager) = manager {
        3u8.hash(hasher);
        manager.hash(hasher);
    }
}

/// The one place a cloak row and its bit are installed together: the
/// constructor, Unlimbo and the cloak AI all write through it, and `None`
/// clears both.
pub(crate) fn install_cloak_row(
    rows: &mut ModuleRows,
    entity: &mut crate::sim::game_entity::GameEntity,
    cloak: Option<CloakRuntime>,
) {
    let id = entity.stable_id();
    entity.note_module(BuiltinModule::Cloak, cloak.is_some());
    rows.members
        .note(id, BuiltinModule::Cloak.index(), cloak.is_some());
    match cloak {
        Some(cloak) => rows.cloak.insert(id, cloak),
        None => {
            rows.cloak.remove(id);
        }
    }
}

/// The one place a slave-manager row and its bit are installed together:
/// `Init_Managers` runs inside the construction stamp, and the hand-off moves
/// the same manager between two entities, clearing the giver's bit with its row.
pub(crate) fn install_slave_manager_row(
    rows: &mut ModuleRows,
    entity: &mut crate::sim::game_entity::GameEntity,
    manager: Option<SlaveManager>,
) {
    let id = entity.stable_id();
    entity.note_module(BuiltinModule::Slave, manager.is_some());
    rows.members
        .note(id, BuiltinModule::Slave.index(), manager.is_some());
    match manager {
        Some(manager) => rows.slave_manager.insert(id, manager),
        None => {
            rows.slave_manager.remove(id);
        }
    }
}

/// Hash the slave-manager row exactly where the entity's `Option<Box<_>>` field
/// was hashed (`b"slave-manager-v209"`, then the manager), so moving the row
/// keeps the state digest byte for byte; a master with no manager folds nothing.
pub(crate) fn hash_slave_manager(
    manager: Option<&SlaveManager>,
    hasher: &mut impl std::hash::Hasher,
) {
    if let Some(manager) = manager {
        b"slave-manager-v209".hash(hasher);
        manager.hash(hasher);
    }
}

/// Hash the cloak row exactly where the entity's `Option<Box<CloakRuntime>>`
/// field was hashed (`1u8`, then the row's words; `0u8` when absent), so
/// moving the row keeps the state digest byte for byte.
pub(crate) fn hash_cloak(cloak: Option<&CloakRuntime>, hasher: &mut impl std::hash::Hasher) {
    if let Some(cloak) = cloak {
        1u8.hash(hasher);
        cloak.state().hash(hasher);
        cloak.depth().hash(hasher);
        cloak.step_delta().hash(hasher);
        cloak.step_timer().timer().start_frame().hash(hasher);
        cloak.step_timer().speed().hash(hasher);
        cloak.step_timer().timer().duration().hash(hasher);
        cloak.recloak_delay().start_frame().hash(hasher);
        cloak.recloak_delay().duration().hash(hasher);
        cloak.building_stage().hash(hasher);
    } else {
        0u8.hash(hasher);
    }
}

/// The one place a spawn-pool row and its bit are installed together:
/// `TechnoClass::Init_Managers` (`0x006F3FF4`) runs inside the construction
/// stamp, and a runtime grant (EMP restore, aircraft swap) records the same way.
pub(crate) fn install_spawn_manager_row(
    rows: &mut ModuleRows,
    entity: &mut crate::sim::game_entity::GameEntity,
    manager: Option<SpawnManagerState>,
) {
    let id = entity.stable_id();
    entity.note_module(BuiltinModule::Spawn, manager.is_some());
    rows.members
        .note(id, BuiltinModule::Spawn.index(), manager.is_some());
    match manager {
        Some(manager) => rows.spawn_manager.insert(id, manager),
        None => {
            rows.spawn_manager.remove(id);
        }
    }
}

/// The one place a miner row and its bit are installed together: construction
/// installs the row for a `Harvester=` type, and an in-place conversion keeps
/// it (kind `Inactive`) when the destination drops the role.
pub(crate) fn install_miner_row(
    rows: &mut ModuleRows,
    entity: &mut crate::sim::game_entity::GameEntity,
    miner: Option<Miner>,
) {
    let id = entity.stable_id();
    entity.note_module(BuiltinModule::Miner, miner.is_some());
    rows.members
        .note(id, BuiltinModule::Miner.index(), miner.is_some());
    match miner {
        Some(miner) => rows.miner.insert(id, miner),
        None => {
            rows.miner.remove(id);
        }
    }
}

/// Hash the miner row exactly where the entity's `Option<Box<Miner>>` field
/// was hashed (`1u8`, then kind/cargo/refinery/unload latches; `0u8` when
/// absent), so moving the row keeps the state digest byte for byte. The FSM
/// cursor is not here: it is `MissionCom.handler_state`, folded by
/// `hash_mission_com`.
pub(crate) fn hash_miner(miner: Option<&Miner>, hasher: &mut impl std::hash::Hasher) {
    let Some(miner) = miner else {
        0u8.hash(hasher);
        return;
    };
    1u8.hash(hasher);
    (miner.kind() as u8).hash(hasher);
    (miner.cargo().len() as u16).hash(hasher);
    for bale in miner.cargo() {
        bale.tiberium_type.0.hash(hasher);
        (bale.resource_type as u8).hash(hasher);
        bale.value.hash(hasher);
    }
    miner.reserved_refinery().hash(hasher);
    miner.unload_active().hash(hasher);
    miner.harvesting().hash(hasher);
}

/// The disguise row `id` carries, mutably, creating the default row on the
/// first write (native keeps the fields inline; the row stays sparse).
pub(crate) fn disguise_row_mut<'a>(
    rows: &'a mut ModuleRows,
    entity: &'a mut crate::sim::game_entity::GameEntity,
    frame: u32,
) -> &'a mut DisguiseRuntime {
    let id = entity.stable_id();
    if rows.disguise.get(id).is_none() {
        install_disguise_row(rows, entity, Some(DisguiseRuntime::new(frame)));
    }
    rows.disguise
        .get_mut(id)
        .expect("the disguise row was just installed")
}

/// The one place a disguise row and its bit are installed together: the first
/// disguise write creates the row (native keeps the fields inline), and `None`
/// clears both.
pub(crate) fn install_disguise_row(
    rows: &mut ModuleRows,
    entity: &mut crate::sim::game_entity::GameEntity,
    disguise: Option<DisguiseRuntime>,
) {
    let id = entity.stable_id();
    entity.note_module(BuiltinModule::Disguise, disguise.is_some());
    rows.members
        .note(id, BuiltinModule::Disguise.index(), disguise.is_some());
    match disguise {
        Some(disguise) => rows.disguise.insert(id, disguise),
        None => {
            rows.disguise.remove(id);
        }
    }
}

/// Hash the disguise row exactly where the entity's `Option<DisguiseRuntime>`
/// field was hashed (`1u8` then `hash_state`, `0u8` when absent), so moving the
/// row keeps the state digest byte for byte.
pub(crate) fn hash_disguise(
    disguise: Option<&DisguiseRuntime>,
    hasher: &mut impl std::hash::Hasher,
) {
    match disguise {
        Some(disguise) => {
            1u8.hash(hasher);
            disguise.hash_state(hasher);
        }
        None => 0u8.hash(hasher),
    }
}

/// Hash the spawn-pool row exactly where the entity's `Option<Box<_>>` field was
/// hashed (`1u8`, then the manager; a parent with no pool folds nothing), so
/// moving the row keeps the state digest byte for byte.
pub(crate) fn hash_spawn_manager(
    manager: Option<&SpawnManagerState>,
    hasher: &mut impl std::hash::Hasher,
) {
    if let Some(manager) = manager {
        1u8.hash(hasher);
        manager.hash(hasher);
    }
}

/// The one place a curtain row and its bit are installed together for an
/// entity still under construction: `world_spawn` transfers a carried curtain
/// before the entity enters the store, so the row lands beside the bit the
/// constructor's stamp would otherwise miss.
pub(crate) fn install_invulnerability_row(
    rows: &mut ModuleRows,
    entity: &mut crate::sim::game_entity::GameEntity,
    state: InvulnerabilityState,
) {
    entity.note_module(BuiltinModule::Invulnerability, true);
    rows.members.note(
        entity.stable_id(),
        BuiltinModule::Invulnerability.index(),
        true,
    );
    rows.invulnerability.insert(entity.stable_id(), state);
}

/// Hash the curtain row exactly where the entity's `Option` field was hashed
/// (a presence tag, then `InvulnerabilityState::hash_state`'s timer, kind,
/// stage and tint-timer order), so moving the row keeps the state digest byte
/// for byte.
pub(crate) fn hash_invulnerability(
    state: Option<InvulnerabilityState>,
    hasher: &mut impl std::hash::Hasher,
) {
    match state {
        Some(state) => {
            1u8.hash(hasher);
            state.hash_state(hasher);
        }
        None => 0u8.hash(hasher),
    }
}
