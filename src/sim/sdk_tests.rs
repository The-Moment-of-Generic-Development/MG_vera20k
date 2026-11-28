//! ModuleTrail-proposal v2, stage M2: a module provides a named capability
//! through the fixed registration entry, the engine merges the claims, and a
//! caller reaches the answer by name with a plain \`fn\` pointer — the typed
//! answer crossing back through the read-only reflection module.
//!
//! The tests below are the M2 success criteria: \`list\` is observable, a
//! duplicate or empty name is *refused* (not asserted away), an unknown name
//! answers \`UnknownName\`, and the miner pilot answers end to end.

use crate::sim::entity_layout::ModuleIndex;
use crate::sim::miner::{
    Miner, MinerConfig, MinerKind, MinerState, MinerStatusView, STATUS_CAPABILITY,
};
use crate::sim::sdk::reflection::ReflectError;
use crate::sim::sdk::{
    CallArgs, CallEntry, CallResult, Callee, LifecycleCaps, ModuleClaims, ModuleRegistrar,
    QueryCtx, ReflectValue, Reflected, RegisterError, UpdateCtx, merge_claims, sdk_tables,
};
use crate::sim::world::{InstallCtx, ObjectSubstrate};

/// A capability callee that answers a constant, for table-shape tests.
fn answer_one(_ctx: QueryCtx<'_>) -> CallResult {
    CallResult::Ok { value: 1 }
}

