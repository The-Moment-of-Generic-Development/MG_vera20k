//! The life-state read model (`lifecycle::Presence`): four legal states,
//! one exit. Every death leaves through `DeadLimbo`, whatever its route.

use super::{Simulation, insert_entity};
use crate::map::entities::EntityCategory;
use crate::sim::world::lifecycle::Presence;

fn presence_of(sim: &Simulation, id: u64) -> Presence {
    sim.substrate.entities.get(id).unwrap().lifecycle.presence()
}

/// A constructed object is in Limbo; the fixture's occupancy put is a Reveal
/// in all but name, and the two bytes alone decide which state it reads.
#[test]
fn the_two_bytes_name_exactly_four_states() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    assert_eq!(presence_of(&sim, 1), Presence::Limbo);
    sim.add_entity_occupancy(1);
    assert_eq!(presence_of(&sim, 1), Presence::Placed);
    // UnMark (`0x005F5990`) clears +74 only: InLimbo stays false, so the
    // object reads `Placed` while off-cell, exactly as the bytes say.
    sim.remove_entity_occupancy(1);
    assert_eq!(presence_of(&sim, 1), Presence::Placed);
}

/// UnInit is Limbo then the Alive clear (`0x005F4D30`, `0x005F6625`): an
/// object that was placed and one that was already hidden both end `DeadLimbo`,
/// never `Dying`, and stay resolvable until the drain.
#[test]
fn every_uninit_exits_through_dead_limbo() {
    let mut placed = Simulation::new();
    insert_entity(&mut placed, 1, EntityCategory::Unit);
    placed.add_entity_occupancy(1);
    placed.uninit(1);
    assert_eq!(presence_of(&placed, 1), Presence::DeadLimbo);
    assert!(placed.substrate.entities.contains(1));

    let mut hidden = Simulation::new();
    insert_entity(&mut hidden, 1, EntityCategory::Unit);
    hidden.uninit(1);
    assert_eq!(presence_of(&hidden, 1), Presence::DeadLimbo);
    assert!(hidden.substrate.entities.contains(1));
}

/// `Dying` — Alive cleared while still placed — is the one pair the native
/// UnInit order never produces for a stored entity. A test may install it to
/// prove the readers refuse it; production has no writer.
#[test]
fn dying_is_reachable_only_through_the_test_bypass() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    sim.add_entity_occupancy(1);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .lifecycle
        .set_object_alive_for_test(false);
    assert_eq!(presence_of(&sim, 1), Presence::Dying);
}
