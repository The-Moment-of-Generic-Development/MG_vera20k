//! Ordered construction phases of `install_techno_components`, split out of
//! the former procedural if-waterfall. Each phase is one native constructor
//! concern with its evidence notes; the driver in `construction.rs` runs
//! them in the fixed list order, which equals the original statement order.

use super::construction::ComponentOrigin;
use super::install_ctx::InstallCtx;
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::object_type::ObjectType;
use crate::sim::animation::{Animation, SequenceKind};
use crate::sim::game_entity::GameEntity;
use crate::sim::miner::{Miner, MinerConfig, miner_kind_for_object};
use crate::sim::movement::locomotor::LocomotorState;

/// InitManagers6F3F40 classifies the owner after construction; it does not
/// manufacture either discovery-history byte. The launch-owned current house
/// is distinct from the notification/viewer binding.
pub(super) fn classify_owner_discovery(ctx: &mut InstallCtx<'_>) {
    let owner_is_playing = ctx.session.current_house() == Some(ctx.ge.owner());
    ctx.ge.seldom.discovery.classify_owner(owner_is_playing);
}

/// The building owner Country array index (`initialize_building_loss_index`).
/// (The Ares factory-Country half of the former waterfall is the external
/// `ares` module's construct hook.)
pub(super) fn house_country_projection(ctx: &mut InstallCtx<'_>) {
    let category = ctx.category();
    // Building InitManagers442C48..442C5C records the owner's Country
    // array index (+0xB8), not its House registration index. Capture and
    // snapshot restoration retain this value; only construction runs here.
    if category == EntityCategory::Structure
        && let Some(country) = ctx
            .houses
            .get(&ctx.ge.owner())
            .and_then(|house| house.country())
        && let Some(index) = ctx.rules.country_index(ctx.interner.resolve(country))
    {
        ctx.ge.initialize_building_loss_index(i32::from(index.0));
    }
}

/// The shared type projection: tracking/scoring flags, sight stamp, crush,
/// mover, removal and building cell facts.
pub(super) fn type_projection(ctx: &mut InstallCtx<'_>) {
    ctx.ge.refresh_type_projection(ctx.obj, ctx.rules);
}

/// The class constructors' ROT writes: body `Set_ROT`, the retail secondary
/// turret ROT and the aircraft dual snap. (The Ares `TurretROT=` override of
/// the secondary controller is the external `ares` module's construct hook.)
pub(super) fn facing_rot(ctx: &mut InstallCtx<'_>) {
    let category = ctx.category();
    let initial = ctx.ge.body_facing.destination();
    // The class constructor's one `+0x388` rate write (`Set_ROT`): `ROT=`
    // for a unit (`0x00735579`), an aircraft (`0x00413FE7`) and a building
    // (`BuildingClass::Init`, `0x00442CA5`, without testing `Turret=`: a
    // turretless building's `+0x388` is the body Mission_Attack aims and
    // ReceiveDamage's retaliation turns); 127 for infantry (`0x00517BC5`).
    if let Some(obj) = ctx.obj {
        ctx.ge.set_body_facing_rot(obj.turret_rot);
    }
    if let Some(obj) = ctx
        .obj
        .filter(|obj| GameEntity::type_has_secondary_facing(obj, category))
    {
        let rot = obj.turret_rot;
        let mut secondary = crate::sim::movement::FacingClass::new(initial, rot);
        if category == EntityCategory::Aircraft {
            // Aircraft413FD2..414015 supplies ROT to BOTH controllers;
            // Unlimbo414310 -> Foot4D7170 -> Techno6F6DAA snaps Primary;
            // Aircraft414417 snaps Secondary. Both timers retain this frame.
            let frame = ctx.frame();
            ctx.ge.body_facing.snap(initial, frame);
            secondary.snap(initial, frame);
        }
        ctx.ge.barrel_facing = Some(secondary);
    }
}

