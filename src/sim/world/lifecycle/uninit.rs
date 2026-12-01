//! UnInit and pending delete: `uninit_with_context`, particle-system
//! retirement, building cargo deletion, `finalize_and_remove_common` and the
//! pending-delete drain.

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_tracking::HouseTracking;
use crate::sim::world::substrate::{DeferredDeleteTicket, ObjectKind};
use crate::sim::world::{FrameEffects, Simulation};

#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::{LifecycleOutput, UninitContext};

impl Simulation {
    /// ObjectClass::UnInit represented ordering on the rules an empty INI
    /// reads to.  Physical removal is deferred.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn uninit(&mut self, stable_id: u64) {
        self.uninit_with_context(stable_id, UninitContext::default());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn uninit_with_rules(&mut self, stable_id: u64, rules: &RuleSet) {
        self.uninit_with_context(stable_id, UninitContext::new(rules));
    }

    pub fn uninit_with_context(&mut self, stable_id: u64, mut context: UninitContext<'_>) {
        if self.classify_object(stable_id) == Some(ObjectKind::Terrain) {
            self.retire_non_entity_object(stable_id, context);
            return;
        }
        let kind = match self.classify_object(stable_id) {
            Some(
                kind @ (ObjectKind::Entity
                | ObjectKind::Spotlight
                | ObjectKind::Smudge
                | ObjectKind::VoxelAnim),
            ) => kind,
            Some(ObjectKind::Particle)
                if self
                    .substrate
                    .particle_systems
                    .detached_particle(stable_id)
                    .is_some() =>
            {
                ObjectKind::Particle
            }
            // A particle still in its system retires with it; the other kinds
            // retire through their own owners, never this UnInit.
            Some(
                ObjectKind::Particle
                | ObjectKind::Anim
                | ObjectKind::ParticleSystem
                | ObjectKind::Terrain
                | ObjectKind::Projectile
                | ObjectKind::Wave,
            )
            | None => return,
        };
        // Ordinary Particle and Smudge instances have no Techno/Foot hooks
        // or passengers. Every represented family joins the one base tail.
        if let Some(entity) = self
            .substrate
            .entities
            .get(stable_id)
            .filter(|_| kind == ObjectKind::Entity)
        {
            // `FootClass::UnInit @ 0x004DE5DD` frees a controller's captives
            // first (a crushed or otherwise removed Yuri or Mastermind).
            let foot = matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
            );
            if foot && self.substrate.capture_manager(stable_id).is_some() {
                self.free_all_captures(
                    stable_id,
                    context.rules(),
                    context.registry(),
                    context.effects(),
                );
            }
            // `0x004DE5F0`: a Magnetron lets go of what it holds.
            if foot
                && self
                    .substrate
                    .entities
                    .get(stable_id)
                    .is_some_and(|entity| entity.lift.target().is_some())
            {
                self.release_locomotor(
                    stable_id,
                    true,
                    context.rules(),
                    context.registry(),
                    context.effects(),
                );
            }
            // `0x004DE604`: then the object leaves its team.
            if foot {
                self.leave_team(stable_id, false, context.rules(), context.effects());
            }

            self.run_represented_uninit_pre_hook(stable_id);
            #[cfg(feature = "phobos")]
            crate::sim::world::release::isolate_extension("phobos tracking begin uninit", || {
                self.phobos_tracking_begin_uninit(stable_id)
            });
            // `ObjectClass::UnInit` kills a Techno's passengers with no attacker
            // (`0x005F660D`).
            self.kill_passengers(stable_id, None, context.reborrow());

            #[cfg(any(test, feature = "test-support"))]
            {
                let (object_alive, cell_marked) = self
                    .substrate
                    .entities
                    .get(stable_id)
                    .map(|entity| (entity.lifecycle.object_alive, entity.lifecycle.cell_marked))
                    .unwrap_or((false, false));
                self.trace_lifecycle_for_test(LifecycleTestEvent::UninitRemovalNotifyBoundary {
                    stable_id,
                    object_alive,
                    cell_marked,
                    resolvable: self.substrate.entities.contains(stable_id),
                });
            }
        }
        // ObjectClass::UnInit's first statement (`0x005F65F3`) defuses a
        // carried bomb silently: sold, crushed, erased.
        Self::bomb_defuse(
            &mut self.substrate,
            &mut self.bombs,
            &mut self.sound_events,
            stable_id,
        );
        self.notify_pointer_expired(stable_id, context.reborrow());

