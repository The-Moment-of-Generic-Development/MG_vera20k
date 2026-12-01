//! The engine's death phase table (§2.5.2 D): the destructor steps of
//! `uninit::finalize_and_remove_common`, in the order the original statement
//! order gives.
//!
//! The mirror of `world_spawn::construction_phases::INSTALL_PHASES`: one entry
//! names one native destructor concern, and the driver loops over the list, so
//! the order is data instead of a reading of one long body. A spotlight leaves
//! before the table (`destroy_spotlight`); every other family — entity, anim,
//! particle system, particle, smudge, voxel anim, terrain, projectile and wave —
//! runs it, each phase gating on the kind and the entity's category itself.
//!
//! Each phase is a method on the world so its body reads exactly as the one
//! body it came from: `self` is the world being left, and the prologue aliases
//! the caller's id, kind, GameState byte and `UninitContext` back to the names
//! they had.

use super::{LifecycleOutput, UninitContext};
use crate::map::entities::EntityCategory;
use crate::sim::house_tracking::HouseTracking;
use crate::sim::world::Simulation;
use crate::sim::world::substrate::ObjectKind;

/// The caller's frame context across the table: the object leaving, the
/// GameState byte that gates the destructor's active halves, and the rules,
/// registry and frame effects the phases report into. `foot` and `infantry`
/// are read once, where the original body read them, because a category never
/// changes while the row is leaving.
pub(super) struct RemovalCtx<'b> {
    pub(super) id: u64,
    pub(super) kind: Option<ObjectKind>,
    pub(super) game_state: i32,
    pub(super) context: UninitContext<'b>,
    pub(super) foot: bool,
    pub(super) infantry: bool,
}

impl<'b> RemovalCtx<'b> {
    pub(super) fn new(
        category: Option<EntityCategory>,
        id: u64,
        kind: Option<ObjectKind>,
        game_state: i32,
        context: UninitContext<'b>,
    ) -> Self {
        Self {
            id,
            kind,
            game_state,
            context,
            foot: category.is_some_and(|category| category != EntityCategory::Structure),
            infantry: category == Some(EntityCategory::Infantry),
        }
    }
}