/// Infantry sub-cell placement: authored holds its reader spot, runtime
/// reserves none until Unlimbo.
pub(super) fn infantry_sub_cell(ctx: &mut InstallCtx<'_>) {
    let category = ctx.category();
    if category != EntityCategory::Infantry {
        return;
    }
    match ctx.origin {
        ComponentOrigin::Authored { sub_cell, .. } => {
            ctx.ge.seldom.sub_cell.hold(sub_cell);
            let (lx, ly) = crate::util::lepton::subcell_lepton_offset(ctx.ge.sub_cell());
            ctx.ge.position.put_cell_offset(lx, ly);
        }
        ComponentOrigin::Runtime => {
            // Infantry51DFF0 chooses the spot only at Unlimbo, from
            // the caller's actual XY/Z and live occupation bytes.
            // Constructor-held objects reserve no spot and retain
            // their requested XY until the shared placement boundary.
            ctx.ge.seldom.sub_cell.release();
        }
    }
}

/// SHP vehicles also need animation for walk/attack frame cycling.
pub(super) fn shp_vehicle_animation(ctx: &mut InstallCtx<'_>) {
    if !ctx.ge.is_voxel()
        && matches!(
            ctx.category(),
            EntityCategory::Unit | EntityCategory::Aircraft
        )
    {
        ctx.ge.animation = Some(Animation::new(SequenceKind::Stand));
    }
}

/// The locomotor install, including the runtime Ship track state.
pub(super) fn locomotor(ctx: &mut InstallCtx<'_>) {
    let category = ctx.category();
    let Some(obj) = ctx.obj else {
        return;
    };
    ctx.ge
        .seldom
        .ai_sell_repair
        .construct(category == EntityCategory::Structure && ctx.rules.has_buildup(&obj.id));
    if should_construct_locomotor(category, obj) {
        ctx.ge.locomotor = Some(LocomotorState::from_object_type(obj, ctx.frame()));
        if matches!(ctx.origin, ComponentOrigin::Runtime)
            && ctx
                .ge
                .locomotor
                .as_ref()
                .is_some_and(|locomotor| locomotor.active_kind() == LocomotorKind::Ship)
        {
            ctx.ge
                .locomotor
                .as_mut()
                .unwrap()
                .ensure_installed_track_state();
        }
    }
}

/// A map Unit's or Infantry's OnBridge (`UnitClass::Read_INI` `0x007434F3`,
/// `InfantryClass::Read_INI` `0x0051FDB2`). Runs after the locomotor
/// install, as in the original waterfall.
pub(super) fn authored_bridge(ctx: &mut InstallCtx<'_>) {
    if let ComponentOrigin::Authored {
        bridge_deck: Some(_),
        ..
    } = ctx.origin
    {
        if let Some(loco) = &mut ctx.ge.locomotor {
            loco.store_ground_layer(true);
        }
        ctx.ge.on_bridge.store(true);
    }
}

/// Structure constructor facts: radio contact capacity, gate/bunker runtimes,
/// construction control and the authored idle body.
pub(super) fn structure_constructor_facts(ctx: &mut InstallCtx<'_>) {
    let category = ctx.category();
    let Some(obj) = ctx.obj else {
        return;
    };
    if category != EntityCategory::Structure {
        return;
    }
    // Building43BCBD..43BCD0 calls Radio65AE60 with the signed
    // NumberOfDocks floored at one. Both authored and runtime objects
    // own their actual slots before any scan or HELLO. Original
    // constructor controls: tools/spatial_oracle/refinery_dock.json.
    ctx.ge.seldom.radio_contacts =
        crate::sim::radio::Contacts::with_capacity(obj.dock_contact_capacity() as usize);
    if obj.gate {
        ctx.ge.building.building_gate = Some(
            crate::sim::game_entity::BuildingGateRuntime::at_frame(ctx.frame()),
        );
    }
    if obj.bunker {
        ctx.ge.building.bunker_runtime =
            Some(crate::sim::docking::bunker_install::BunkerRuntime::idle());
    }
    // BuildingClass::Init_Managers, from the constructor (`0x0043BB29`):
    // no Buildup SHP clears the AI sale byte (`0x00442CBC`).
    ctx.ge
        .bind_building_construction_control(ctx.rules.buildup_control(&obj.id));
    // (Ares' sale rate is the external `ares` module's construct hook.)
    if matches!(ctx.origin, ComponentOrigin::Authored { .. }) {
        ctx.ge.initialize_building_idle_body(ctx.frame() as i32);
    }
}

