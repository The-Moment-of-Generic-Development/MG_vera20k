//! The death table's order is data (`lifecycle::removal_phases::REMOVAL_PHASES`).
//! These goldens hold it: one destroy records the phase names in the order the
//! driver ran them, and the test compares against the list the native
//! destructor statement order gives. Reordering the table, or dropping a phase,
//! fails here even when no behavior test notices.

use super::{Simulation, insert_entity};
use crate::map::entities::EntityCategory;

const UNIT_ORDER: &[&str] = &[
    "module_release",
    "build_limit_recheck",
    "aircraft_passengers",
    "leave_team",
    "slave_node",
    "object_family_expiry",
    "structure_destructor",
    "tracking_unregister",
    "foot_limbo",
    "structure_factory",
    "unit_cargo_drain",
    "unit_limbo",
    "foot_expiry_and_alive",
    "defuse_and_house_tails",
    "foot_sound_release",
    "parasite_grapple",
    "building_working_sound",
    "ares_attach_effects",
    "planner_and_slaves",
    "voice_destroyed",
    "behind_and_deploy_anims",
    "object_field_tails",
    "unregister",
    "store_removal",
];

fn phases_ran(sim: &mut Simulation, category: EntityCategory) -> Vec<&'static str> {
    let mut sim = sim;
    insert_entity(&mut sim, 1, category);
    sim.record_removal_phases_for_test();
    sim.uninit(1);
    sim.process_pending_delete();
    sim.record_removal_phases_for_test()
        .into_iter()
        .map(|(id, name)| {
            assert_eq!(id, 1, "only the destroyed object runs the table");
            name
        })
        .collect()
}

/// A Unit runs every phase: the release step, the CanBuild recheck, the Team
/// leave, the per-family expiry, tracking, the Unit destructor's own Limbo,
/// the ObjectClass tails, the Foot sound tail and the registry leave before
/// storage. The order is the native destructor statement order.
#[test]
fn a_unit_destroy_runs_the_death_table_in_order() {
    let mut sim = Simulation::new();
    assert_eq!(phases_ran(&mut sim, EntityCategory::Unit), UNIT_ORDER);
    assert!(!sim.substrate.entities.contains(1));
    assert!(sim.substrate.pending_delete.is_empty());
}

/// The category only gates what a phase does, never which phases run: an
/// Infantry's destroy walks the same table.
#[test]
fn an_infantry_destroy_runs_the_same_table() {
    let mut sim = Simulation::new();
    assert_eq!(phases_ran(&mut sim, EntityCategory::Infantry), UNIT_ORDER);
    assert!(!sim.substrate.entities.contains(1));
}