        match kind {
            ObjectKind::Spotlight => {
                self.notify_pointer_expired(stable_id, context);
                self.finish_spotlight_retirement(stable_id);
            }
            ObjectKind::Smudge => {
                // Whole Smudge6B4A50 delegates to Object5F65F0. Its Mark(0)
                // writes no cell data; preserve its existing fused Conceal tail.
                self.notify_pointer_expired(stable_id, context);
                self.smudge_grid.as_mut().unwrap().finish_uninit(stable_id);
            }
            ObjectKind::Particle => {
                let _ = self.object_conceal_with_context(stable_id, context);
                self.substrate
                    .particle_systems
                    .finish_particle_retirement(stable_id);
            }
            ObjectKind::VoxelAnim => {
                // Voxel74A700 inherits ObjectUnInit5F65F0: Limbo while
                // Alive, clear +90, then queue the same retained body.
                let _ = self.object_conceal_with_context(stable_id, context);
                if let Some(piece) = self.substrate.voxel_anims.get_mut(stable_id) {
                    piece.lifecycle_mut().object_alive = false;
                }
            }
            ObjectKind::Entity => {
                let _ = self.techno_limbo_with_context(stable_id, context);
                if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                    entity.lifecycle.object_alive = false;
                    entity.death.begin();
                }
            }
            ObjectKind::Anim
            | ObjectKind::ParticleSystem
            | ObjectKind::Terrain
            | ObjectKind::Projectile
            | ObjectKind::Wave => unreachable!("{kind:?} {stable_id} never reaches UnInit"),
        }
        #[cfg(any(test, feature = "test-support"))]
        self.trace_lifecycle_for_test(LifecycleTestEvent::UninitAliveCleared { stable_id });

        // Native append has no duplicate suppression.  The drain collapses all
        // occurrences when this dead object becomes the selected ready entry.
        self.substrate.pending_delete.queue_object(stable_id);
        #[cfg(any(test, feature = "test-support"))]
        self.trace_lifecycle_for_test(LifecycleTestEvent::PendingDeleteQueued { stable_id });
        #[cfg(feature = "phobos")]
        if kind == ObjectKind::Entity {
            crate::sim::world::release::isolate_extension("phobos tracking end uninit", || {
                self.phobos_tracking_end_uninit()
            });
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn despawn_entity(&mut self, stable_id: u64) {
        self.uninit(stable_id);
    }

    /// Particle systems stay resolvable until the ordinary common late drain.
    /// Their owned particles have already emptied before this transition.
    /// SystemAI62FDC7..62FDE7 calls ObjectLimbo5F4D30 while Alive is still
    /// set, then clears Alive and queues deletion. Limbo's literal control1
    /// dispatch clears Techno+308/+310 synchronously, before the late destructor.
    pub(crate) fn retire_particle_system(&mut self, stable_id: u64, context: UninitContext<'_>) {
        let ready = self
            .substrate
            .particle_systems
            .get(stable_id)
            .is_some_and(|system| {
                system.alive() && system.done_spawning() && system.particles().is_empty()
            });
        if !ready {
            return;
        }

        if !self
            .substrate
            .particle_systems
            .get(stable_id)
            .unwrap()
            .in_limbo()
        {
            self.notify_pointer_expired(stable_id, context);
            self.conceal_particle_system(stable_id);
        }
        self.substrate.particle_systems.enter_limbo(stable_id);
        self.substrate.pending_delete.queue_object(stable_id);
        #[cfg(any(test, feature = "test-support"))]
        self.trace_lifecycle_for_test(LifecycleTestEvent::PendingDeleteQueued { stable_id });
    }

    /// A particle system deleted at once rather than retired: its vt+0x20
    /// with 1 (`0x00630230`) runs `~ParticleSystemClass @ 0x0062E070` and
    /// frees the body. The destructor announces the expiry (`0x0062E092`),
    /// Limbos the system (`0x0062E099`), deletes each particle
    /// (`0x0062E0AE..0x0062E15D`) and leaves the system lists, all of which
    /// the common destructor below does, so every listener's link clears and
    /// the system and its particles are gone this frame. The destructor reads
    /// no GameState. A queued ticket would name a freed body, so it goes too.
    pub(crate) fn delete_particle_system_now(
        &mut self,
        stable_id: u64,
        context: UninitContext<'_>,
    ) {
        if !self.substrate.particle_systems.contains_key(stable_id) {
            return;
        }
        self.substrate.pending_delete.remove_object(stable_id);
        // Each particle's own destructor announces its expiry
        // (`0x0062D9C8`); the common destructor below gives it to the glows,
        // the only listener that holds a particle id.
        self.finalize_and_remove_common(stable_id, context, 1);
    }

    /// A queued object's IsReadyToDelete (vt+0x44), by kind. An ID no store
    /// holds is ready.
    fn pending_object_is_ready(&self, stable_id: u64) -> bool {
        let Some(kind) = self.classify_object(stable_id) else {
            return true;
        };
        match kind {
            ObjectKind::Spotlight => self.spotlight_alive(stable_id) == Some(false),
            ObjectKind::Smudge => self
                .smudge_grid
                .as_ref()
                .and_then(|grid| grid.object(stable_id))
                .is_some_and(|smudge| !smudge.object_alive()),
            ObjectKind::Entity => self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| !entity.lifecycle.object_alive),
            // Every ordinary Anim retirement Conceals before queueing. Owner
            // expiry425196 only sets19B and leaves Logic live until its own AI;
            // that byte is not ObjectUnInit5F6625's readiness state.
            ObjectKind::Anim => self
                .substrate
                .anims
                .get(stable_id)
                .is_some_and(|anim| !anim.in_logic_vector()),
            // SystemVT7EFB9C+44 -> IsReadyToDelete62FE60: done+F8 and
            // count+CC==0, independently of the ObjectAlive byte.
            ObjectKind::ParticleSystem => self
                .substrate
                .particle_systems
                .get(stable_id)
                .is_some_and(|system| system.done_spawning() && system.particles().is_empty()),
            // Particle+44 inherits Object5F6690: !ObjectAlive (+0x90). Only a
            // detached particle is queued; one still in its system is alive.
            ObjectKind::Particle => self
                .substrate
                .particle_systems
                .detached_particle(stable_id)
                .is_some_and(|(_, alive)| !alive),
            ObjectKind::Terrain => self
                .terrain_objects
                .objects()
                .get(&stable_id)
                .is_some_and(|terrain| !terrain.object_alive() && !terrain.in_logic_vector()),
            ObjectKind::Projectile => self
                .projectiles
                .get(stable_id)
                .is_some_and(|projectile| !projectile.in_logic_vector()),
            ObjectKind::Wave => self
                .waves
                .get(stable_id)
                .is_some_and(|wave| !wave.in_logic_vector()),
            // Voxel inherits Object IsReadyToDelete5F6690: !ObjectAlive.
            ObjectKind::VoxelAnim => self
                .substrate
                .voxel_anims
                .get(stable_id)
                .is_some_and(|piece| !piece.lifecycle().object_alive()),
        }
    }

    /// TemporalClass::Update (0x0071A9AC..0x0071A9DC): true Building Cargo gets
    /// scalar destruction, not RecordKill/UnInit, while ScenarioInit is zero.
    pub(crate) fn scalar_delete_building_cargo(
        &mut self,
        building_id: u64,
        mut context: UninitContext<'_>,
        game_state: i32,
    ) {
        if self.object_placement_scope_active() {
            return;
        }
        loop {
            // CargoClass::RemoveFirstPassenger (0x00473430) pops one head.
            // Its destructor's callbacks finish before71A9D6 rereads the head.
            let passenger = self
                .substrate
                .entities
                .get_mut(building_id)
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

    /// Shared physical destructor owner for deferred retirement, direct Cargo
    /// scalar destruction and constructor-complete limbo disposal. This owner's
    /// loss is not booked here. Rules reach synchronous expiry receivers.
    ///
    /// The body is the engine's death phase table (§2.5.2 D): the phases in
    /// `lifecycle::removal_phases::REMOVAL_PHASES` run in the fixed order the
    /// original destructor statement order gives, the mirror of
    /// `world_spawn::construction_phases::INSTALL_PHASES`. A spotlight leaves
    /// before the table; every other family runs it.
    pub(in crate::sim::world) fn finalize_and_remove_common(
        &mut self,
        stable_id: u64,
        mut context: UninitContext<'_>,
        game_state: i32,
    ) {
        let kind = self.classify_object(stable_id);
        if kind == Some(ObjectKind::Spotlight) {
            self.destroy_spotlight(stable_id, context);
            return;
        }
        self.destroy_spotlight_for_parent(stable_id, context.reborrow());
        let category = self
            .substrate
            .entities
            .get(stable_id)
            .map(|entity| entity.category());
        let mut removal =
            super::removal_phases::RemovalCtx::new(category, stable_id, kind, game_state, context);
        for step in super::removal_phases::REMOVAL_PHASES {
            // The order-golden tap (`record_removal_phases_for_test`); the
            // ordinary trace stays byte-exact for the goldens that hold it.
            #[cfg(any(test, feature = "test-support"))]
            if let Some(trace) = self.removal_phase_trace.as_mut() {
                trace.push((stable_id, step.name));
            }
            (step.run)(self, &mut removal);
        }
        #[cfg(any(test, feature = "test-support"))]
        self.trace_lifecycle_for_test(LifecycleTestEvent::FinalizedCommon { stable_id });
    }

    /// Read-only membership in the single deferred object-finalization queue.
    pub fn object_is_pending_delete(&self, stable_id: u64) -> bool {
        self.substrate.pending_delete.contains_object(&stable_id)
    }

    /// The pending-delete drain of test fixtures, on the rules an empty INI
    /// reads to (see [`Self::process_pending_delete_with`]).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn process_pending_delete(&mut self) {
        self.process_pending_delete_with(
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut FrameEffects::default(),
            1,
            self.session.started(),
        );
    }

    /// Native-shaped pending-delete drain: preserve alive entries, collapse all
    /// duplicate ready IDs, and finalize each selected object exactly once.
    /// The frame's rules reach the destructors' slave release.
    ///
    /// gamemd-derived: active YR `DrainDeferredFinalizationQueue @ 0x00725C70`
    /// is reached from `Main_Tick` at `0x0055DE9F` after the frame commit; it
    /// preserves non-ready entries, collapses selected duplicates, and finalizes
    /// each selected ready object once.
    pub fn process_pending_delete_with(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        game_state: i32,
        started: bool,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        self.trace_lifecycle_for_test(LifecycleTestEvent::PendingDeleteDrainStarted);
        let mut index = 0;
        while let Some(ticket) = self.substrate.pending_delete.ticket(index) {
            let ready = match ticket {
                DeferredDeleteTicket::Object(id) => self.pending_object_is_ready(id),
                DeferredDeleteTicket::Overlay(id) => self.load_objects.queued_overlay_is_ready(id),
                // Abstract410440's +44 returns true for both live families.
                DeferredDeleteTicket::Tag(_)
                | DeferredDeleteTicket::Trigger(_)
                | DeferredDeleteTicket::DiskLaser(_) => true,
            };
            if !ready {
                index += 1;
                continue;
            }
            //725C9A..725CE1 removes every selected duplicate BEFORE virtual
            // destruction, then reexamines the same live logical index.
            self.substrate.pending_delete.remove(ticket);
            #[cfg(any(test, feature = "test-support"))]
            self.trace_lifecycle_for_test(LifecycleTestEvent::DeferredDeleteSelected { ticket });
            match ticket {
                DeferredDeleteTicket::Object(id) => {
                    self.finalize_and_remove_common(
                        id,
                        UninitContext::new(rules).with_effects(effects),
                        game_state,
                    );
                }
                DeferredDeleteTicket::Overlay(id) => self.load_objects.destroy_queued_overlay(id),
                DeferredDeleteTicket::Tag(id) => {
                    self.delete_live_tag(id, rules, game_state, started)
                }
                DeferredDeleteTicket::Trigger(id) => self.trigger_runtime.delete_live_trigger(id),
                DeferredDeleteTicket::DiskLaser(id) => self.destroy_disk_laser(id),
            }
        }
        self.substrate.pending_delete.finish_drain();
        for anim in self.substrate.anims.drain_local_deletes() {
            self.delete_anim_alpha_shape(anim);
        }
    }

    /// Test compatibility only.  Production has one ordinary tail drain.
    #[cfg(any(test, feature = "test-support"))]
    pub fn flush_pending_delete(&mut self) {
        self.process_pending_delete();
    }
}
