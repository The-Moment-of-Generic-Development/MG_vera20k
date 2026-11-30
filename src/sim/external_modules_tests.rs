//! §2.5.5 identity tests: a bit means a named module, not a registration slot.
//!
//! The catalog is built once per process, so these read it plus a locally built
//! one; refusals are exercised on the builder directly.

use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_layout::{BUILTIN_MODULE_COUNT, BuiltinModule, ModuleIndex};
use crate::sim::entity_store::EntityStore;
use crate::sim::external_modules::{CatalogError, ModuleCatalogBuilder, ModuleKind, table};
use crate::sim::game_entity::GameEntity;
use crate::sim::miner::{Miner, MinerConfig, MinerKind};
use crate::sim::mod_api::ModuleRegistrar;

fn declared(_entity: &crate::sim::game_entity::GameEntity) -> bool {
    false
}

/// One type parsed through the production rules reader.
fn object(id: &str, ini: &str) -> ObjectType {
    let rules = RuleSet::from_ini(&IniFile::from_str(ini)).expect("rules");
    rules.object(id).expect("type").clone()
}

fn no_claims(_reg: &mut ModuleRegistrar<'_>) {}

/// A builder carrying the 20 builtin rows in enum order.
fn builtin_builder() -> ModuleCatalogBuilder {
    let mut builder = ModuleCatalogBuilder::new();
    for module in BuiltinModule::ALL {
        builder.declare(module.name(), ModuleKind::Builtin, declared);
    }
    builder
}

#[test]
fn ported_type_gates_read_the_type_not_the_install() {
    let harv = object(
        "HARV",
        "[VehicleTypes]\n0=HARV\n[HARV]\nHarvester=yes\nSpeed=4\n",
    );
    assert_eq!(
        super::type_declared(BuiltinModule::Miner, EntityCategory::Unit, &harv),
        Some(true)
    );
    assert_eq!(
        super::type_declared(BuiltinModule::Locomotor, EntityCategory::Unit, &harv),
        Some(true)
    );
    assert_eq!(
        super::type_declared(BuiltinModule::Ammo, EntityCategory::Unit, &harv),
        Some(true)
    );
    assert_eq!(
        super::type_declared(BuiltinModule::Infantry, EntityCategory::Unit, &harv),
        Some(false)
    );
    assert_eq!(
        super::type_declared(BuiltinModule::Building, EntityCategory::Unit, &harv),
        Some(false)
    );
    // Not ported: the bit still means "installed" for this module.
    assert_eq!(
        super::type_declared(BuiltinModule::Animation, EntityCategory::Unit, &harv),
        None
    );
}

#[test]
fn zero_speed_infantry_declares_locomotor_and_disguise_is_an_install_probe() {
    let spy = object(
        "SPY",
        "[InfantryTypes]\n0=SPY\n[SPY]\nSpeed=0\nCanDisguise=yes\nPermaDisguise=yes\n",
    );
    // A Foot type owns its locomotor at Speed=0 (`InfantryClass::Constructor517A50`).
    assert_eq!(
        super::type_declared(BuiltinModule::Locomotor, EntityCategory::Infantry, &spy),
        Some(true)
    );
    assert_eq!(
        super::type_declared(BuiltinModule::Miner, EntityCategory::Infantry, &spy),
        Some(false)
    );
    // Disguise keeps the install probe: the row is created by the first
    // disguise write, so neither key set is a type declaration.
    assert_eq!(
        super::type_declared(BuiltinModule::Disguise, EntityCategory::Infantry, &spy),
        None
    );
    let partial = object("SPY2", "[InfantryTypes]\n0=SPY2\n[SPY2]\nCanDisguise=yes\n");
    assert_eq!(
        super::type_declared(BuiltinModule::Disguise, EntityCategory::Infantry, &partial),
        None
    );
}

#[test]
fn builtin_indices_follow_the_enum_not_the_declaration_order() {
    let catalog = table();
    let expected = [
        BuiltinModule::Miner,
        BuiltinModule::Capture,
        BuiltinModule::BehindAnim,
    ];
    for module in expected {
        assert_eq!(
            catalog.get(module.index()).map(|row| row.name),
            Some(module.name()),
            "bit {} names {}",
            module.index().get(),
            module.name()
        );
    }
    // Every builtin row carries the enum's name and value, in value order.
    for (position, module) in BuiltinModule::ALL.iter().enumerate() {
        let index = ModuleIndex::new(position as u8).expect("builtin index fits the bitmap");
        assert_eq!(
            module.index(),
            index,
            "{} sits at its own value",
            module.name()
        );
        assert_eq!(catalog.get(index).map(|row| row.name), Some(module.name()));
    }
    assert_eq!(catalog.builtin.miner, BuiltinModule::Miner.index());
    assert_eq!(catalog.builtin_count(), BUILTIN_MODULE_COUNT);
}

#[test]
fn external_indices_are_canonical_order_after_the_builtin_set() {
    let catalog = table();
    let externals: Vec<_> = catalog
        .iter()
        .filter(|row| matches!(row.kind, ModuleKind::External))
        .collect();
    assert!(!externals.is_empty(), "every linked pack declares a row");
    for (rank, row) in externals.iter().enumerate() {
        assert_eq!(
            row.index.get(),
            BUILTIN_MODULE_COUNT + rank as u8,
            "{} numbers from the builtin count",
            row.name
        );
        if let Some(previous) = rank.checked_sub(1).map(|i| externals[i]) {
            assert!(
                previous.name < row.name,
                "external rows sort by name: {} before {}",
                previous.name,
                row.name
            );
        }
        assert_eq!(
            catalog.by_name(row.name).map(|found| found.index),
            Some(row.index)
        );
    }
}

/// §2.5.5: a store row is state, the bit is declaration; a row for an entity
/// that never declared the module is refused.
#[test]
#[should_panic(expected = "bit 0, row 1 is forbidden")]
fn a_miner_row_without_its_bit_is_refused() {
    let mut entities = EntityStore::new();
    entities.insert(GameEntity::test_default(7, "HARV", "Americans", 10, 10));
    let mut rows = crate::sim::module_rows::ModuleRows::default();
    crate::sim::module_rows::install_miner_row(
        &mut rows,
        entities.get_mut(7).unwrap(),
        Some(Miner::new(MinerKind::War, &MinerConfig::default(), 0)),
    );
    // The row is state, the bit is declaration: drop the bit the installer
    // wrote and the gate must refuse the pair.
    entities
        .get_mut(7)
        .unwrap()
        .note_module(crate::sim::entity_layout::BuiltinModule::Miner, false);
    rows.members.note(
        7,
        crate::sim::entity_layout::BuiltinModule::Miner.index(),
        false,
    );
    crate::sim::external_modules::debug_check_module_rows(
        &entities,
        &rows,
        crate::sim::external_modules::table(),
    );
}

/// §2.5.5: a row whose entity is gone means a release skipped its store.
#[test]
#[should_panic(expected = "outlives its entity")]
fn a_miner_row_for_a_gone_entity_is_refused() {
    let entities = EntityStore::new();
    let mut rows = crate::sim::module_rows::ModuleRows::default();
    let mut gone = GameEntity::test_default(9, "HARV", "Americans", 10, 10);
    crate::sim::module_rows::install_miner_row(
        &mut rows,
        &mut gone,
        Some(Miner::new(MinerKind::War, &MinerConfig::default(), 0)),
    );
    crate::sim::external_modules::debug_check_module_rows(
        &entities,
        &rows,
        crate::sim::external_modules::table(),
    );
}

/// Declaration order is not identity: three packs declared zulu, alpha, mike
/// land on consecutive indices in name order.
#[test]
fn external_rows_number_by_name_not_declaration_order() {
    let mut builder = builtin_builder();
    builder.declare_external("pack.zulu", declared);
    builder.declare_external("pack.alpha", declared);
    builder.declare_external("pack.mike", declared);
    let catalog = match builder.finish() {
        Ok(catalog) => catalog,
        Err(errors) => panic!("canonical numbering must not fail: {errors}"),
    };
    let indexes: Vec<u8> = ["pack.alpha", "pack.mike", "pack.zulu"]
        .iter()
        .map(|name| catalog.by_name(name).expect("a declared row").index.get())
        .collect();
    assert_eq!(
        indexes,
        vec![
            BUILTIN_MODULE_COUNT,
            BUILTIN_MODULE_COUNT + 1,
            BUILTIN_MODULE_COUNT + 2
        ],
        "names sort, declaration order does not"
    );
}

#[test]
fn builder_refuses_a_builtin_out_of_enum_order() {
    let mut builder = ModuleCatalogBuilder::new();
    let mut names: Vec<&'static str> = BuiltinModule::ALL.iter().map(|m| m.name()).collect();
    names.swap(0, 1);
    for name in names {
        builder.declare(name, ModuleKind::Builtin, declared);
    }
    let errors = match builder.finish() {
        Ok(_) => panic!("a builtin row out of enum order must be refused"),
        Err(errors) => errors,
    };
    assert_eq!(
        errors.errors()[0],
        CatalogError::BuiltinOrder {
            position: 0,
            expected: "miner",
            found: "capture"
        }
    );
}

#[test]
fn builder_refuses_a_duplicate_external_name() {
    let mut builder = builtin_builder();
    builder.declare_external_sdk("pack.one", declared, no_claims);
    builder.declare_external_sdk("pack.one", declared, no_claims);
    let errors = match builder.finish() {
        Ok(_) => panic!("a duplicate module name must be refused"),
        Err(errors) => errors,
    };
    assert_eq!(
        errors.errors(),
        &[CatalogError::DuplicateName { name: "pack.one" }]
    );
}

#[test]
fn builder_refuses_over_bitmap_capacity() {
    let mut builder = builtin_builder();
    for n in 0..45u8 {
        let name: &'static str = Box::leak(format!("pack.{n}").into_boxed_str());
        builder.declare_external(name, declared);
    }
    let errors = match builder.finish() {
        Ok(_) => panic!("a 65th module must be refused"),
        Err(errors) => errors,
    };
    assert_eq!(
        errors.errors(),
        &[CatalogError::TooManyModules { count: 65 }]
    );
}

/// §2.5.5: a match's table lists the packs it declares, not every linked pack.
#[test]
fn declared_packs_drive_the_table() {
    let catalog = crate::sim::external_modules::build_catalog_with(&["ares", "shield"])
        .expect("two linked packs build");
    assert!(catalog.by_name("ares").is_some());
    assert!(catalog.by_name("shield").is_some());
    assert!(
        catalog.by_name("phobos_attach_effect").is_none(),
        "an undeclared pack keeps no row"
    );
    let defaults = crate::sim::external_modules::build_catalog_with(
        &crate::sim::external_modules::default_external_declarations(),
    )
    .expect("every linked pack builds");
    assert_eq!(defaults.len(), catalog.len() + 1);
}

/// A declaration can only name a pack this build linked.
#[test]
fn an_unknown_pack_is_refused_by_name() {
    let errors = match crate::sim::external_modules::build_catalog_with(&["ares", "not_linked"]) {
        Ok(_) => panic!("an unlinked pack cannot be declared"),
        Err(errors) => errors,
    };
    assert!(errors.errors().iter().any(|error| *error
        == CatalogError::UnknownPack {
            entry: "not_linked"
        }));
    let rendered = errors.to_string();
    assert!(rendered.contains("not_linked"), "{rendered}");
}

/// One pack, one row set: declaring it twice is a refusal, not a duplication.
#[test]
fn a_repeated_pack_is_refused_once() {
    let errors = match crate::sim::external_modules::build_catalog_with(&["ares", "ares"]) {
        Ok(_) => panic!("a pack cannot be declared twice"),
        Err(errors) => errors,
    };
    assert_eq!(
        errors.errors(),
        &[CatalogError::DuplicatePack { entry: "ares" }]
    );
}

/// A rules file that declares one pack builds a table holding exactly that pack,
/// plus every builtin row.
#[test]
fn rules_declarations_build_the_table() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nName=Test\n[MyPack]\nEntry=ares\n",
    ))
    .expect("rules");
    let catalog = super::catalog_for_rules(&rules).expect("catalog");
    let names: Vec<&str> = catalog.iter().map(|m| m.name).collect();
    assert!(names.contains(&"ares"), "{names:?}");
    assert!(!names.contains(&"shield"), "{names:?}");
    assert!(!names.contains(&"phobos_attach_effect"), "{names:?}");
    assert_eq!(catalog.builtin_count(), BUILTIN_MODULE_COUNT);
}