/// One destructor concern over one world. No result: a phase that does not
/// apply returns without work.
pub(super) type RemovalPhase = fn(&mut Simulation, &mut RemovalCtx<'_>);

impl Simulation {
    /// The release state machine's own step: the entity's modules undo their state while the row is still Releasing (§2.5.3).
    fn removal_module_release(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let kind = ctx.kind;
        let starts_release = kind == Some(ObjectKind::Entity)
            && matches!(
                self.substrate.entities.begin_release(stable_id),
                crate::sim::entity_store::ReleaseStart::Started
            );
        if starts_release {
            // §2.5.3: an entity's release begins here and ends at the removal
            // tail, which takes the row out only through the consuming handle.
            // Only a slot this call moved from `Alive` (`ReleaseStart::Started`)
            // runs hooks: `AlreadyReleasing` and `Released` skip them, so a second
            // finalize never reruns a release.
            // Modules undo their own state first, while the row is still
            // `Releasing`; the engine owns the cascade, and a panicking hook is
            // isolated so the remaining modules still release.
            let assembly = self.module_assembly();
            let mut release = crate::sim::mod_api::ReleaseCtx::new(&mut self.substrate, stable_id);
            assembly.sdk().run_release(&mut release);
        }
    }

    /// Unit7357D6/Infantry517DB/Aircraft4140C3 ask the House's CanBuild limit before any team removal.
    fn removal_build_limit_recheck(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let game_state = ctx.game_state;
        let context = &mut ctx.context;
        // Unit7357D6..7357EF, Infantry517DDB..517DEB and Aircraft
        // 4140C3..4140DC ask the existing House CanBuild4F7870 before
        // Team/Slave/Tracking removal. AtLimit(-1) requests the child's
        // current owner's House+1FC tech-tree refresh. The direct scalar
        // paths can arrive without an earlier UnInit.
        let rules = context.rules();
        if (game_state as u8) != 0
            && let Some(owner) = self.substrate.entities.get(stable_id).and_then(|entity| {
                matches!(
                    entity.category(),
                    EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
                )
                .then(|| self.entity_object_type(entity, rules))
                .flatten()
                .filter(|object| {
                    crate::sim::production::can_build(
                        self,
                        rules,
                        entity.owner(),
                        object,
                        false,
                        false,
                    ) == crate::sim::production::CanBuild::AtLimit
                })
                .map(|_| entity.owner())
            })
        {
            self.houses.request_house_tech_tree_recheck(owner);
        }
    }

    /// AircraftClass::~AircraftClass kills retained passengers when no UnInit emptied the cargo.
    fn removal_aircraft_passengers(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let game_state = ctx.game_state;
        let context = &mut ctx.context;
        // Constructor-complete Unit7357F6..735809, Infantry517DF2..517E05
        // and Aircraft4140EB..4140FE leave their Team before Remove_Tracking.
        // Their gate is the low byte of GameState[A8E9A0], independently of
        // ScenarioStarted[A8ED5C]. Foot4D3597..4D35C8 repeats the same shared
        // RemoveMember6EA870 when a class destructor retained the reference.
        // Source: original gamemd;
        // executed composed action7 cleanup: spatial_oracle/team_creation.
        // `AircraftClass::~AircraftClass @ 0x00414080` kills its passengers
        // with no attacker (`KillPassengers(NULL)`, `0x004140E3..0x004140E6`)
        // after the CanBuild test and before its Team leave. Ordinary UnInit
        // already emptied the cargo; a carrier destroyed without one has not.
        if (game_state as u8) != 0
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.category() == EntityCategory::Aircraft)
        {
            self.kill_passengers(stable_id, None, context.reborrow());
        }
    }

    /// The class destructors leave the Team under GameState's low byte, Ares alternates included.
    fn removal_leave_team(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let game_state = ctx.game_state;
        let foot = ctx.foot;
        let context = &mut ctx.context;
        if foot && (game_state as u8) != 0 {
            // Ares3.0's Unit7357F6/Infantry517DF2/Aircraft4140EB hooks
            // run after the existing GameState/type/build-limit gates and
            // before LeaveTeam/RemoveTracking. Every declared alternate
            // requests a pass, even while another copy remains tracked.
            let rules = context.rules();
            if context.rules.ares()
                && let Some(owner) = self.substrate.entities.get(stable_id).and_then(|entity| {
                    rules
                        .is_ares_prerequisite_alternate(
                            entity.category().into(),
                            self.interner.resolve(entity.type_ref()),
                        )
                        .then_some(entity.owner())
                })
            {
                self.houses.request_house_tech_tree_recheck(owner);
            }
            self.leave_team(stable_id, false, context.rules(), context.effects());
        }
    }

    /// InfantryClass removes its slave node after the Team leave and before Remove_Tracking.
    fn removal_slave_node(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let game_state = ctx.game_state;
        let infantry = ctx.infantry;
        // Infantry destructor517E22 removes its slave node after Team leave
        // and before RemoveTracking517E2E, only under GameState's low byte.
        if infantry && (game_state as u8) != 0 {
            Self::remove_slave(&self.session, &mut self.substrate, stable_id);
        }
    }

    /// Per-family destructor expiry and Limbo: particle system, particle, voxel anim, smudge, terrain, projectile.
    fn removal_object_family_expiry(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let kind = ctx.kind;
        let game_state = ctx.game_state;
        let context = &mut ctx.context;
        if kind == Some(ObjectKind::ParticleSystem) {
            // SystemDtor62E075/62E092 broadcasts control1 before its
            // delegated Limbo62E099 and before leaving object storage.
            // The ordinary done-empty AI already announced its earlier
            // live Limbo; both callbacks use the same retained-reference
            // owner instead of clearing only its producer after removal.
            self.notify_pointer_expired(stable_id, context.reborrow());
            self.conceal_particle_system(stable_id);
        }
        if kind == Some(ObjectKind::Particle) {
            // ParticleDtor62D9A0: its already-limbo check does no work,
            // then62D9C8 announces again before ObjectDtor5F3B80 unregisters
            // and frees the body. No Particle-specific RNG/timer writes.
            self.notify_pointer_expired(stable_id, context.reborrow());
        }
        if kind == Some(ObjectKind::VoxelAnim) {
            // Voxel destructor749A11 announces expiry before its GameActive
            // Limbo749A86 and before ObjectDtor749B0C releases the body.
            self.notify_pointer_expired(stable_id, context.reborrow());
            if (game_state as u8) != 0 {
                self.object_conceal_with_context(stable_id, context.reborrow());
            }
        }
        if kind == Some(ObjectKind::Smudge) {
            // Scalar Smudge6B4FA0 sends its third removed=true expiry at
            //6B4FC6 before leaving Smudge/Object registries. Place's cells
            // survive this destructor and Building Mark(0).
            self.notify_pointer_expired(stable_id, context.reborrow());
        }
        if kind == Some(ObjectKind::Terrain) {
            // Terrain destructor71B7D6 repeats expiry before leaving its
            // registry. This is later than the live lethal/UnInit callbacks.
            self.notify_pointer_expired(stable_id, context.reborrow());
            // TerrainDtor71B7B0 at71B824..71B840 repeats Limbo while GameActive,
            // even for a never-placed or previously UnInit'd object. Its
            // suffix still queries/recalculates the retained cell; the
            // already-InLimbo prefix performs no unmark or extra expiry.
            if (game_state as u8) != 0 {
                self.limbo_terrain_with_context(stable_id, context.reborrow());
            }
        }
        if kind == Some(ObjectKind::Projectile) {
            // BulletDtor466581 announces expiry before clearing construction
            // fields or leaving its registry, including never-Fired bullets.
            self.notify_pointer_expired(stable_id, context.reborrow());
        }
    }

    /// Building43BD27..43BF11 under one category test: construction sound and the removed broadcast, Limbo, anim slots, the super-provider recheck, then the power sample.
    fn removal_structure_destructor(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let game_state = ctx.game_state;
        let context = &mut ctx.context;
        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure)
        {
            // Building destructor43BD27 releases the construction SoundClass
            //(+6A0) before the delegated Techno destructor removes tracking.
            self.sound_events
                .emit(super::SimSoundEvent::ObjectSoundReleased { owner: stable_id });
            // The delegated Techno destructor also tears down the turret
            // rotation loop's `+0x488` handle; this object's own UnInit Limbo
            // released it already, and a structure that never limbos never
            // started a loop, so no second event is published here.
            // Building43BD67 broadcasts removed=true after sound release,
            // even when a limbo object never reached UnInit. The original
            // constructed-cancel controls execute this under Factory's
            // A8E7AC bracket; the ordinary late drain repeats it after UnInit.
            self.notify_pointer_expired(stable_id, context.reborrow());
            // Building43BD6C..43BD6E then Limbos the building, whatever
            // GameState holds. The repeat under it at 43BF3B takes the
            // in-limbo branch and only reruns the factory-queue update
            // (`0x00445E14` -> `0x00509140`), which the first call already
            // settled; it is not ported. After UnInit this call is itself
            // that repeat; a building destroyed while placed leaves its
            // cells here.
            self.techno_limbo_with_context(stable_id, context.reborrow());
            // Building43BDC5 -> ClearAnimSlot451E40(-2) synchronously deletes
            // ordinary21slots, then43BDE0 destroys the distinct eight fire
            // Anims, before Techno tracking removal43BF34. Whole original
            // UnInit/drain control: building_death_anims joined evidence,
            // gamemd.
            self.clear_all_building_anim_slots(stable_id);
            self.clear_building_damage_fire_slots(stable_id, context.rules());
            // Building43BE47..43BEF0 rechecks existing grants when one of its
            // actual457630/457690 providers departs. This is a destructor
            // hold/revoke callback, not an event-time grant pass.
            let rules = context.rules();
            if (game_state as u8) != 0
                && let Some(owner) = self
                    .substrate
                    .entities
                    .get(stable_id)
                    .filter(|entity| {
                        crate::sim::superweapon::provided_supers(self, rules, entity, false)
                            .next()
                            .is_some()
                    })
                    .map(|entity| entity.owner())
            {
                crate::sim::superweapon::update_owned_supers(self, rules, owner, context.effects());
            }
            // Active-frame Building43BEF5..43BF11 compares Health+6C with
            // the retained AI sample+544 after its slot/fire destructors.
            // A mismatch dirties power only, without publishing a sample or
            // touching radar, before Remove_Tracking43BF34. Original joined
            // building_death_anims: normal fatal0/38 versus direct0/0.
            let unsampled_owner = self.substrate.entities.get(stable_id).and_then(|entity| {
                entity
                    .building_power_health_sample()
                    .filter(|sample| *sample != entity.health.current())
                    .map(|_| entity.owner())
            });
            if (game_state as u8) != 0
                && let Some(owner) = unsampled_owner
            {
                Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, false);
            }
        }
    }

    /// The Techno destructors call Remove_Tracking under GameState's low byte.
    fn removal_tracking_unregister(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let game_state = ctx.game_state;
        // The Techno destructors (`0x0041410B`, `0x0043BF34`, `0x00517E2E`,
        // `0x00735816`) call Remove_Tracking under GameState's low-byte gate.
        // The admitted entity store contains constructor-complete concrete
        // types; the native null-Type branch is outside that representation.
        if (game_state as u8) != 0 {
            HouseTracking::unregister_object(&mut self.substrate, &mut self.houses, stable_id);
        }
    }

    /// Infantry and aircraft call FootLimbo even when already hidden in Cargo.
    fn removal_foot_limbo(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let game_state = ctx.game_state;
        let infantry = ctx.infantry;
        let context = &mut ctx.context;
        // Infantry517E33..517E6C resets movement animation/water/prone/Doing,
        // then calls FootLimbo4DB260 even when already hidden in Cargo. The
        // canonical class+Foot owner preserves that repeated-Limbo suffix.
        // Aircraft414110..414112 calls FootLimbo4DB260 at the same point.
        let aircraft = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Aircraft);
        if (infantry || aircraft) && (game_state as u8) != 0 {
            self.techno_limbo_with_context(stable_id, context.reborrow());
        }
    }

    /// Building43BF40 scalar-deletes its Factory after tracking.
    fn removal_structure_factory(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let game_state = ctx.game_state;
        let context = &mut ctx.context;
        // Building43BF40..43BF51 scalar-deletes its Factory (`+0x524`) after
        // Remove_Tracking, outside the GameState gate. Limbo's Detach_All
        // abandoned it for a placed building; one already in limbo kept it.
        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure)
        {
            crate::sim::production::delete_building_factory(
                self,
                context.rules(),
                stable_id,
                context.effects(),
                (game_state as u8) != 0,
            );
        }
    }

    /// Unit73581B pops its cargo children into the same destructor, outside the placement scope.
    fn removal_unit_cargo_drain(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let game_state = ctx.game_state;
        let context = &mut ctx.context;
        // Unit73581B..73584D follows its own RemoveTracking735816 with
        // CargoRemoveFirst473430 -> child's scalar+20, before Unit expiry
        //735892 and the delegated Foot destructor. A8E7AC!=0 skips this
        //loop: PlaceMembers65E5A4's final refusal still holds that scope,
        //whereas its initial NullCell65E12B disposal does not. Ordinary
        //UnInit already drained cargo; constructor-complete Full carriers
        //can reach this scalar owner directly. Do not book a kill/UnInit or
        //use FootRemoveFirst4DE710's gunner reset on this raw Cargo pop.
        // Source: Steam gamemd, Unit destructor735780 body.
        if (game_state as u8) != 0
            && !self.object_placement_scope_active()
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.category() == EntityCategory::Unit)
        {
            loop {
                let passenger = self
                    .substrate
                    .entities
                    .get_mut(stable_id)
                    .and_then(|entity| entity.passenger_role_mut().cargo_mut())
                    .and_then(|cargo| cargo.unload_first())
                    .map(|(id, _)| id);
                let Some(passenger) = passenger else {
                    break;
                };
                if self.substrate.entities.contains(passenger) {
                    self.finalize_and_remove_common(passenger, context.reborrow(), game_state);
                }
            }
        }
    }

    /// Unit73584D then calls FootLimbo.
    fn removal_unit_limbo(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let game_state = ctx.game_state;
        let context = &mut ctx.context;
        // Unit73584D..73584F then calls FootLimbo4DB260, inside the GameState
        // gate and whatever A8E7AC holds. Residual: the flag it carries
        // (`+0x6CC`, 735858..735884) is not modeled, so no drop follows.
        if (game_state as u8) != 0
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.category() == EntityCategory::Unit)
        {
            self.techno_limbo_with_context(stable_id, context.reborrow());
        }
    }

    /// Class scalar expiry, then infantry clears its Alive byte.
    fn removal_foot_expiry_and_alive(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let foot = ctx.foot;
        let infantry = ctx.infantry;
        let context = &mut ctx.context;
        if foot {
            // Class scalar destructors dispatch removed=true independently of
            // the active-state gate, after class tracking/Limbo and before the
            // delegated Foot cached-cell/sound tail: Unit735892,
            // Infantry517E75 and Aircraft414125 -> original7258D0. This also
            // repairs observers of a rejected constructor that never UnInits.
            self.notify_pointer_expired(stable_id, context.reborrow());
        }
        // Infantry517E75 announces expiry while still Alive;517F83 clears it
        // only afterward, before delegated Foot517F89. HP/kill state survive.
        if infantry && let Some(entity) = self.substrate.entities.get_mut(stable_id) {
            entity.lifecycle.object_alive = false;
        }
    }

    /// The ObjectClass destructor's defensive defuse, script/house/base release and Foot's cached air slot.
    fn removal_defuse_and_house_tails(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        // The ObjectClass destructor's defensive Defuse (`0x005F3BA6`).
        Self::bomb_defuse(
            &mut self.substrate,
            &mut self.bombs,
            &mut self.sound_events,
            stable_id,
        );
        self.team_script_vm.object_deleted(stable_id);
        Self::release_house_base_tracking(&self.substrate, &mut self.houses, stable_id);
        // Selected original Foot destructor4D3632..4D366E clears only its
        // cached+564 Cell if+E0 still holds this Foot. UnInit/Limbo retain it;
        // the block sends no notification and leaves the obsolete+564 intact.
        self.substrate.clear_foot_air_slot_at_destruction(stable_id);
    }

    /// Foot's shared sound handle release.
    fn removal_foot_sound_release(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        // Foot destructor4D3677 Release406060 follows class Remove_Tracking
        // and Foot's cached-cell cleanup. All Foot classes share it, including
        // constructor-complete limbo disposal. No caller-local hard stop.
        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() != EntityCategory::Structure)
        {
            self.sound_events
                .emit(super::SimSoundEvent::ObjectSoundReleased { owner: stable_id });
        }
    }

    /// Foot's Parasite destructor destroys its held Anim and clears progress.
    fn removal_parasite_grapple(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let context = &mut ctx.context;
        // Foot's Parasite destructor6293E0 destroys its held Anim and clears
        // progress; it neither invents a release nor rewrites the host's HP.
        self.reset_parasite_grapple(stable_id, context.rules());
    }

    /// The Building destructor releases its working-sound handle.
    fn removal_building_working_sound(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let context = &mut ctx.context;
        // The Building destructor's Release406060 on its +0x6B4 working-sound
        // handle (43BD1A), the same most-derived destructor slot.
        Self::release_building_working_sound(
            &self.interner,
            &self.substrate,
            &mut self.sound_events,
            stable_id,
            context.rules(),
        );
    }

    /// Ares attach-effect cleanup when the extension is on.
    fn removal_ares_attach_effects(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let context = &mut ctx.context;
        if context.rules.ares() {
            self.destroy_ares_attach_effects(stable_id, context.rules());
        }
    }

    /// Techno's planning token, then any slave manager without a GameState gate.
    fn removal_planner_and_slaves(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let kind = ctx.kind;
        let context = &mut ctx.context;
        // Techno destructor6F452C destroys its planning token after the Foot
        // tail, then6F4571 frees any slave manager without a GameState gate.
        // Direct scalar entry has no earlier UnInit to supply either phase.
        if kind == Some(ObjectKind::Entity) {
            self.destroy_planning_token(stable_id);
            self.free_slaves(
                stable_id,
                None,
                None,
                context.rules(),
                context.registry(),
                context.effects(),
            );
        }
    }

    /// Techno destroys its voice handle after the Foot sound tail.
    fn removal_voice_destroyed(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let kind = ctx.kind;
        // Foot4D3701 delegates to Techno6F4500 only after its own sound
        // tail. Techno6F4607 destroys the distinct voice handle via405C00,
        // before its attached/deploy Anims6F468B. Keep the disposal marker in
        // the same stream as AI visits and those Anim sound callbacks.
        if kind == Some(ObjectKind::Entity) {
            self.sound_events
                .emit(super::SimSoundEvent::UnitVoiceDestroyed { owner: stable_id });
        }
    }

    /// Techno UnInits its Behind Anim and its retained deploy Anim.
    fn removal_behind_and_deploy_anims(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let context = &mut ctx.context;
        // Techno destructor6F4667..6F4679 UnInits its Behind Anim, then
        //6F467F..6F4691 its retained deploy Anim. Pointer-expiry may already
        // have cleared either through the Anim owner.
        if let Some(anim) = self.substrate.take_behind_anim(stable_id) {
            self.destroy_anim_with_context(anim, context.rules());
        }
        if let Some(anim) = self
            .substrate
            .entities
            .get_mut(stable_id)
            .and_then(|entity| entity.take_deploy_anim())
        {
            self.destroy_anim_with_context(anim, context.rules());
        }
    }

    /// Building light, the Anim destruction tail, and the object's triggered tag.
    fn removal_object_field_tails(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let kind = ctx.kind;
        self.lighting_sources.destroy_building_light(stable_id);
        if kind == Some(ObjectKind::Anim) {
            self.notify_anim_pointer_expired(stable_id);
            self.substrate.clear_damage_fire_anim_reference(stable_id);
            self.substrate.release_last_anim_owner_flag(stable_id);
            self.substrate.release_anim_owner_reference(stable_id);
            self.substrate.clear_building_anim_reference(stable_id);
            self.conceal_anim(stable_id);
        }
        // The native Object field+34 disappears with storage. This is not
        // SetTag(nullptr): the shared Tag owner preserves its native counter.
        self.trigger_runtime
            .finalize_object_trigger_tag_attachment(stable_id);
    }

    /// Display, fog, Ares tunnels and the Logic registry leave before storage.
    fn removal_unregister(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let kind = ctx.kind;
        let context = &mut ctx.context;
        // Display registration never outlives the object. Fly's phase tail
        // (4CD4DE) resubmits even an owner concealed earlier in the frame.
        self.substrate.display.remove(stable_id);
        self.fog.forget_sight_source(stable_id);
        // FoggedObject4D0EF0 has no source-object pointer: its image survives
        // this destruction until CellClass::CleanFog486BF0 reveals it.
        self.fog.forget_fogged_live_object(stable_id);
        self.drop_object_custom_sound(stable_id);
        // Ares TunnelData::InvalidatePointer (100091E0): a Foot leaving play
        // inside a tunnel drops out of its network.
        if context.rules.ares() && kind == Some(ObjectKind::Entity) {
            self.ares_tunnels.forget(stable_id);
        }
        // `ObjectClass::~ObjectClass @ 0x005F3B80` ends by testing the Logic
        // membership byte (`+0x98`, `0x005F3D65`) and calling
        // `LogicClass::UnregisterObject` (`0x005F3D75`). Limbo has usually
        // cleared it; a rider killed inside an open-topped transport was
        // already in limbo, so Limbo returned at its entry guard
        // (`0x005F4D45`) and this is the only removal.
        self.unregister_logic_object(stable_id);
    }

    /// The object leaves its store; an entity's row leaves through the consuming handle it released with.
    fn removal_store_removal(&mut self, ctx: &mut RemovalCtx<'_>) {
        let stable_id = ctx.id;
        let kind = ctx.kind;
        let context = &mut ctx.context;
        let removed = match kind {
            Some(ObjectKind::Entity) => {
                // §2.5.3: the row leaves through the consuming handle the
                // release began with; a second release inside this funnel
                // would find the slot already Releasing and take nothing.
                let released = self
                    .substrate
                    .entities
                    .release_entity(stable_id)
                    .and_then(|release| release.into_entity());
                // Only an id in no slot at all falls back to the direct removal;
                // a slot still in the store must leave through its handle.
                let entity = released.or_else(|| {
                    if self.substrate.entities.slot_state(stable_id).is_none() {
                        self.substrate.entities.remove(stable_id)
                    } else {
                        None
                    }
                });
                // §2.5.3: the miner module owns its row, so it removed it in
                // its release hook. A row that survives here would name an
                // entity the store no longer holds.
                debug_assert!(
                    self.substrate.miner(stable_id).is_none(),
                    "miner row {stable_id} outlived its release hook"
                );
                // The module table's rows are the entity's; none may name an
                // id the store no longer holds (§2.5.5).
                self.substrate.forget_module_rows(stable_id);
                if entity
                    .as_ref()
                    .is_some_and(|entity| entity.category() == EntityCategory::Structure)
                {
                    // Techno+3D3 (ctor6F2F4F) dies with the Building's storage. Limbo retains it;
                    // physical disposal removes this identity without electing a
                    // replacement or altering the House's Factory queue slots.
                    self.production.clear_primary_factory(stable_id);
                }
                entity.is_some()
            }
            Some(ObjectKind::Anim) => self.substrate.anims.remove(stable_id).is_some(),
            Some(ObjectKind::ParticleSystem) => {
                let system = self.substrate.particle_systems.finalize_remove(stable_id);
                if let Some(system) = system.as_ref() {
                    // SystemDtor62E0AE..62E15D disposes retained children before its
                    // vector is freed. Ordinary AI retirement has no children left;
                    // direct disposal must still remove each individual AIR entry.
                    for particle in system.particles() {
                        let id = particle.stable_id();
                        self.substrate.conceal_particle(id);
                        // ParticleDtor62D9C8 announces the expiry: a glow
                        // waits for PurgeDisabled, or under Ares goes now.
                        self.alpha_shapes.pointer_expired(id);
                        self.delete_alpha_shape(id, context.rules());
                    }
                }
                system.is_some()
            }
            Some(ObjectKind::Particle) => self
                .substrate
                .particle_systems
                .finalize_particle(stable_id)
                .is_some(),
            Some(ObjectKind::Terrain) => self.terrain_objects.remove(stable_id).is_some(),
            Some(ObjectKind::Projectile) => {
                let removed = self.projectiles.remove(stable_id).is_some();
                if removed {
                    self.lifecycle_outputs
                        .emit(LifecycleOutput::LineTrailDetached { stable_id });
                }
                removed
            }
            Some(ObjectKind::Wave) => {
                let wave = self.waves.remove(stable_id);
                if let Some(wave) = wave.as_ref()
                    && let Some(owner_id) = wave.owner_id()
                    && self.active_wave_links.get(&owner_id) == Some(&stable_id)
                {
                    self.active_wave_links.remove(&owner_id);
                }
                wave.is_some()
            }
            Some(ObjectKind::Smudge) => self
                .smudge_grid
                .as_mut()
                .and_then(|grid| grid.finalize_remove(stable_id))
                .is_some(),
            Some(ObjectKind::VoxelAnim) => self.substrate.voxel_anims.remove(stable_id).is_some(),
            // A spotlight returned above.
            Some(ObjectKind::Spotlight) => false,
            // A stale deferred-delete ticket: a direct destructor already
            // removed its object (`discard_constructed_limbo` keeps a queued
            // constructor-owned child's ticket).
            None => false,
        };
        // Ares `ObjectClass_DTOR` (hook `0x005F3D65`, `Ares.dll 100476E0`).
        if removed {
            self.delete_alpha_shape(stable_id, context.rules());
        }
        debug_assert!(
            removed || kind.is_none(),
            "{kind:?} {stable_id} left no store at its destructor"
        );
    }
}

