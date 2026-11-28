//! P1 dual-track invariants for the miner module table.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::miner::{Miner, MinerConfig, MinerKind, MinerStore};
use crate::sim::world::Simulation;

fn miner_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=HARV\n[HARV]\nStrength=200\nSpeed=4\nHarvester=yes\n",
    ))
    .expect("miner rules")
}

fn install_house(sim: &mut Simulation) -> crate::sim::intern::InternedId {
    let owner = sim.interner.intern("FIELD_HOUSE");
    let house = HouseState::new(owner, 0, None, true, 0, 10);
    sim.houses.register(house);
    owner
}

/// Construct one HARV through the real runtime pipeline and return its id.
fn spawn_harvester(sim: &mut Simulation, rules: &RuleSet) -> u64 {
    let owner = install_house(sim);
    sim.construct_object_limbo_at_height(
        "HARV",
        owner,
        6,
        5,
        0,
        0,
        rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .expect("a constructed harvester")
}

#[test]
fn construction_installs_a_miner_row_that_mirrors_the_entity_field() {
    let rules = miner_rules();
    let mut sim = Simulation::with_seed(0x51_7CC0);
    let id = spawn_harvester(&mut sim, &rules);
    let entity = sim.substrate.entities.get(id).expect("constructed");
    assert!(entity.miner.is_some(), "the entity keeps its field");
    let field = entity.miner.as_ref().unwrap();
    let row = sim.substrate.miner_store.get(id).expect("a store row");
    assert_eq!(row.kind(), field.kind());
    assert_eq!(row.kind(), MinerKind::War);
    assert_eq!(row.capacity_bales(), field.capacity_bales());
    assert!(row.cargo().is_empty());
}

#[test]
fn snapshot_load_rebuilds_the_store_from_the_entity_fields() {
    let rules = miner_rules();
    let mut sim = Simulation::with_seed(0x51_7CC0);
    let id = spawn_harvester(&mut sim, &rules);
    let mut miner = Miner::new(MinerKind::War, &MinerConfig::default(), 0);
    miner.set_cargo_for_test(vec![crate::sim::miner::CargoBale {
        tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
        resource_type: crate::sim::miner::ResourceType::Ore,
        value: 25,
    }]);
    // An in-place field write between frame tails: the store has not
    // mirrored yet (no end-of-frame sync ran). Save and restore must still
    // rebuild the row from the deserialized field.
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.miner = Some(Box::new(miner));
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "miner store", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored
        .restore_after_snapshot_load()
        .expect("valid miner fixture");
    let row = restored.substrate.miner_store.get(id).expect("rebuilt row");
    assert_eq!(row.cargo().len(), 1);
    assert_eq!(row.cargo()[0].value, 25);
}

#[test]
fn the_end_of_frame_sync_mirrors_in_place_field_writes() {
    let rules = miner_rules();
    let mut sim = Simulation::with_seed(0x51_7CC0);
    let id = spawn_harvester(&mut sim, &rules);
    // An in-place mutation the dispatch path performs (no per-write sync).
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.miner.as_mut().unwrap().set_harvesting_for_test(true);
    // Still mirrored at this point (construction's install).
    assert!(
        !sim.substrate.miner_store.get(id).unwrap().harvesting(),
        "the construction row predates the mutation"
    );
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert!(
        sim.substrate.miner_store.get(id).unwrap().harvesting(),
        "the end-of-frame sync mirrors the in-place write"
    );
    // The field and the row agree.
    let field = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .miner
        .clone()
        .unwrap();
    let row = sim.substrate.miner_store.get(id).unwrap();
    assert_eq!(field.harvesting(), row.harvesting());
    assert_eq!(field.cargo(), row.cargo());
}

#[test]
fn sync_miner_store_rebuilds_rows_from_the_entity_field_authority() {
    let rules = miner_rules();
    let mut sim = Simulation::with_seed(0x51_7CC0);
    let id = spawn_harvester(&mut sim, &rules);
    let mut store = MinerStore::default();
    // A fresh (or stale) store reconciles to the field authority.
    store.sync_miner_store(&sim.substrate.entities);
    let field = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .miner
        .clone()
        .unwrap();
    assert_eq!(
        store.get(id).map(|m| m.capacity_bales()),
        Some(field.capacity_bales())
    );
    // An entity without a miner gets no row.
    let civilian = crate::sim::game_entity::GameEntity::test_default(9, "E1", "Americans", 4, 5);
    sim.substrate.entities.insert(civilian);
    store.sync_miner_store(&sim.substrate.entities);
    assert!(store.get(9).is_none());
}