/// No declaring section keeps every linked pack, which is today's behavior.
#[test]
fn no_declaration_keeps_every_linked_pack() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nName=Test\n")).expect("rules");
    let catalog = super::catalog_for_rules(&rules).expect("catalog");
    let externals = catalog.len() - usize::from(catalog.builtin_count());
    assert_eq!(externals, super::default_external_declarations().len());
}

/// A declaration naming a pack this build never linked is refused by section and
/// entry, not silently dropped.
#[test]
fn an_unlinked_declared_pack_is_refused_by_name() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nName=Test\n[NotLinked]\nEntry=my.unknown.pack\n",
    ))
    .expect("rules");
    match super::catalog_for_rules(&rules) {
        Ok(_) => panic!("an unlinked pack must be refused"),
        Err(errors) => {
            assert!(
                errors.errors().iter().any(|e| matches!(
                    e,
                    CatalogError::UnknownDeclaredPack { section, entry }
                        if section == "NotLinked" && entry == "my.unknown.pack"
                )),
                "{:?}",
                errors.errors()
            );
            assert!(errors.to_string().contains("my.unknown.pack"), "{errors}");
            assert!(errors.to_string().contains("NotLinked"), "{errors}");
        }
    }
}

#[test]
fn the_canonical_name_order_folds_case_before_bytes() {
    use crate::sim::external_modules::canonical_name_order as order;
    use std::cmp::Ordering;
    assert_eq!(order("ares", "Bomb"), Ordering::Less);
    assert_eq!(
        order("Bomb", "bomb"),
        Ordering::Less,
        "bytes break a fold tie"
    );
    assert_eq!(order("Shield", "shield"), Ordering::Less);
    assert_eq!(order("same", "same"), Ordering::Equal);
}

