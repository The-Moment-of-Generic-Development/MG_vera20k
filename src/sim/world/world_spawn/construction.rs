//! Techno identity and component construction, before store/Reveal admission.
//!
//! Map import keeps authored identity/health/placement; live and held runtime
//! callers share one constructor. Child allocation still belongs to the
//! parent store transaction in world_spawn, after these manager descriptors
//! exist.
//!
//! The component install itself is an ordered phase list
//! (`construction_phases::INSTALL_PHASES`): one retail native constructor
//! concern per phase, run by [`Simulation::install_techno_components`].
//! External modules (Ares, Phobos) hook in through the module catalog's
//! construct hooks after the retail list — the driver never names them.
//! New native modules register a phase there; new external modules declare
//! a hook, instead of either growing an if-waterfall.

use super::GeneratedTechnoInitError;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::game_entity::{GameEntity, TechnoConstructorInit};
use crate::sim::intern::{InternKey, InternedId, StringInterner};
use crate::sim::vision::MAX_SIGHT_RANGE;
use crate::sim::world::Simulation;

/// Grants the type projection its write to the actor's retained house-count inputs.
pub(in crate::sim) struct TypeProjectionWrite(());

/// Existing initialization differences are explicit here. In particular map
/// import currently omits Ship state and Fly Idle setup.
/// This is a Rust compatibility policy, not a claim of native equivalence.
#[derive(Clone, Copy)]
pub(super) enum ComponentOrigin {
    Authored {
        sub_cell: u8,
        bridge_deck: Option<u8>,
    },
    Runtime,
}

impl Simulation {
    /// Actual receiver's constructor type; unlike the name-only convenience
    /// lookup, this preserves GetTechnoType's class registry (Infantry51FAF0).
    pub fn entity_object_type<'r>(
        &self,
        entity: &GameEntity,
        rules: &'r RuleSet,
    ) -> Option<&'r ObjectType> {
        self.interner
            .object_type_in_category(entity.type_ref(), entity.category().into(), rules)
    }

    /// Eligibility helper FUN_00413CD0: only an actual InfantryType's Civilian+EC1 and
    /// the instance's clear nominal-survivor+6D9 qualify. Neither health nor
    /// limbo adds a gate. Shared by Fly evacuation and Aircraft DOCK_NOW;
    /// source: original gamemd.exe instructions.
    pub(crate) fn is_evacuation_civilian(&self, id: u64, rules: &RuleSet) -> bool {
        self.substrate.entities.get(id).is_some_and(|entity| {
            entity.category() == EntityCategory::Infantry
                && !entity.is_nominal_survivor()
                && self
                    .entity_object_type(entity, rules)
                    .is_some_and(|object| object.civilian)
        })
    }

    pub(super) fn construct_runtime_techno<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        init: TechnoConstructorInit,
    ) -> Result<Option<GameEntity>, GeneratedTechnoInitError> {
        let type_id = type_id.into();
        let Some(obj) = self.interner.key_object_type(type_id, rules) else {
            return Ok(None);
        };
        let owner = self.interner.intern_key(owner.into());
        let type_id = self.interner.intern_key(type_id);
        self.construct_resolved_runtime_techno(obj, type_id, owner, rx, ry, facing, z, rules, init)
    }

    /// Type::CreateInstance (FactoryStart4C9C70) consumes the selected typed
    /// pointer. Both broad-name and typed callers share this constructor body.
    pub(super) fn construct_resolved_runtime_techno(
        &mut self,
        obj: &ObjectType,
        type_iid: InternedId,
        owner_iid: InternedId,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        init: TechnoConstructorInit,
    ) -> Result<Option<GameEntity>, GeneratedTechnoInitError> {
        // Native class constructors copy signed type Strength unchanged.
        // Original copy slices: object_health corpus / constructors.
        let health = Health::new(obj.strength);
        let category = EntityCategory::from(obj.category);
        let uses_voxel = GameEntity::object_uses_voxel(self.interner.resolve(type_iid), obj, rules);
        let sight_range = (obj.sight.max(0) as u16).min(MAX_SIGHT_RANGE);
        let stable_id = self.substrate.allocate_stable_id();
        let techno_ctor_random_word =
            super::resolve_techno_constructor_word(&mut self.scenario_rng, init, None)?;
        let native_unique_id = self.next_native_runtime_id();

        let mut ge = GameEntity::new_at_frame_from_constructor_word(
            stable_id,
            native_unique_id,
            rx,
            ry,
            z,
            facing,
            owner_iid,
            health,
            type_iid,
            category,
            0, // veterancy = rookie for production spawns
            sight_range,
            uses_voxel,
            self.session.binary_frame(),
            techno_ctor_random_word,
        );

        let assembly = self.module_assembly();
        Self::install_techno_components(
            &mut self.interner,
            &self.session,
            &self.houses,
            &mut ge,
            Some(obj),
            rules,
            ComponentOrigin::Runtime,
            &mut self.substrate.miner_store,
            &mut self.substrate.module_rows,
            &assembly,
        );
        // The Ares runtime tail (academy 10020750, InitialPayload marker
        // 1004A530). The module itself owns every rule gate; a non-Ares
        // rule set is untouched.
        self.ares_after_runtime_construct(&mut ge, obj, rules);
        Ok(Some(ge))
    }

    /// Install every enabled module state onto a constructed Techno shell.
    /// One pass over [`super::construction_phases::INSTALL_PHASES`] in the
    /// retail native construction order, then the external modules'
    /// construct hooks in this match's update-chain order, then the module-bit
    /// sync against this match's catalog. Adding a module means registering a
    /// hook, not a new branch here.
    pub(super) fn install_techno_components(
        interner: &mut StringInterner,
        session: &crate::sim::scenario_session::ScenarioSession,
        houses: &crate::sim::houses::Houses,
        ge: &mut GameEntity,
        obj: Option<&ObjectType>,
        rules: &RuleSet,
        origin: ComponentOrigin,
        miner_store: &mut crate::sim::miner::MinerStore,
        module_rows: &mut crate::sim::module_rows::ModuleRows,
        assembly: &crate::sim::module_assembly::ModuleAssembly,
    ) {
        let mut ctx = super::install_ctx::InstallCtx {
            interner,
            session,
            houses,
            ge,
            obj,
            rules,
            origin,
            miner_store,
            module_rows,
        };
        for phase in super::construction_phases::INSTALL_PHASES {
            phase(&mut ctx);
        }
        // External modules' construct hooks, merged in the SDK lifecycle
        // table. M0: this replaces the catalog's own hook iteration; the driver
        // never names a module. The table is this match's assembly (§2.5.4),
        // not the process default.
        assembly.sdk().run_construction(&mut ctx);
        // Bits are the type's declaration (§2.5.5) read against this match's
        // table, so the stamp takes both the type and the catalog.
        ctx.ge.sync_module_bits(ctx.obj, assembly.catalog());
    }
}

