//! Voxel recoil: the original FireAt/AI instructions establish expectations;
//! no Rust goldens. The row/bit half goes through the production owners.
use super::*;
use crate::rules::ini_parser::IniSection;
use crate::sim::entity_layout::BuiltinModule;
use crate::sim::game_entity::GameEntity;
use serde_json::Value;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/voxel_oracle/recoil.json")
}

fn config(native: &Value, name: &str) -> RecoilConfig {
    let row = if name.starts_with("control-") || name == "refire" {
        native["readers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == if name == "refire" { "control-3" } else { name })
            .unwrap()
    } else {
        &native["physical"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap()["layers"][0]
    };
    let keys = row["sections"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    let mut section = IniSection::new(name.into());
    for (key, value) in keys.as_object().unwrap() {
        section.set(key, value.as_str().unwrap());
    }
    let mut config = RecoilConfig::default();
    config.apply_pass(&section);
    config
}

fn assert_part(part: &Recoil, native: &Value, context: &str) {
    assert_eq!(
        part.state,
        native["state"].as_i64().unwrap() as i32,
        "state {context}"
    );
    assert_eq!(
        part.left,
        native["left"].as_i64().unwrap() as i32,
        "countdown {context}"
    );
    let expected: Vec<_> = native["config"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap() as i32)
        .collect();
    assert_eq!(part.control.parameters().as_slice(), expected);
    // Rendering only. Original0E7F chops stock8/3 at each f32 store; Rust
    // rounds to nearest. Pin the observed bound without emulating x87.
    for (actual, key) in [(part.step, "step_bits"), (part.travel, "travel_bits")] {
        let expected = f32::from_bits(native[key].as_u64().unwrap() as u32);
        // Deliberate rapid refires accumulate another invisible float delta.
        let tolerance = if context.starts_with("refire ") {
            0.0001
        } else {
            0.00002
        };
        assert!(
            (actual - expected).abs() <= tolerance,
            "{context} {key}: {actual} != {expected}"
        );
    }
}

#[test]
fn recoil_original_histories_cover_fire_hold_recovery_and_refire() {
    let native = corpus();
    for row in native["histories"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap();
        let config = config(&native, name);
        let mut recoil = config.enabled().then(|| VoxelRecoil::new(config));
        if let Some(recoil) = recoil.as_mut() {
            recoil.fire(true);
        }
        for (frame, expected) in row["frames"].as_array().unwrap().iter().enumerate() {
            if frame > 0
                && let Some(recoil) = recoil.as_mut()
            {
                recoil.update();
                if row["refires"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v.as_u64() == Some(frame as u64))
                {
                    recoil.fire(true);
                }
            }
            if let Some(recoil) = recoil.as_ref() {
                for (part, expected) in recoil.parts.iter().zip(expected.as_array().unwrap()) {
                    assert_part(part, expected, &format!("{name} update{frame}"));
                }
            } else {
                // A disabled type installs no row at all, so there is no
                // state to advance and no drawing input to read.
                assert!(!row["config"]["enabled"].as_bool().unwrap());
            }
        }
    }
}

#[test]
fn recoil_original_fireat_gates() {
    let native = corpus();
    for row in native["gates"].as_array().unwrap() {
        let mut section = IniSection::new("T".into());
        section.set(
            "TurretRecoil",
            if row["enabled"].as_bool().unwrap() {
                "yes"
            } else {
                "no"
            },
        );
        let mut config = RecoilConfig::default();
        config.apply_pass(&section);
        let mut recoil = config.enabled().then(|| VoxelRecoil::new(config));
        if let Some(recoil) = recoil.as_mut() {
            recoil.fire(row["has_turret"].as_bool().unwrap());
        }
        for phase in ["armed", "tick"] {
            if phase == "tick"
                && let Some(recoil) = recoil.as_mut()
            {
                recoil.update();
            }
            if let Some(recoil) = recoil.as_ref() {
                for (part, expected) in recoil.parts.iter().zip(row[phase].as_array().unwrap()) {
                    assert_part(part, expected, phase);
                }
            } else {
                assert!(!row["enabled"].as_bool().unwrap());
            }
        }
    }
}

/// §2.5.5 + E32: the recoil row and its bit are one installation, and the row
/// leaves the table with its entity.
#[test]
fn a_recoil_row_carries_its_bit_and_leaves_with_its_entity() {
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(7, "MTNK", "Americans", 10, 10));
    sim.substrate
        .entities
        .insert(GameEntity::test_default(8, "E1", "Americans", 11, 10));
    let index = BuiltinModule::VoxelRecoil.index();
    let enabled = config(corpus(), "control-3");
    sim.substrate.install_voxel_recoil(7, enabled);
    assert!(sim.substrate.voxel_recoil(7).is_some());
    assert!(
        sim.substrate
            .entities
            .get(7)
            .unwrap()
            .modules
            .contains(index)
    );
    sim.substrate.fire_voxel_recoil(7, true);
    sim.substrate.update_voxel_recoil(7);
    // A type without TurretRecoil carries neither row nor bit.
    let mut disabled = IniSection::new("E1".into());
    disabled.set("TurretRecoil", "no");
    let mut config = RecoilConfig::default();
    config.apply_pass(&disabled);
    sim.substrate.install_voxel_recoil(8, config);
    assert!(sim.substrate.voxel_recoil(8).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(8)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    // The row is presentation state and does not outlive its entity.
    sim.substrate.entities.remove(7);
    sim.substrate.forget_module_rows(7);
    assert!(sim.substrate.voxel_recoil(7).is_none());
}

/// §2.5.5 + E34: the first hit installs the damage-fire row and the same write
/// names its bit; the row leaves the table with its entity.
#[test]
fn a_damage_fire_row_carries_its_bit_and_leaves_with_its_entity() {
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(9, "GAPOWR", "Americans", 12, 10));
    let index = BuiltinModule::DamageFires.index();
    // A building nothing has hit yet carries neither the row nor its bit.
    assert!(sim.substrate.damage_fires(9).is_none());
    sim.substrate
        .damage_fires_or_insert(9)
        .expect("the fixture building is live")
        .set_slot_for_test(0, Some(77));
    assert!(
        sim.substrate
            .damage_fires(9)
            .is_some_and(|fires| fires.anim_ids()[0] == Some(77))
    );
    assert!(
        sim.substrate
            .entities
            .get(9)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    sim.substrate.entities.remove(9);
    sim.substrate.forget_module_rows(9);
    assert!(sim.substrate.damage_fires(9).is_none());
}

/// §2.5.5 + E35: entering a tube installs the row and names its bit in the same
/// write; the row leaves the table with its entity.
#[test]
fn a_low_bridge_tube_row_carries_its_bit_and_leaves_with_its_entity() {
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(11, "E1", "Americans", 14, 10));
    let index = BuiltinModule::LowBridgeTube.index();
    let state = crate::sim::movement::tube_movement::LowBridgeTubeMovementState::for_test(
        crate::map::tube_facts::TubeId(0),
        1,
        crate::sim::components::DriveCoord::cell(2, 0, 0),
    );
    // Off the tube: neither the row nor its bit.
    assert!(sim.substrate.low_bridge_tube(11).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(11)
            .unwrap()
            .modules
            .contains(index)
    );
    sim.substrate.install_low_bridge_tube(11, Some(state));
    assert_eq!(sim.substrate.low_bridge_tube(11).copied(), Some(state));
    assert!(sim.substrate.active_tube(11).is_some());
    assert!(
        sim.substrate
            .entities
            .get(11)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    sim.substrate.retire_low_bridge_tube(11);
    assert!(sim.substrate.low_bridge_tube(11).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(11)
            .unwrap()
            .modules
            .contains(index),
        "retiring the row clears its bit"
    );
    // A row cannot outlive its entity.
    sim.substrate.install_low_bridge_tube(11, Some(state));
    sim.substrate.entities.remove(11);
    sim.substrate.forget_module_rows(11);
    assert!(sim.substrate.low_bridge_tube(11).is_none());
}

/// §2.5.5 + E36: the first native angle producer materialises the rocking row
/// and the same write names its bit; the row leaves with its entity.
#[test]
fn a_rocking_row_carries_its_bit_and_leaves_with_its_entity() {
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(12, "MTNK", "Americans", 16, 10));
    let index = BuiltinModule::Rocking.index();
    // Nothing has rocked it yet: neither the row nor its bit.
    assert!(sim.substrate.rocking(12).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(12)
            .unwrap()
            .modules
            .contains(index)
    );
    let state = sim
        .substrate
        .rocking_or_insert(12)
        .expect("the fixture tank is live");
    state.set_angle_sideways(crate::util::fixed_math::SimFixed::from_num(0.25));
    assert!(
        sim.substrate
            .rocking(12)
            .is_some_and(|state| state.native_bits()[0] != 0)
    );
    assert!(
        sim.substrate
            .entities
            .get(12)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    // A row cannot outlive its entity.
    sim.substrate.entities.remove(12);
    sim.substrate.forget_module_rows(12);
    assert!(sim.substrate.rocking(12).is_none());
}
/// §2.5.5 + E37: the curtain installer names the `Invulnerability` bit with the
/// row it inserts, so the gate accepts the pair; the row leaves with its entity.
#[test]
fn a_curtain_row_carries_its_bit_and_leaves_with_its_entity() {
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(13, "MTNK", "Americans", 20, 10));
    let index = BuiltinModule::Invulnerability.index();
    // A tank the superweapons never touched carries neither row nor bit.
    assert!(sim.substrate.invulnerability(13).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(13)
            .unwrap()
            .modules
            .contains(index)
    );
    sim.substrate.install_invulnerability(
        13,
        crate::sim::superweapon::invulnerability::InvulnerabilityState::new(
            crate::sim::timer::CdTimer::started(0, 100),
            crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
        ),
    );
    assert!(sim.substrate.invulnerability(13).is_some());
    assert!(
        sim.substrate
            .entities
            .get(13)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    // A row cannot outlive its entity.
    sim.substrate.entities.remove(13);
    sim.substrate.forget_module_rows(13);
    assert!(sim.substrate.invulnerability(13).is_none());
}
/// §2.5.5 + E38: the bomb installer names the `Bomb` bit with the row it
/// inserts, and taking the bomb takes the bit with it.
#[test]
fn a_bomb_row_carries_its_bit_and_leaves_with_its_entity() {
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(14, "MTNK", "Americans", 22, 10));
    let index = BuiltinModule::Bomb.index();
    // A tank no Ivan visited carries neither row nor bit.
    assert!(sim.substrate.bomb(14).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(14)
            .unwrap()
            .modules
            .contains(index)
    );
    sim.substrate
        .install_bomb(14, Some(crate::sim::bomb::Bomb::for_test(0, 100)));
    assert!(sim.substrate.bomb(14).is_some());
    assert!(
        sim.substrate
            .entities
            .get(14)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    // Defusing takes both: the row leaves and its bit goes with it.
    assert!(sim.substrate.take_bomb(14).is_some());
    assert!(sim.substrate.bomb(14).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(14)
            .unwrap()
            .modules
            .contains(index)
    );
    // A row cannot outlive its entity.
    sim.substrate
        .install_bomb(14, Some(crate::sim::bomb::Bomb::for_test(0, 100)));
    sim.substrate.entities.remove(14);
    sim.substrate.forget_module_rows(14);
    assert!(sim.substrate.bomb(14).is_none());
}
/// §2.5.5 + E39: the capture installer names the `Capture` bit with the row
/// it inserts, so the gate accepts the pair; the row leaves with its entity.
#[test]
fn a_capture_row_carries_its_bit_and_leaves_with_its_entity() {
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(15, "MIND", "Americans", 20, 10));
    let index = BuiltinModule::Capture.index();
    // A Techno no Yuri visited carries neither row nor bit.
    assert!(sim.substrate.capture_manager(15).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(15)
            .unwrap()
            .modules
            .contains(index)
    );
    sim.substrate.install_capture_manager(
        15,
        Some(CaptureManagerState::with_victims_for_test(3, false, &[20])),
    );
    assert_eq!(sim.substrate.capture_manager(15).unwrap().count(), 1);
    assert!(
        sim.substrate
            .entities
            .get(15)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    // A row cannot outlive its entity.
    sim.substrate.entities.remove(15);
    sim.substrate.forget_module_rows(15);
    assert!(sim.substrate.capture_manager(15).is_none());
}

/// §2.5.5 + E40: the slave manager installer names the `Slave` bit with the
/// row it inserts, so the gate accepts the pair; a deploy hand-off takes the
/// row and its bit, and the row cannot outlive its entity.
#[test]
fn a_slave_manager_row_carries_its_bit_and_leaves_with_its_entity() {
    let mut sim = crate::sim::world::Simulation::new();
    let slav = sim.intern("SLAV");
    sim.substrate.entities.insert(GameEntity::test_default(
        16,
        "SLAVEMASTER",
        "Americans",
        20,
        10,
    ));
    let index = BuiltinModule::Slave.index();
    // A Techno the constructor gave no `Enslaves=` type carries neither row nor bit.
    assert!(sim.substrate.slave_manager(16).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(16)
            .unwrap()
            .modules
            .contains(index)
    );
    let manager = || crate::sim::slave_manager::SlaveManager::new(slav, [None; 0], 0, 0, 0);
    sim.substrate.install_slave_manager(16, Some(manager()));
    assert!(sim.substrate.slave_manager(16).is_some());
    assert!(
        sim.substrate
            .entities
            .get(16)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    // The deploy hand-off takes both: the row leaves and its bit goes with it.
    assert!(sim.substrate.take_slave_manager(16).is_some());
    assert!(sim.substrate.slave_manager(16).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(16)
            .unwrap()
            .modules
            .contains(index)
    );
    // A row cannot outlive its entity.
    sim.substrate.install_slave_manager(16, Some(manager()));
    sim.substrate.entities.remove(16);
    sim.substrate.forget_module_rows(16);
    assert!(sim.substrate.slave_manager(16).is_none());
}

/// §2.5.5 + E41: the cloak installer names the `Cloak` bit with the row it
/// inserts, so the gate accepts the pair, and the row cannot outlive its
/// entity.
#[test]
fn a_cloak_row_carries_its_bit_and_leaves_with_its_entity() {
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(17, "MTNK", "Americans", 20, 10));
    let index = BuiltinModule::Cloak.index();
    // A Techno no rank, crate or Ares attached effect cloaked carries neither row
    // nor bit.
    assert!(sim.substrate.cloak(17).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(17)
            .unwrap()
            .modules
            .contains(index)
    );
    sim.substrate.install_cloak(17, 0, false);
    assert!(sim.substrate.cloak(17).is_some());
    assert!(
        sim.substrate
            .entities
            .get(17)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    // Unlimbo's fully-cloaked arm keeps the one pair.
    sim.substrate.install_cloak(17, 0, true);
    assert!(
        sim.substrate
            .cloak(17)
            .is_some_and(|cloak| cloak.state() == 2)
    );
    // A row cannot outlive its entity.
    sim.substrate.entities.remove(17);
    sim.substrate.forget_module_rows(17);
    assert!(sim.substrate.cloak(17).is_none());
}

/// §2.5.5 + E42: the spawn-manager installer names the `Spawn` bit with the
/// row it inserts, so the gate accepts the pair, and the row cannot outlive
/// its entity.
#[test]
fn a_spawn_manager_row_carries_its_bit_and_leaves_with_its_entity() {
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(18, "VLTR", "Americans", 20, 10));
    let index = BuiltinModule::Spawn.index();
    let spawn_type = sim.intern("VLTR");
    let manager = || crate::sim::spawn_manager::SpawnManagerState::for_test(spawn_type, Vec::new());
    // A Techno without `Spawns=` carries neither row nor bit.
    assert!(sim.substrate.spawn_manager(18).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(18)
            .unwrap()
            .modules
            .contains(index)
    );
    sim.substrate.install_spawn_manager(18, Some(manager()));
    assert!(sim.substrate.spawn_manager(18).is_some());
    assert!(
        sim.substrate
            .entities
            .get(18)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    // A row cannot outlive its entity.
    sim.substrate.entities.remove(18);
    sim.substrate.forget_module_rows(18);
    assert!(sim.substrate.spawn_manager(18).is_none());
}

/// §2.5.5 + E43: the disguise installer names the `Disguise` bit with the row
/// it inserts, so the gate accepts the pair, and the row cannot outlive its
/// entity.
#[test]
fn a_disguise_row_carries_its_bit_and_leaves_with_its_entity() {
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(19, "SPY", "Americans", 20, 10));
    let index = BuiltinModule::Disguise.index();
    // The row is materialized by the first disguise write, not the constructor.
    assert!(sim.substrate.disguise(19).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(19)
            .unwrap()
            .modules
            .contains(index)
    );
    sim.substrate.install_disguise(
        19,
        Some(crate::sim::cloak_disguise::DisguiseRuntime::new(0)),
    );
    assert!(sim.substrate.disguise(19).is_some());
    assert!(
        sim.substrate
            .entities
            .get(19)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    // A row cannot outlive its entity.
    sim.substrate.entities.remove(19);
    sim.substrate.forget_module_rows(19);
    assert!(sim.substrate.disguise(19).is_none());
}

/// §2.5.5 + E44: the miner installer names the `Miner` bit with the row it
/// inserts, so the gate accepts the pair, and the row cannot outlive its
/// entity.
#[test]
fn a_miner_row_carries_its_bit_and_leaves_with_its_entity() {
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(20, "HARV", "Americans", 20, 10));
    let index = BuiltinModule::Miner.index();
    let miner = || {
        crate::sim::miner::Miner::new(
            crate::sim::miner::MinerKind::War,
            &crate::sim::miner::MinerConfig::default(),
            0,
        )
    };
    // A Techno without the `Harvester=` keys carries neither row nor bit.
    assert!(sim.substrate.miner(20).is_none());
    assert!(
        !sim.substrate
            .entities
            .get(20)
            .unwrap()
            .modules
            .contains(index)
    );
    sim.substrate.install_miner(20, Some(miner()));
    assert!(sim.substrate.miner(20).is_some());
    assert!(
        sim.substrate
            .entities
            .get(20)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    // A row cannot outlive its entity.
    sim.substrate.entities.remove(20);
    sim.substrate.forget_module_rows(20);
    assert!(sim.substrate.miner(20).is_none());
}

/// §2.5.1: a module's dense id list answers the walk in ascending id order —
/// not in grant order — stays dense when a row goes, and loses a leaving
/// entity with its rows.
#[test]
fn the_module_walk_reads_the_member_table_in_storage_order() {
    let mut sim = crate::sim::world::Simulation::new();
    for id in [21, 22, 23] {
        sim.substrate
            .entities
            .insert(GameEntity::test_default(id, "HARV", "Americans", 20, 10));
    }
    let index = BuiltinModule::Miner.index();
    let miner = || {
        crate::sim::miner::Miner::new(
            crate::sim::miner::MinerKind::War,
            &crate::sim::miner::MinerConfig::default(),
            0,
        )
    };
    assert!(sim.substrate.ids_with_module(index).is_empty());
    // Grant from the highest id down: the list is ordered by id, not by when
    // each row arrived.
    sim.substrate.install_miner(23, Some(miner()));
    sim.substrate.install_miner(22, Some(miner()));
    sim.substrate.install_miner(21, Some(miner()));
    assert_eq!(sim.substrate.ids_with_module(index), vec![21, 22, 23]);
    // Another module's list is its own: nobody carries cloak.
    assert_eq!(
        sim.substrate.ids_with_module(BuiltinModule::Cloak.index()),
        Vec::<u64>::new()
    );
    // Dropping the middle row leaves the list dense.
    sim.substrate.install_miner(22, None);
    assert_eq!(sim.substrate.ids_with_module(index), vec![21, 23]);
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        crate::sim::external_modules::table(),
    );
    // A leaving entity is forgotten with its rows.
    sim.substrate.entities.remove(21);
    sim.substrate.forget_module_rows(21);
    assert_eq!(sim.substrate.ids_with_module(index), vec![23]);
}