/// `TechnoClass::Init_Managers @ 0x006F3F40` builds the managers a type asks for:
/// a spawn carrier by `Spawns=` with `SpawnsNumber>0`, a slave master by
/// `Enslaves=`. A bomb slot is on every techno, because `BombListClass::Attach`
/// tests neither alliance, `Bombable=` nor health.
#[test]
fn manager_modules_follow_their_type_keys() {
    let catalog = table();
    let carrier = object(
        "CARRIER",
        "[AircraftTypes]\n0=CHILD\n[CHILD]\nSpeed=8\n\
         [VehicleTypes]\n0=CARRIER\n1=SMIN\n2=SLAV\n3=MTNK\n\
         [CARRIER]\nSpeed=4\nSpawns=CHILD\nSpawnsNumber=3\n\
         [SMIN]\nSpeed=4\nEnslaves=SLAV\nSlavesNumber=2\n\
         [SLAV]\nStrength=125\nSpeed=3\nSlaved=yes\n\
         [MTNK]\nSpeed=4\n",
    );
    let childless = object("MTNK", "[VehicleTypes]\n0=MTNK\n[MTNK]\nSpeed=4\n");
    let master = object(
        "SMIN",
        "[VehicleTypes]\n0=SMIN\n1=SLAV\n[SMIN]\nSpeed=4\nEnslaves=SLAV\nSlavesNumber=2\n\
         [SLAV]\nStrength=125\nSpeed=3\nSlaved=yes\n",
    );
    let mut carrier_stamped = GameEntity::test_default(3, "CARRIER", "Americans", 5, 5);
    carrier_stamped.sync_module_bits(
        Some(&carrier),
        catalog,
        &mut crate::sim::module_rows::ModuleRows::default(),
    );
    assert!(
        carrier_stamped
            .modules
            .contains(BuiltinModule::Spawn.index())
    );
    assert!(
        carrier_stamped
            .modules
            .contains(BuiltinModule::Bomb.index())
    );
    assert!(
        !carrier_stamped
            .modules
            .contains(BuiltinModule::Slave.index())
    );

    let mut master_stamped = GameEntity::test_default(4, "SMIN", "Americans", 5, 5);
    master_stamped.sync_module_bits(
        Some(&master),
        catalog,
        &mut crate::sim::module_rows::ModuleRows::default(),
    );
    assert!(
        master_stamped
            .modules
            .contains(BuiltinModule::Slave.index())
    );
    assert!(
        !master_stamped
            .modules
            .contains(BuiltinModule::Spawn.index())
    );

    let mut tank = GameEntity::test_default(5, "MTNK", "Americans", 5, 5);
    tank.sync_module_bits(
        Some(&childless),
        catalog,
        &mut crate::sim::module_rows::ModuleRows::default(),
    );
    assert!(!tank.modules.contains(BuiltinModule::Spawn.index()));
    assert!(!tank.modules.contains(BuiltinModule::Slave.index()));
    assert!(
        tank.modules.contains(BuiltinModule::Bomb.index()),
        "any techno can carry a planted bomb"
    );
}

