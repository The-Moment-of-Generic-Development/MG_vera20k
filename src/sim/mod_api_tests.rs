//! ModuleTrail-proposal v2, stage M2: a module provides a named capability
//! through the fixed registration entry, the engine merges the claims, and a
//! caller reaches the answer by name with a plain \`fn\` pointer — the typed
//! answer crossing back through the read-only reflection module.
//!
//! The tests below are the M2 success criteria: \`list\` is observable, a
//! duplicate or empty name is *refused* (not asserted away), an unknown name
//! answers \`UnknownName\`, and the miner pilot answers end to end.

use crate::sim::entity_layout::ModuleIndex;
use crate::sim::entity_layout_class::EntityHandle;
use crate::sim::miner::{
    Miner, MinerConfig, MinerKind, MinerState, MinerStatusView, STATUS_CAPABILITY,
};
use crate::sim::mod_api::reflection::ReflectError;
use crate::sim::mod_api::{
    CallArgs, CallEntry, CallResult, Callee, LifecycleCaps, ModuleClaims, ModuleRegistrar,
    QueryCtx, ReflectValue, Reflected, RegisterError, ReleaseCtx, UpdateCtx, api_tables,
    merge_claims, merge_claims_in_order, tables_for_catalog_ordered,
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
    let tables = api_tables();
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
    substrate
        .entities
        .insert(crate::sim::game_entity::GameEntity::test_default(
            7,
            "HARV",
            "Americans",
            4,
            5,
        ));
    substrate.install_miner(7, Some(miner));

    let answer = api_tables().query(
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

    let declined = api_tables().query(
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
    let answer = api_tables().query("no.such.op", CallArgs::default(), substrate.store_set());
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
    for pack in ["ares", "phobos_attach_effect", "shield"] {
        assert!(
            catalog.by_name(pack).is_some(),
            "pack {pack} declares its row in every build"
        );
    }
    // External rows number by canonical name order (§2.5.5), so linking the same
    // packs in a different order records the same indices and the same save.
    let external_names: Vec<&'static str> = catalog
        .iter()
        .filter(|row| row.index.get() >= crate::sim::entity_layout::BUILTIN_MODULE_COUNT)
        .map(|row| row.name)
        .collect();
    let mut sorted = external_names.clone();
    sorted.sort_unstable();
    assert_eq!(external_names, sorted, "external rows number by name");
    assert!(
        catalog.registry().by_name("phobos_attach_effect").is_some(),
        "the registry names the module the save bits refer to"
    );
    // A build without `phobos` has no shield state, but the pack claims the same
    // construction row there too (§2.4.1d): the hash and the save manifest name
    // one module set in every build, and the snapshot layout is what refuses a
    // cross-build save.
    assert_eq!(
        api_tables().lifecycle.construction.len(),
        3,
        "ares, phobos_attach_effect and shield claim construction in every build"
    );
}

/// M3: every catalog module owns an update slot; with no anchor declared the
/// chain is catalog order, and an unclaimed module leaves an inert placeholder.
#[test]
fn every_catalog_module_owns_an_update_slot() {
    let catalog = crate::sim::external_modules::table();
    let slots = &api_tables().lifecycle.update;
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
    assert_eq!(api_tables().lifecycle.claimed_updates(), 0);
}

static UPDATE_ORDER: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());

fn record_first(_ctx: &mut UpdateCtx<'_>) {
    UPDATE_ORDER.lock().expect("order lock").push(1);
}

fn record_second(_ctx: &mut UpdateCtx<'_>) {
    UPDATE_ORDER.lock().expect("order lock").push(2);
}

static RELEASED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

fn record_release(ctx: &mut ReleaseCtx<'_>) {
    RELEASED.lock().expect("release lock").push(ctx.stable_id());
}

fn panic_release(_ctx: &mut ReleaseCtx<'_>) {
    panic!("release hook failed");
}

static RELEASE_STEPS: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

fn record_release_step(ctx: &mut ReleaseCtx<'_>) {
    RELEASE_STEPS
        .lock()
        .expect("release steps lock")
        .push(ctx.stable_id());
}

/// The batch runs claimed slots in the chain order it was built with and skips
/// placeholders: one module between the two claimed ones leaves no gap and no
/// call, and a chain that ranks the last module first reverses the calls.
#[test]
fn run_update_runs_claimed_slots_and_skips_placeholders() {
    UPDATE_ORDER.lock().expect("order lock").clear();
    let mut first = claim(4, "first.op");
    first.lifecycle = LifecycleCaps::update(record_first);
    let middle = claim(5, "middle.op");
    let mut last = claim(6, "last.op");
    last.lifecycle = LifecycleCaps::update(record_second);
    // §2.5.4: the chain permutes rows without moving identity.
    let chain = [module(6), module(4)];
    let tables = merge_claims_in_order([first, middle, last], &chain).expect("distinct names");

    let mut substrate = ObjectSubstrate::new();
    let mut ctx = UpdateCtx::new(&mut substrate, 1);
    assert_eq!(ctx.frame(), 1);
    assert_eq!(tables.run_update(&mut ctx), 2);
    assert_eq!(
        *UPDATE_ORDER.lock().expect("order lock"),
        vec![2, 1],
        "declared chain order, placeholder skipped"
    );
}

static SEEN_MODULES: std::sync::Mutex<Vec<(u8, Vec<u64>)>> = std::sync::Mutex::new(Vec::new());

/// Record which chain row ran and the objects that declare it (§2.5.1).
fn record_own_module(ctx: &mut UpdateCtx<'_>) {
    let module = ctx.module().expect("a chain step knows its module");
    let ids = ctx
        .own_entity_ids()
        .expect("a chain step knows its objects");
    SEEN_MODULES
        .lock()
        .expect("seen lock")
        .push((module.get(), ids));
}

/// Each update step walks what declares it, not the whole store: the bitmap
/// answers which entities carry the step's own module (§2.5.1, §2.5.5).
#[test]
fn an_update_hook_walks_exactly_the_entities_that_declare_it() {
    SEEN_MODULES.lock().expect("seen lock").clear();
    let mut first = claim(4, "first.op");
    first.lifecycle = LifecycleCaps::update(record_own_module);
    let mut second = claim(5, "second.op");
    second.lifecycle = LifecycleCaps::update(record_own_module);
    let tables = merge_claims([first, second]).expect("distinct names");

    let mut substrate = ObjectSubstrate::new();
    substrate
        .entities
        .insert(crate::sim::game_entity::GameEntity::test_default(
            11,
            "MTNK",
            "Americans",
            1,
            1,
        ));
    substrate.note_module_index(11, module(4), true);
    substrate
        .entities
        .insert(crate::sim::game_entity::GameEntity::test_default(
            12,
            "MTNK",
            "Americans",
            2,
            2,
        ));
    substrate.note_module_index(12, module(5), true);
    substrate
        .entities
        .insert(crate::sim::game_entity::GameEntity::test_default(
            13,
            "MTNK",
            "Americans",
            3,
            3,
        ));
    substrate.note_module_index(13, module(4), true);
    substrate.note_module_index(13, module(5), true);

    let mut ctx = UpdateCtx::new(&mut substrate, 1);
    assert_eq!(ctx.module(), None, "outside a step there is no module");
    assert_eq!(ctx.own_entity_ids(), None, "and no object set");
    assert_eq!(tables.run_update(&mut ctx), 2);
    assert_eq!(
        ctx.module(),
        None,
        "the batch clears the row it entered, so no step sees another's identity"
    );
    assert_eq!(
        *SEEN_MODULES.lock().expect("seen lock"),
        vec![(4, vec![11, 13]), (5, vec![12, 13])],
        "each step sees its own declaring objects, ascending"
    );
}

static SEEN_ROWS: std::sync::Mutex<Vec<(u8, Vec<u64>, Vec<EntityHandle>)>> =
    std::sync::Mutex::new(Vec::new());

/// Record the step's rows: the ids its module store keys and the handles its
/// row reads go through (§2.5.7).
fn record_own_rows(ctx: &mut UpdateCtx<'_>) {
    let module = ctx.module().expect("a chain step knows its module");
    let rows = ctx.own_rows().expect("a chain step knows its rows");
    SEEN_ROWS.lock().expect("rows lock").push((
        module.get(),
        rows.iter().map(|(_, id)| *id).collect(),
        rows.iter().map(|(handle, _)| *handle).collect(),
    ));
}

/// One walk answers both halves of a step's question: the id its store keys and
/// the handle whose slot reads the row, so the step never looks an id up to find
/// its own object (§2.5.7).
#[test]
fn an_update_step_reads_its_rows_by_handle() {
    SEEN_ROWS.lock().expect("rows lock").clear();
    let mut only = claim(4, "rows.op");
    only.lifecycle = LifecycleCaps::update(record_own_rows);
    let tables = merge_claims([only]).expect("distinct names");

    let mut substrate = ObjectSubstrate::new();
    for (id, category) in [
        (11u64, crate::map::entities::EntityCategory::Unit),
        (12, crate::map::entities::EntityCategory::Structure),
    ] {
        substrate.entities.insert(
            crate::sim::game_entity::GameEntity::test_default_of_category(
                id,
                "MTNK",
                "Americans",
                1,
                1,
                category,
            ),
        );
        substrate.note_module_index(id, module(4), true);
    }
    let expected = substrate.module_rows_in_storage_order(module(4));
    assert_eq!(expected.len(), 2, "both rows declare the module");

    let mut ctx = UpdateCtx::new(&mut substrate, 1);
    assert_eq!(tables.run_update(&mut ctx), 1, "the claimed step ran");
    drop(ctx);

    let seen = SEEN_ROWS.lock().expect("rows lock").clone();
    assert_eq!(seen.len(), 1, "one step recorded once");
    let (ran, ids, handles) = &seen[0];
    assert_eq!(*ran, 4);
    assert_eq!(
        ids,
        &expected.iter().map(|(_, id)| *id).collect::<Vec<_>>(),
        "the step sees its own ids in storage order"
    );
    assert_eq!(
        handles,
        &expected
            .iter()
            .map(|(handle, _)| *handle)
            .collect::<Vec<_>>(),
        "and the handles that read those rows, from the same walk"
    );
    for &(handle, id) in &expected {
        let row = substrate
            .entities
            .row(handle.slot)
            .expect("the handle reads its row");
        assert_eq!(row.stable_id(), id, "a handle is one row, not a search");
    }
}

/// A claimed release hook runs for the id being released, and the frozen
/// projection counts it (§2.5.3).
#[test]
fn a_claimed_release_hook_runs_for_the_released_id() {
    RELEASED.lock().expect("release lock").clear();
    let mut only = claim(4, "release.op");
    only.lifecycle = LifecycleCaps::release(record_release);
    let tables = merge_claims([only]).expect("distinct names");
    assert_eq!(tables.lifecycle.claimed_releases(), 1);
    assert_eq!(tables.snapshot().release_hooks(), 1);

    let mut substrate = ObjectSubstrate::new();
    let mut ctx = ReleaseCtx::new(&mut substrate, 42);
    assert_eq!(tables.run_release(&mut ctx), 1);
    assert_eq!(*RELEASED.lock().expect("release lock"), vec![42]);
}

static RELEASED_WITH_MODULE: std::sync::Mutex<Vec<(u8, u64)>> = std::sync::Mutex::new(Vec::new());

fn record_release_module(ctx: &mut ReleaseCtx<'_>) {
    let module = ctx.module().expect("a release step knows its module");
    RELEASED_WITH_MODULE
        .lock()
        .expect("release module lock")
        .push((module.get(), ctx.stable_id()));
}

/// A release step carries its chain row's identity (§2.5.3), set before the
/// hook and cleared after it, symmetrically to the update batch.
#[test]
fn a_release_step_knows_its_module_and_forgets_it_after() {
    RELEASED_WITH_MODULE
        .lock()
        .expect("release module lock")
        .clear();
    let mut only = claim(4, "release.op");
    only.lifecycle = LifecycleCaps::release(record_release_module);
    let tables = merge_claims([only]).expect("distinct names");

    let mut substrate = ObjectSubstrate::new();
    let mut ctx = ReleaseCtx::new(&mut substrate, 9);
    assert_eq!(ctx.module(), None, "outside a step there is no module");
    assert_eq!(tables.run_release(&mut ctx), 1);
    assert_eq!(ctx.module(), None, "the batch clears the row it entered");
    assert_eq!(
        *RELEASED_WITH_MODULE.lock().expect("release module lock"),
        vec![(4, 9)]
    );
}

/// One module panicking must not keep the next one from releasing: the chain
/// walks every row, so the count is the claimed total either way.
#[test]
fn a_panicking_release_hook_does_not_stop_the_next_module() {
    let mut bad = claim(4, "bad.release");
    bad.lifecycle = LifecycleCaps::release(panic_release);
    let mut good = claim(5, "good.release");
    good.lifecycle = LifecycleCaps::release(record_release_step);
    let tables = merge_claims([bad, good]).expect("distinct names");

    let mut substrate = ObjectSubstrate::new();
    let mut ctx = ReleaseCtx::new(&mut substrate, 7);
    assert_eq!(tables.run_release(&mut ctx), 2, "the chain walks every row");
    assert_eq!(
        *RELEASE_STEPS.lock().expect("release steps lock"),
        vec![7],
        "the second module still released"
    );
}

/// A pack that names `Update.After=` runs immediately after that stage, and the
/// frozen projection lists the same chain order the batch walks.
#[test]
fn an_anchored_pack_runs_after_the_stage_it_names() {
    let catalog = crate::sim::external_modules::build_catalog_with(&["ares", "shield"])
        .expect("linked packs");
    let declared = crate::rules::external_module::ExternalModuleDecl {
        section: "MyShield".to_string(),
        entry: "shield".to_string(),
        label: "Shield".to_string(),
        after: Some("miner".to_string()),
        priority: 0,
    };
    let order = crate::sim::module_assembly::plan_update_order(&catalog, &[declared])
        .expect("the anchor names a module in this catalog");
    let tables = tables_for_catalog_ordered(&catalog, &order).expect("claims merge");
    let names: Vec<&str> = tables
        .snapshot()
        .modules()
        .iter()
        .map(|row| row.name)
        .collect();
    let miner = names
        .iter()
        .position(|name| *name == "miner")
        .expect("miner row");
    assert_eq!(
        names[miner + 1],
        "shield",
        "the anchored pack runs right after the stage it names"
    );
}

/// The frozen snapshot is a projection, not a second authority: it lists every
/// hosted module, names the pilot's capability owner, and hashes the same
/// build the same way every time.
#[test]
fn api_snapshot_lists_the_hosted_modules_and_hashes_stably() {
    let catalog = crate::sim::external_modules::table();
    let miner = catalog.by_name("miner").expect("miner row").index;
    let snapshot = api_tables().snapshot();

    assert_eq!(snapshot.modules().len(), catalog.len());
    assert_eq!(snapshot.update_rows().len(), catalog.len());
    let status = snapshot
        .capability(STATUS_CAPABILITY)
        .expect("the pilot's capability is in the snapshot");
    assert_eq!(status.owner, miner);
    assert_eq!(
        snapshot.claimed_updates(),
        0,
        "no module claims an update hook yet"
    );

    assert_ne!(snapshot.hash(), 0);
    assert_eq!(snapshot.hash(), api_tables().snapshot().hash());
}

/// The snapshot hash is the thing a save manifest or the rules digest records,
/// so a new capability or a newly claimed update hook has to change it.
#[test]
fn a_new_capability_or_update_claim_changes_the_snapshot_hash() {
    let base = merge_claims([claim(0, "test.one")]).expect("unique name");

    let mut extended_claim = claim(1, "test.two");
    extended_claim.lifecycle = LifecycleCaps::update(record_first);
    let extended = merge_claims([claim(0, "test.one"), extended_claim]).expect("unique names");

    assert_eq!(base.snapshot().capabilities().len(), 1);
    let names: Vec<&str> = extended
        .snapshot()
        .capabilities()
        .iter()
        .map(|row| row.name)
        .collect();
    assert_eq!(
        names,
        vec!["test.one", "test.two"],
        "capability rows are name-ordered"
    );
    assert_eq!(extended.snapshot().claimed_updates(), 1);
    assert_ne!(
        base.snapshot().hash(),
        extended.snapshot().hash(),
        "the hash covers capabilities, update claims and the module rows"
    );
}
