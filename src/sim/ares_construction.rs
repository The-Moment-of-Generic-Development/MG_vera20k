//! Ares construction module: the Ares-specific halves of Techno construction,
//! moved out of the native phase waterfall into the external-module catalog.
//!
//! One owner: this module owns every Ares tail of `install_techno_components`
//! — the construct-time overrides (factory Country, TurretROT, sell rate,
//! gunner re-selection, Sides disguise, spy veterancy) and the
//! after-runtime-construction pass (academy, InitialPayload marker). The
//! native phases keep only retail behaviour and never name Ares.
//!
//! Native evidence: the same hooks quoted in the former phase comments —
//! TechnoClass_Init_1 1004A530 (payload), ApplyAcademy 10020750,
//! UnitClass_CTOR_TurretROT 1004BC40 / AircraftClass_Init_TurretROT 10048AC0,
//! TechnoExt Init 1004A776 (factory Country), Building sell-rate, spy
//! veterancy 100237C0/10023600/100236D0, Sides_Disguise 1002F9C0.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::world::InstallCtx;
use crate::sim::world::Simulation;

/// Ares pack entry: declare the `ares` module and its SDK claims
/// (ModuleTrail v2 M0: the construction hook moved from the catalog's
/// `on_construct` field onto the registrar's `lifecycle.construction`).
pub fn register_external_modules(
    catalog: &mut crate::sim::game_entity::external_modules::ModuleCatalogBuilder,
) {
    catalog.declare_external_sdk(
        "ares",
        |entity| entity.seldom.ares.is_stored(),
        sdk_register,
    );
}

/// The `ares` module's fixed SDK registration entry: the construction hook
/// (its only engine-driven lifecycle claim; the runtime tail
/// `ares_after_runtime_construct` stays a construction-driver call, after
/// `sync_module_bits`, where retail's Init tail runs).
fn sdk_register(reg: &mut crate::sim::mod_api::ModuleRegistrar<'_>) {
    reg.lifecycle(crate::sim::mod_api::LifecycleCaps::construction(on_construct));
}

/// The Ares halves of construction, in the order their native hooks run in
/// the retail sequence. Every branch re-checks `rules.ares()` (or
/// `ares_form()` where Ares only hooks the new-style rules) so a non-Ares
/// rule set is untouched.
fn on_construct(ctx: &mut InstallCtx<'_>) {
    if !ctx.rules.ares() {
        return;
    }
    factory_country(ctx);
    secondary_turret_rot(ctx);
    building_sell_rate(ctx);
    gunner_reselection(ctx);
    sides_disguise(ctx);
    spy_veterancy(ctx);
}

/// Ares TechnoExt Init (1004A776..1004A791): the retained factory Country of
/// the owner's house (ParentCountry projection). Capture never rewrites it;
/// the MCV/slave conversion transfer is the only other writer.
fn factory_country(ctx: &mut InstallCtx<'_>) {
    ctx.ge
        .initialize_factory_country(ctx.houses.get(&ctx.ge.owner()).and_then(|house| {
            crate::sim::factory_owners::parent_or_self_country(
                ctx.rules,
                ctx.interner.resolve(house.house_type_id()),
            )
        }));
}

/// Ares 3.0 UnitClass_CTOR_TurretROT (1004BC40, hook 0x735584) and
/// AircraftClass_Init_TurretROT (10048AC0, hook 0x413FFA): the secondary
/// controller gets `TurretROT=` where the native phase wrote `ROT=`.
/// The native phase already installed `barrel_facing` with the retail ROT;
/// this pass overwrites the rate of that controller.
fn secondary_turret_rot(ctx: &mut InstallCtx<'_>) {
    let category = ctx.category();
    let Some(obj) = ctx.obj else {
        return;
    };
    if !matches!(category, EntityCategory::Unit | EntityCategory::Aircraft) {
        return;
    }
    if GameEntity::type_has_secondary_facing(obj, category)
        && let Some(secondary) = ctx.ge.barrel_facing.as_mut()
    {
        secondary.set_rot(obj.secondary_turn_rate());
    }
}