/// A construction hook that does nothing, for lifecycle-claim tests.
fn noop_construct(_ctx: &mut InstallCtx<'_>) {}

/// A second reflected schema, to show a type mismatch is reported.
#[derive(Debug)]
struct OtherAnswer;

impl Reflected for OtherAnswer {
    const TYPE_NAME: &'static str = "test.other";
}

fn module(index: u8) -> ModuleIndex {
    ModuleIndex::new(index).expect("catalog index in range")
}

fn claim(index: u8, name: &'static str) -> ModuleClaims {
    ModuleClaims {
        module: module(index),
        name: "test.module",
        lifecycle: LifecycleCaps::default(),
        provides: vec![CallEntry {
            name,
            source: module(index),
            callee: Callee::Query(answer_one),
        }],
        errors: Vec::new(),
    }
}

/// The cold path ran and the pilot's capability is listed by name.
#[test]
fn cold_registration_lists_the_miner_status_capability() {
    let tables = sdk_tables();
    assert!(
        tables.calls().names().any(|name| name == STATUS_CAPABILITY),
        "the miner module's provide reached the merged CallTable"
    );
    // The construction claims survive the merge too (Ares registers one).
    assert!(
        !tables.lifecycle.construction.is_empty(),
        "external modules' construct hooks stay in lifecycle.construction"
    );
}

/// The pilot answers end to end: name → callee → typed answer, and declines
/// an entity that has no miner row.
#[test]
fn miner_status_answers_through_the_capability() {
    let mut substrate = ObjectSubstrate::new();
    let miner = Miner::new(MinerKind::War, &MinerConfig::default(), 0);
    let capacity = miner.capacity_bales();
    substrate.miner_store.install(7, miner);

    let answer = sdk_tables().query(
        STATUS_CAPABILITY,
        CallArgs { entity: 7 },
        substrate.store_set(),
    );
    let view = answer
        .into_value()
        .expect("miner.status carries a typed answer")
        .take::<MinerStatusView>()
        .expect("the answer is a MinerStatusView");
    assert!(matches!(view.kind, MinerKind::War));
    assert_eq!(view.cargo, 0);
    assert_eq!(view.capacity, capacity);
    // No entity in the store: the FSM cursor reads as the first state.
    assert!(matches!(view.state, MinerState::SearchOre));

    let declined = sdk_tables().query(
        STATUS_CAPABILITY,
        CallArgs { entity: 404 },
        substrate.store_set(),
    );
    assert!(
        matches!(declined, CallResult::Declined),
        "no row, no answer"
    );
}

/// A name nobody provided answers \`UnknownName\` — the vocabulary is total.
#[test]
fn unknown_capability_answers_unknown_name() {
    let substrate = ObjectSubstrate::new();
    let answer = sdk_tables().query("no.such.op", CallArgs::default(), substrate.store_set());
    assert!(matches!(answer, CallResult::UnknownName));
}

/// Two modules claiming one name refuse the whole build, with every refusal
/// listed — no \`assert!\` panic during lazy initialisation.
#[test]
fn merge_claims_refuses_duplicate_names() {
    let errors = match merge_claims([claim(1, "shared.op"), claim(2, "shared.op")]) {
        Ok(_) => panic!("the duplicate must be refused"),
        Err(errors) => errors,
    };
    assert_eq!(errors.len(), 1);
    assert!(matches!(
        errors.errors()[0],
        RegisterError::DuplicateName { name: "shared.op" }
    ));
}

/// The registrar records an empty name and a second lifecycle claim instead of
/// silently keeping one.
#[test]
fn registrar_refuses_empty_name_and_double_lifecycle() {
    let mut registrar = ModuleRegistrar::for_module(module(3), "test.three");
    registrar.provide("", Callee::Query(answer_one));
    registrar.lifecycle(LifecycleCaps::construction(noop_construct));
    registrar.lifecycle(LifecycleCaps::construction(noop_construct));
    let errors = match merge_claims([registrar.take()]) {
        Ok(_) => panic!("both claims must be refused"),
        Err(errors) => errors,
    };
    assert_eq!(errors.len(), 2);
    assert!(
        errors
            .errors()
            .iter()
            .any(|error| matches!(error, RegisterError::EmptyName { .. }))
    );
    assert!(
        errors
            .errors()
            .iter()
            .any(|error| matches!(error, RegisterError::DuplicateLifecycle { .. }))
    );
}

/// A caller asking for the wrong schema gets the mismatch, not a cast.
#[test]
fn wrong_answer_type_is_reported() {
    let value = ReflectValue::of(MinerStatusView {
        state: MinerState::SearchOre,
        kind: MinerKind::War,
        cargo: 0,
        capacity: 0,
        harvesting: false,
    });
    let error = value.take::<OtherAnswer>().expect_err("wrong type");
    assert_eq!(
        error,
        ReflectError::WrongType {
            expected: OtherAnswer::TYPE_NAME,
            found: MinerStatusView::TYPE_NAME,
        }
    );
}

/// M1: every linked pack declares its module in every build, and each pack's
/// construction claim reaches the merged table. The registry has no
/// `cfg(feature = "phobos")` case, so a save records the same module indices for
/// the same game data; a pack with no game data still contributes no live module.
#[test]
fn every_linked_pack_is_declared_in_every_build() {
    let catalog = crate::sim::external_modules::table();
    let ares = catalog.by_name("ares").expect("ares pack row");
    let attach = catalog
        .by_name("phobos_attach_effect")
        .expect("attach-effect pack row");
    let shield = catalog.by_name("shield").expect("shield pack row");
    assert!(ares.index < attach.index, "packs keep declaration order");
    assert!(attach.index < shield.index, "packs keep declaration order");
    assert!(
        catalog.registry().by_name("phobos_attach_effect").is_some(),
        "the registry names the module the save bits refer to"
    );
    // `shield` declares no claims in a build without `phobos`: its state is
    // compiled out, but the row — and the index a save records — stays.
    let expected_construction = if cfg!(feature = "phobos") { 3 } else { 2 };
    assert_eq!(
        sdk_tables().lifecycle.construction.len(),
        expected_construction,
        "ares and phobos_attach_effect always claim construction"
    );
}

/// M3: every catalog module owns an update slot, in registration order, and a
/// module that has not claimed its hook leaves an inert placeholder.
#[test]
fn every_catalog_module_owns_an_update_slot() {
    let catalog = crate::sim::external_modules::table();
    let slots = &sdk_tables().lifecycle.update;
    let catalog_rows: Vec<_> = catalog.iter().map(|m| (m.index, m.name)).collect();
    let slot_rows: Vec<_> = slots.iter().map(|s| (s.module, s.name)).collect();
    assert_eq!(
        slot_rows, catalog_rows,
        "one reserved slot per catalog module, same order"
    );
    assert!(
        slots.iter().all(|slot| !slot.is_claimed()),
        "no module claims an update hook yet"
    );
    assert_eq!(sdk_tables().lifecycle.claimed_updates(), 0);
}

static UPDATE_ORDER: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());

fn record_first(_ctx: &mut UpdateCtx<'_>) {
    UPDATE_ORDER.lock().expect("order lock").push(1);
}

fn record_second(_ctx: &mut UpdateCtx<'_>) {
    UPDATE_ORDER.lock().expect("order lock").push(2);
}

/// The batch runs claimed slots in registration order and skips placeholders:
/// one module between the two claimed ones leaves no gap and no call.
#[test]
fn run_update_runs_claimed_slots_and_skips_placeholders() {
    UPDATE_ORDER.lock().expect("order lock").clear();
    let mut first = claim(4, "first.op");
    first.lifecycle = LifecycleCaps::update(record_first);
    let middle = claim(5, "middle.op");
    let mut last = claim(6, "last.op");
    last.lifecycle = LifecycleCaps::update(record_second);
    let tables = merge_claims([first, middle, last]).expect("distinct names");

    let mut substrate = ObjectSubstrate::new();
    let mut ctx = UpdateCtx {
        substrate: &mut substrate,
        frame: 1,
    };
    assert_eq!(tables.run_update(&mut ctx), 2);
    assert_eq!(
        *UPDATE_ORDER.lock().expect("order lock"),
        vec![1, 2],
        "registration order, placeholder skipped"
    );
}
