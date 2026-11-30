//! The miner row lives in the module table: construction installs it with its
//! bit, and a snapshot round trip carries it.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::miner::{CargoBale, Miner, MinerConfig, MinerKind, ResourceType};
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
fn construction_installs_a_miner_row_that_carries_its_bit() {
    let rules = miner_rules();
    let mut sim = Simulation::with_seed(0x51_7CC0);
    let id = spawn_harvester(&mut sim, &rules);
    let row = sim.substrate.miner(id).expect("a miner row");
    assert_eq!(row.kind(), MinerKind::War);
    assert!(row.cargo().is_empty());
    let bit = crate::sim::entity_layout::BuiltinModule::Miner.index();
    assert!(
        sim.substrate
            .entities
            .get(id)
            .expect("constructed")
            .modules
            .contains(bit),
        "the installer writes the bit with the row"
    );
}

#[test]
fn snapshot_round_trip_keeps_the_miner_row() {
    let rules = miner_rules();
    let mut sim = Simulation::with_seed(0x51_7CC0);
    let id = spawn_harvester(&mut sim, &rules);
    let mut miner = Miner::new(MinerKind::War, &MinerConfig::default(), 0);
    miner.set_cargo_for_test(vec![CargoBale {
        tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
        resource_type: ResourceType::Ore,
        value: 25,
    }]);
    sim.substrate.install_miner(id, Some(miner));
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "miner row", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored
        .restore_after_snapshot_load()
        .expect("valid miner fixture");
    let row = restored.substrate.miner(id).expect("restored row");
    assert_eq!(row.cargo().len(), 1);
    assert_eq!(row.cargo()[0].value, 25);
}

#[test]
fn an_entity_without_the_module_gets_no_row() {
    let mut sim = Simulation::with_seed(0x51_7CC0);
    let civilian = crate::sim::game_entity::GameEntity::test_default(9, "E1", "Americans", 4, 5);
    sim.substrate.entities.insert(civilian);
    assert!(sim.substrate.miner(9).is_none());
}