/// Ares' building sale rate, which the body folds into its hash once bound.
fn building_sell_rate(ctx: &mut InstallCtx<'_>) {
    let category = ctx.category();
    let Some(obj) = ctx.obj else {
        return;
    };
    if category == EntityCategory::Structure && ctx.rules.ares_form() {
        ctx.ge
            .bind_building_sell_rate(ctx.rules.buildup_sell_rate(&obj.id));
    }
}

/// The Ares gunner flag of the shared selector (charge-type gate).
fn gunner_reselection(ctx: &mut InstallCtx<'_>) {
    let category = ctx.category();
    let Some(obj) = ctx.obj else {
        return;
    };
    if category == EntityCategory::Unit && obj.gunner {
        ctx.ge.set_gunner_weapon(0, obj, true);
    }
}

/// Ares 3.0 Sides_Disguise (1002F9C0, hook 0x6F422F) wears the owner house's
/// GetDisguise instead of the retail side table. The native phase already
/// wore the retail disguise; this pass re-wears the Ares one when the rule
/// set provides it.
fn sides_disguise(ctx: &mut InstallCtx<'_>) {
    let Some(obj) = ctx.obj else {
        return;
    };
    if !(obj.can_disguise && obj.perma_disguise) {
        return;
    }
    let Some(side) = ctx.houses.get(&ctx.ge.owner()).map(|h| h.side_index()) else {
        return;
    };
    if let Some(value) = ctx.rules.side_disguise(side)
        && let Some(name) = value
    {
        let worn = Some(ctx.interner.intern(name));
        let owner = ctx.ge.owner();
        let frame = ctx.frame();
        crate::sim::module_rows::disguise_row_mut(ctx.module_rows, ctx.ge, frame)
            .wear_from_construction(worn, owner);
    }
}

/// Ares 3.0 100237C0, 10023600 and 100236D0 (hooks 0x00735678 and
/// 0x0074689B, 0x00413FD2, 0x00442D1B): the owner's SpyEffect veterancy
/// (HouseExt +0x48..+0x4A, `sim::spy_infiltration`) makes a `Trainable=`
/// naval unit, aircraft or building veteran too.
fn spy_veterancy(ctx: &mut InstallCtx<'_>) {
    let Some(obj) = ctx.obj else {
        return;
    };
    let category = ctx.category();
    if obj.trainable
        && ctx
            .houses
            .get(&ctx.ge.owner())
            .is_some_and(|house| match category {
                EntityCategory::Unit => obj.naval && house.naval_veterancy(),
                EntityCategory::Aircraft => house.aircraft_veterancy(),
                EntityCategory::Structure => house.building_veterancy(),
                EntityCategory::Infantry => false,
            })
        && ctx.ge.veterancy.rank_kind() != crate::sim::combat::veterancy::VeterancyRank::Veteran
        && ctx.ge.veterancy.rank_kind() != crate::sim::combat::veterancy::VeterancyRank::Elite
    {
        ctx.ge.veterancy.set_veteran();
    }
}

impl Simulation {
    /// The Ares tail of a runtime construction, after `sync_module_bits`:
    /// academy bonuses (10020750) and the InitialPayload marker of a
    /// frame-nonzero placement-scope construction (1004A530). Non-Ares rule
    /// sets are untouched. The driver in `construction.rs` calls only this.
    pub(crate) fn ares_after_runtime_construct(
        &self,
        ge: &mut GameEntity,
        obj: &ObjectType,
        rules: &RuleSet,
    ) {
        if !rules.ares() {
            return;
        }
        self.apply_ares_academy(ge, obj, rules);
        // Ares TechnoClass_Init_1 (1004A530, hook 0x6F407D): an object
        // constructed inside the A8E7AC scope after frame 0 (a conversion
        // or deploy product) never makes an InitialPayload. A map's authored
        // objects are constructed at frame 0 (`sim::ares_transports`).
        if self.object_placement_scope_active() && self.session.binary_frame() != 0 {
            ge.seldom.ares.ares_initial_payload.mark_created();
        }
    }
}