impl GameEntity {
    pub(in crate::sim) fn refresh_after_type_store(
        &mut self,
        _: crate::sim::game_entity::LiveTypeStore,
        destination: &ObjectType,
        rules: &RuleSet,
    ) {
        self.refresh_type_projection(Some(destination), rules);
    }

    /// Derived reads of the live Type pointer. Construction, native bare type
    /// stores and Ares conversion10043740 share these caches without replaying constructors,
    /// manager allocation, passenger setup or discovery-history writes.
    pub(in crate::sim::world::world_spawn) fn refresh_type_projection(
        &mut self,
        object: Option<&ObjectType>,
        rules: &RuleSet,
    ) {
        self.stamp_scoring_flags(TypeProjectionWrite(()), object, rules);
        if let Some(object) = object {
            self.seldom.sight.stamp_type_sight(object.sight);
            self.seldom.crushable_facts = super::type_facts::CrushableFacts::stamp(object);
            self.mover_facts = super::type_facts::MoverFacts::stamp(object);
            self.seldom.removal_facts.stamp_occupier(object.occupier);
            super::type_facts::stamp_building_cell_profile(self, Some(object));
        }
    }

    /// Whether `barrel_facing` models the `+0x3A0` Secondary: a turreted
    /// unit's turret and every aircraft's Secondary. A building aims its
    /// `+0x388`, and `barrel_facing.is_some()` means "has a turret" to its
    /// readers, so every other object keeps none.
    pub(crate) fn type_has_secondary_facing(object: &ObjectType, category: EntityCategory) -> bool {
        (object.has_turret && category != EntityCategory::Structure)
            || category == EntityCategory::Aircraft
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "perma_disguise_tests.rs"]
mod perma_disguise_tests;

#[cfg(test)]
#[test]
fn zero_speed_infantry_keeps_walk_instance_through_spawn_and_save() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::movement::locomotor::LocomotorState;

    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n0=STATIC\n\
         [STATIC]\nStrength=100\nSpeed=0\nSpeedType=Foot\nMovementZone=Normal\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 23);
    let actor = sim
        .spawn_object_at_height("STATIC", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    let locomotor = sim
        .substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .locomotor
        .as_mut()
        .expect("Infantry517B44 constructs its locomotor even at Speed0");
    assert_eq!(locomotor.active_kind(), LocomotorKind::Walk);
    locomotor.power_off();
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "stationary-infantry", 0);
    let restored = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    let locomotor: &LocomotorState = restored
        .entities()
        .get(actor)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap();
    assert_eq!(locomotor.active_kind(), LocomotorKind::Walk);
    assert!(
        !locomotor.is_powered(),
        "the actual saved instance survives"
    );
    assert_eq!(rules.object("STATIC").unwrap().speed, 0);
}
