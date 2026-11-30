//! §2.5.3: the slot state machine, the consuming release handle and the
//! isolation layer an extension's release step runs inside.

use super::{EntityStore, ReleaseStart, SlotState};
use crate::sim::game_entity::GameEntity;
use crate::sim::world::release::isolate_extension;
use std::cell::Cell;

fn store_with_one_entity() -> (EntityStore, u64) {
    let mut store = EntityStore::new();
    let id = store.insert(GameEntity::test_default(7, "HARV", "Americans", 10, 10));
    (store, id)
}

#[test]
fn a_release_walks_the_slot_alive_to_releasing_to_released() {
    let (mut store, id) = store_with_one_entity();
    assert_eq!(store.slot_state(id), Some(SlotState::Alive));
    assert_eq!(
        store.begin_release(id),
        ReleaseStart::Started,
        "an Alive slot begins its release"
    );
    assert_eq!(store.slot_state(id), Some(SlotState::Releasing));
    assert_eq!(
        store.begin_release(id),
        ReleaseStart::AlreadyReleasing,
        "beginning twice does not start a second release"
    );
    let entity = store
        .release_entity(id)
        .expect("the releasing slot hands out its handle")
        .into_entity()
        .expect("the row leaves the store");
    assert_eq!(entity.stable_id(), id);
    assert!(store.get(id).is_none());
    assert_eq!(store.released_rows(), 1, "the slot is Released, not Vacant");
}

#[test]
fn a_slot_taken_by_its_release_is_reused_as_alive() {
    let (mut store, id) = store_with_one_entity();
    assert_eq!(store.begin_release(id), ReleaseStart::Started);
    store
        .release_entity(id)
        .expect("a releasing slot hands out its handle")
        .into_entity();
    assert_eq!(store.released_rows(), 1);
    let again = store.insert(GameEntity::test_default(7, "HARV", "Americans", 10, 10));
    assert_eq!(again, id);
    assert_eq!(store.slot_state(again), Some(SlotState::Alive));
    assert_eq!(store.released_rows(), 0, "the reused slot is Alive again");
}

#[test]
fn an_alive_slot_does_not_hand_out_a_release_handle() {
    let (mut store, id) = store_with_one_entity();
    assert!(
        store.release_entity(id).is_none(),
        "the handle needs begin_release first, so the slot cannot skip Releasing"
    );
    assert_eq!(store.slot_state(id), Some(SlotState::Alive));
}

#[test]
fn a_slot_that_left_the_store_has_no_release_handle() {
    let (mut store, id) = store_with_one_entity();
    assert_eq!(store.begin_release(id), ReleaseStart::Started);
    store.release_entity(id).expect("releasing").into_entity();
    assert_eq!(
        store.begin_release(id),
        ReleaseStart::Absent,
        "an id no slot holds cannot begin a release"
    );
    assert!(
        store.release_entity(id).is_none(),
        "an id no slot holds cannot be released twice"
    );
}

#[test]
#[should_panic(expected = "dropped without into_entity")]
fn a_release_handle_dropped_unfinished_is_caught() {
    let (mut store, id) = store_with_one_entity();
    assert_eq!(store.begin_release(id), ReleaseStart::Started);
    let _leaked = store
        .release_entity(id)
        .expect("a releasing slot hands out its handle");
}

#[test]
fn an_extension_step_that_panics_does_not_stop_the_chain() {
    let steps = Cell::new(0);
    assert!(!isolate_extension("panicking extension", || {
        steps.set(steps.get() + 1);
        panic!("the extension blew up");
    }));
    assert!(isolate_extension("next step", || {
        steps.set(steps.get() + 1)
    }));
    assert_eq!(steps.get(), 2, "the chain ran the step after the panic");
}
/// §2.5.4: the module walk skips a slot whose release is in flight — the row is
/// on its way out, so a step must not see it as a module owner.
#[test]
fn a_releasing_slot_is_not_walked_as_a_module_owner() {
    use crate::sim::entity_layout::BuiltinModule;
    use crate::sim::world::ObjectSubstrate;
    let mut substrate = ObjectSubstrate::new();
    let id = substrate
        .entities
        .insert(GameEntity::test_default(7, "HARV", "Americans", 10, 10));
    substrate.note_module_index(id, BuiltinModule::Miner.index(), true);
    assert_eq!(
        substrate.ids_with_module(BuiltinModule::Miner.index()),
        vec![id],
        "an Alive slot that declares the module is walked"
    );
    assert_eq!(substrate.entities.begin_release(id), ReleaseStart::Started);
    assert!(
        substrate
            .ids_with_module(BuiltinModule::Miner.index())
            .is_empty(),
        "a Releasing slot is left out of the walk"
    );
}