/// §2.5.5 + E30: the behind-anim row the module table owns and the bit in
/// `modules` are one installation, so a probe, the frame gate and the saved
/// manifest cannot answer differently about it.
#[test]
fn a_behind_anim_row_and_its_bit_move_together() {
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(7, "MTNK", "Americans", 10, 10));
    let index = BuiltinModule::BehindAnim.index();
    sim.substrate.install_behind_anim(7, 42);
    assert_eq!(sim.substrate.behind_anim(7), Some(42));
    assert!(
        sim.substrate
            .entities
            .get(7)
            .unwrap()
            .modules
            .contains(index)
    );
    crate::sim::external_modules::debug_check_module_rows(
        &sim.substrate.entities,
        &sim.substrate.module_rows,
        table(),
    );
    // A load re-stamps type declarations and then lets each moved row name its
    // bit again (E30/E31); a stamp alone would leave bit 0, row 1.
    sim.substrate
        .entities
        .get_mut(7)
        .unwrap()
        .note_module(BuiltinModule::BehindAnim, false);
    sim.substrate.renote_moved_module_bits();
    assert!(
        sim.substrate
            .entities
            .get(7)
            .unwrap()
            .modules
            .contains(index),
        "the row re-names its bit after a declaration-only stamp"
    );
    sim.substrate.expire_behind_anim(7, 41);
    assert_eq!(
        sim.substrate.behind_anim(7),
        Some(42),
        "another anim's expiry leaves the row"
    );
    sim.substrate.expire_behind_anim(7, 42);
    assert_eq!(sim.substrate.behind_anim(7), None);
    assert!(
        !sim.substrate
            .entities
            .get(7)
            .unwrap()
            .modules
            .contains(index)
    );
}