/// Unit gunner selection and the shared voxel recoil write.
pub(super) fn gunner_and_recoil(ctx: &mut InstallCtx<'_>) {
    let category = ctx.category();
    let Some(obj) = ctx.obj else {
        return;
    };
    // Unit constructor735678 and InitFromType74689B initialize the empty
    // Gunner through the shared selector, including its charge-type gate.
    // (The Ares flag of that selector is the external `ares` module's
    // construct hook.)
    if category == EntityCategory::Unit && obj.gunner {
        ctx.ge.set_gunner_weapon(0, obj, false);
    }
    ctx.install_voxel_recoil(obj.recoil);
}

/// InitialAmmo/Ammo initialization for the four techno categories.
pub(super) fn ammo(ctx: &mut InstallCtx<'_>) {
    // Building InitManagers442C81..442C92 and the concrete Foot
    // constructors select InitialAmmo unless it is
    // exactly -1; otherwise Ammo. Chrono reinforcement65EC30 also reads
    // and decrements this count for ground Units (ammo module evidence).
    if matches!(
        ctx.category(),
        EntityCategory::Unit
            | EntityCategory::Infantry
            | EntityCategory::Aircraft
            | EntityCategory::Structure
    ) {
        if let Some(obj) = ctx.obj {
            ctx.ge.initialize_ammo_from_type(obj);
        }
    }
}

/// The weapon-0 Parasite warhead's own ParasiteClass (Foot+69C) from
/// construction, not from the first shot.
pub(super) fn parasite(ctx: &mut InstallCtx<'_>) {
    let Some(obj) = ctx.obj else {
        return;
    };
    // InitManagers6F40FC..6F414E: a weapon-0 Parasite warhead owns its
    // ParasiteClass (Foot+69C) from construction, not from the first shot.
    if crate::sim::combat::parasite::type_allocates_parasite(
        ctx.rules,
        obj,
        ctx.category(),
        ctx.ge.veterancy.rank(),
    ) {
        ctx.ge.parasite.allocate_class(ctx.frame());
    }
}

/// The miner component install. Dual-track (P1): the entity field stays the
/// readers' authority; the miner module table mirrors the same state.
pub(super) fn miner(ctx: &mut InstallCtx<'_>) {
    let Some(obj) = ctx.obj else {
        return;
    };
    if let Some(kind) = miner_kind_for_object(obj) {
        let mcfg = MinerConfig::default();
        let storage = obj.storage.max(0) as u16;
        let state = Miner::new(kind, &mcfg, storage);
        ctx.miner_store.install(ctx.ge.stable_id(), state.clone());
        ctx.ge.miner = Some(Box::new(state));
    }
}

/// The passenger hold install: `Cargo+114` is independent of Building
/// occupants+684 (Ctor43B8DC).
pub(super) fn passenger_hold(ctx: &mut InstallCtx<'_>) {
    let Some(obj) = ctx.obj else {
        return;
    };
    if obj.passengers > 0 {
        ctx.ge
            .passenger_role_mut()
            .install_hold(obj.passengers as u32, obj.size_limit);
    }
}

/// TechnoClass::Init_Managers' manager descriptors: capture, temporal and
/// spawn. Manager-owned children are committed after this parent enters the
/// limbo store and before its Unlimbo.
pub(super) fn manager_descriptors(ctx: &mut InstallCtx<'_>) {
    let Some(obj) = ctx.obj else {
        return;
    };
    let capture = crate::sim::capture_manager::init_capture_manager(obj, ctx.rules);
    crate::sim::module_rows::install_capture_manager_row(ctx.module_rows, ctx.ge, capture);
    ctx.ge.temporal = crate::sim::temporal::init_temporal(obj, ctx.rules);
    let spawn =
        crate::sim::spawn_manager::init_spawn_manager(obj, ctx.rules, ctx.interner, ctx.frame());
    crate::sim::module_rows::install_spawn_manager_row(ctx.module_rows, ctx.ge, spawn);
}