/// One death step: the method and the name the trace reports it under.
pub(super) struct RemovalStep {
    pub(super) name: &'static str,
    pub(super) run: RemovalPhase,
}

/// The death sequence, in the destructor's exact statement order. The
/// order-golden test reads the names from here; a phase added without its
/// place in the list fails it.
pub(super) const REMOVAL_PHASES: &[RemovalStep] = &[
    RemovalStep {
        name: "module_release",
        run: Simulation::removal_module_release,
    },
    RemovalStep {
        name: "build_limit_recheck",
        run: Simulation::removal_build_limit_recheck,
    },
    RemovalStep {
        name: "aircraft_passengers",
        run: Simulation::removal_aircraft_passengers,
    },
    RemovalStep {
        name: "leave_team",
        run: Simulation::removal_leave_team,
    },
    RemovalStep {
        name: "slave_node",
        run: Simulation::removal_slave_node,
    },
    RemovalStep {
        name: "object_family_expiry",
        run: Simulation::removal_object_family_expiry,
    },
    RemovalStep {
        name: "structure_destructor",
        run: Simulation::removal_structure_destructor,
    },
    RemovalStep {
        name: "tracking_unregister",
        run: Simulation::removal_tracking_unregister,
    },
    RemovalStep {
        name: "foot_limbo",
        run: Simulation::removal_foot_limbo,
    },
    RemovalStep {
        name: "structure_factory",
        run: Simulation::removal_structure_factory,
    },
    RemovalStep {
        name: "unit_cargo_drain",
        run: Simulation::removal_unit_cargo_drain,
    },
    RemovalStep {
        name: "unit_limbo",
        run: Simulation::removal_unit_limbo,
    },
    RemovalStep {
        name: "foot_expiry_and_alive",
        run: Simulation::removal_foot_expiry_and_alive,
    },
    RemovalStep {
        name: "defuse_and_house_tails",
        run: Simulation::removal_defuse_and_house_tails,
    },
    RemovalStep {
        name: "foot_sound_release",
        run: Simulation::removal_foot_sound_release,
    },
    RemovalStep {
        name: "parasite_grapple",
        run: Simulation::removal_parasite_grapple,
    },
    RemovalStep {
        name: "building_working_sound",
        run: Simulation::removal_building_working_sound,
    },
    RemovalStep {
        name: "ares_attach_effects",
        run: Simulation::removal_ares_attach_effects,
    },
    RemovalStep {
        name: "planner_and_slaves",
        run: Simulation::removal_planner_and_slaves,
    },
    RemovalStep {
        name: "voice_destroyed",
        run: Simulation::removal_voice_destroyed,
    },
    RemovalStep {
        name: "behind_and_deploy_anims",
        run: Simulation::removal_behind_and_deploy_anims,
    },
    RemovalStep {
        name: "object_field_tails",
        run: Simulation::removal_object_field_tails,
    },
    RemovalStep {
        name: "unregister",
        run: Simulation::removal_unregister,
    },
    RemovalStep {
        name: "store_removal",
        run: Simulation::removal_store_removal,
    },
];