/// 0x006F41FE..0x006F4271: a CanDisguise=/PermaDisguise= type (stock SPY)
/// starts disguised as its owner, wearing the Rules disguise of the owner's
/// side (House+0x1E8: 0, 1, else Third). Native has no owner guard; a
/// Techno without a represented house is a fixture case. Rust never re-runs
/// this InitFromType tail (Unit slot +0x24 can); only retail [SPY], an
/// Infantry, sets the keys. (Ares 3.0 Sides_Disguise 1002F9C0, hook
/// 0x6F422F, which wears the owner house's GetDisguise instead, is the
/// external `ares` module's construct hook.)
pub(super) fn perma_disguise(ctx: &mut InstallCtx<'_>) {
    let Some(obj) = ctx.obj else {
        return;
    };
    if obj.can_disguise
        && obj.perma_disguise
        && let Some(side) = ctx.houses.get(&ctx.ge.owner()).map(|h| h.side_index())
    {
        let worn = ctx.rules.general.infantry_disguises[match side {
            0 => 0,
            1 => 1,
            _ => 2,
        }]
        .as_deref()
        .map(|name| ctx.interner.intern(name));
        let owner = ctx.ge.owner();
        let frame = ctx.frame();
        crate::sim::module_rows::disguise_row_mut(ctx.module_rows, ctx.ge, frame)
            .wear_from_construction(worn, owner);
    }
}

/// After the managers, InitFromType makes the object veteran: the country
/// list membership and the house spy-infiltration veterancy.
pub(super) fn construction_veterancy(ctx: &mut InstallCtx<'_>) {
    let Some(obj) = ctx.obj else {
        return;
    };
    let category = ctx.category();
    let house = ctx.houses.get(&ctx.ge.owner());
    // Country list membership runs first and has no Trainable/Naval
    // restriction: Infantry517CE7, Unit735604/746827, and the reached
    // Aircraft InitFromType413F98 called by constructor413E2E. Aircraft
    // read VeteranAircraft but neither of the spy flags below. Ares
    // Building Init_Managers442D1B ->100236D0 adds the current Country's
    // retained VeteranBuildings membership, also without a Trainable
    // gate. The shared Rules query owns all four categories.
    // Evidence: tools/rules_oracle/{country_veterancy,ares_country_veterancy}.md.
    if let Some(house) = house
        && ctx
            .rules
            .country_starts_veteran(ctx.interner.resolve(house.house_type_id()), obj)
    {
        ctx.ge.veterancy.set_veteran();
    }
    let veteran = obj.trainable
        && house.is_some_and(|house| match category {
            EntityCategory::Infantry => house.veteran_infantry(),
            EntityCategory::Unit => house.veteran_units() && !obj.naval,
            EntityCategory::Structure => {
                house.veteran_units() && !obj.naval && obj.undeploys_into.is_some()
            }
            _ => false,
        });
    // (The Ares SpyEffect extension that also makes a `Trainable=` naval
    // unit, aircraft or building veteran is the external `ares` module's
    // construct hook.)
    if veteran {
        ctx.ge.veterancy.set_veteran();
    }
}

/// A Foot object owns its configured locomotor independently of the parsed
/// `Speed=` scalar. `DriveLocomotionClass::Process @ 0x004B0500` and
/// `ShipLocomotionClass::Process @ 0x0069FC10` consume their class-local
/// state without a Speed gate. That state is therefore load-bearing at
/// Speed=0. InfantryClass::Constructor517A50 creates and links its
/// locomotor at 517B44..517BBA whenever its Type is nonnull, without a
/// Speed test. Other zero-speed custom Foot classes retain their existing
/// policy here.
fn should_construct_locomotor(category: EntityCategory, object: &ObjectType) -> bool {
    object.speed > 0
        || category == EntityCategory::Infantry
        || (matches!(category, EntityCategory::Unit | EntityCategory::Aircraft)
            && matches!(object.locomotor, LocomotorKind::Drive | LocomotorKind::Ship))
}

/// Keep the interner lifetimes honest for the driver.
pub(super) type InstallPhase = fn(&mut InstallCtx<'_>);

/// The retail construction sequence, in the original waterfall's exact order.
/// External modules (Ares, Phobos) append their construct hooks through the
/// module catalog; the driver runs those after this list, then
/// `sync_module_bits`.
pub(super) const INSTALL_PHASES: &[InstallPhase] = &[
    classify_owner_discovery,
    house_country_projection,
    type_projection,
    facing_rot,
    infantry_sub_cell,
    shp_vehicle_animation,
    structure_constructor_facts,
    gunner_and_recoil,
    locomotor,
    authored_bridge,
    ammo,
    parasite,
    miner,
    passenger_hold,
    manager_descriptors,
    perma_disguise,
    construction_veterancy,
    // `sync_module_bits` runs after the phase list and the external
    // construct hooks in the driver; it is not a registered phase so the
    // runtime constructor's Ares tail can observe the final module state.
];
