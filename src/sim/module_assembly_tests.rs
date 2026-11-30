//! §2.5.4: one assembly per match, built from the rules it declared.
//!
//! Most of these build an assembly from a small rules text and read its chain.
//! `the_default_assembly_matches_the_process_tables` also compares that path
//! against the process-wide tables (the build's default pack set today), so a
//! drift between the two shows up as a failure rather than a silent divergence.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::module_assembly::{ModuleAssembly, UpdatePlanError};

fn rules(text: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(text)).expect("rules")
}

/// A rules file that declares no pack yields the same tables the process-wide
/// singleton holds (the build's default set): same modules, same hash. This
/// goes through `from_rules`, the path a loaded match takes.
#[test]
fn the_default_assembly_matches_the_process_tables() {
    let assembly =
        ModuleAssembly::from_rules(&rules("[General]\nName=Test\n")).expect("default pack set");
    let process = crate::sim::mod_api::api_tables().snapshot();
    let match_snapshot = assembly.sdk().snapshot();
    let names = |snapshot: &crate::sim::mod_api::ApiSnapshot| {
        snapshot
            .modules()
            .iter()
            .map(|row| row.name.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(match_snapshot), names(process));
    assert_eq!(match_snapshot.hash(), process.hash());
}

/// A rules file that declares one pack narrows the match's tables to it.
#[test]
fn a_declaration_narrows_the_match_tables() {
    let rules = rules("[General]\nName=Test\n[MyPack]\nEntry=ares\n");
    let assembly = ModuleAssembly::from_rules(&rules).expect("assembly");
    let names: Vec<String> = assembly
        .sdk()
        .snapshot()
        .modules()
        .iter()
        .map(|row| row.name.to_string())
        .collect();
    assert!(names.iter().any(|name| name == "ares"), "{names:?}");
    assert!(!names.iter().any(|name| name == "shield"), "{names:?}");
    assert!(
        !names.iter().any(|name| name == "phobos_attach_effect"),
        "{names:?}"
    );
}

/// The rules agreement names exactly the packs the match declared, in the
/// order their updates run (§2.5.4): an anchored pack before the unanchored
/// ones; a rules file that declares none names nothing.
#[test]
fn declared_chain_names_the_packs_in_run_order() {
    let declared = rules(
        "[MyPack]\nEntry=shield\nUpdate.After=bomb\n[Other]\nEntry=ares\nUpdate.Priority=5\n",
    );
    let rows = super::declared_chain(declared.external_modules()).expect("chain");
    let names: Vec<(&str, Option<&str>)> = rows
        .iter()
        .map(|row| (row.entry.as_str(), row.after.as_deref()))
        .collect();
    assert_eq!(names, vec![("shield", Some("bomb")), ("ares", None)]);
    assert!(
        super::declared_chain(rules("[General]\nName=Test\n").external_modules())
            .expect("chain")
            .is_empty()
    );
}

/// The chain names, in update order.
fn chain(assembly: &ModuleAssembly) -> Vec<String> {
    assembly
        .update_order()
        .iter()
        .map(|index| {
            assembly
                .catalog()
                .get(*index)
                .expect("chain index is a catalog row")
                .name
                .to_string()
        })
        .collect()
}

/// `Update.After=` puts the pack's update row right after the builtin stage it
/// names, without moving its bitmap bit.
#[test]
fn a_pack_runs_after_the_stage_it_names() {
    let rules = rules("[MyPack]\nEntry=shield\nUpdate.After=bomb\n");
    let assembly = ModuleAssembly::from_rules(&rules).expect("assembly");
    let names = chain(&assembly);
    let bomb = names.iter().position(|name| name == "bomb").expect("bomb");
    assert_eq!(names[bomb + 1], "shield", "{names:?}");
    // Identity is unchanged: the pack still sits after every builtin row.
    let index = assembly
        .catalog()
        .by_name("shield")
        .expect("shield row")
        .index
        .get();
    assert!(index >= crate::sim::entity_layout::BUILTIN_MODULE_COUNT);
}

/// Packs anchored to the same stage run in `Update.Priority` order (smaller
/// first), then by entry name.
#[test]
fn anchored_packs_run_in_priority_order() {
    let rules = rules(
        "[A]\nEntry=ares\nUpdate.After=bomb\nUpdate.Priority=10\n\
         [S]\nEntry=shield\nUpdate.After=bomb\nUpdate.Priority=1\n",
    );
    let assembly = ModuleAssembly::from_rules(&rules).expect("assembly");
    let names = chain(&assembly);
    let bomb = names.iter().position(|name| name == "bomb").expect("bomb");
    assert_eq!(&names[bomb + 1..bomb + 3], ["shield", "ares"], "{names:?}");
}

/// The chain's builtin stages are frozen to the module numbering (§2.5.4):
/// read as a subsequence they run `0..BUILTIN_MODULE_COUNT` in order, whatever
/// the match declares. A declared pack inserts itself between two of them, so
/// the numbering is the builtin order, not the whole chain's. Changing it
/// changes the chain a replay walks and the multiplayer rules digest.
#[test]
fn the_builtin_stage_order_is_frozen_to_the_module_numbering() {
    let builtin = usize::from(crate::sim::entity_layout::BUILTIN_MODULE_COUNT);
    let numbered: Vec<usize> = (0..builtin).collect();
    let stages = |assembly: &ModuleAssembly| -> Vec<usize> {
        assembly
            .update_order()
            .iter()
            .map(|index| usize::from(index.get()))
            .filter(|index| *index < builtin)
            .collect()
    };

    let plain = ModuleAssembly::from_rules(&rules("[General]\nName=Test\n")).expect("default set");
    assert_eq!(
        stages(&plain),
        numbered,
        "builtin stages run in their numbering order"
    );

    let declared = ModuleAssembly::from_rules(&rules(
        "[A]\nEntry=ares\nUpdate.After=bomb\nUpdate.Priority=9\n\
         [S]\nEntry=shield\nUpdate.After=miner\nUpdate.Priority=1\n",
    ))
    .expect("assembly");
    assert_eq!(
        stages(&declared),
        numbered,
        "no declaration moves a builtin stage"
    );
    // The packs are interleaved, not appended: the chain is longer than the
    // builtin stages and every pack sits right after the stage it names.
    let chain = chain(&declared);
    assert_eq!(chain.len(), builtin + 2, "{chain:?}");
    let miner = chain
        .iter()
        .position(|name| name == "miner")
        .expect("miner");
    assert_eq!(chain[miner + 1], "shield", "{chain:?}");
}

/// `Update.After=` naming a stage this match does not have refuses the
/// assembly and names both sides of the edge.
#[test]
fn an_unknown_anchor_names_the_pack() {
    let rules = rules("[P]\nEntry=shield\nUpdate.After=no_such_stage\n");
    match ModuleAssembly::from_rules(&rules) {
        Ok(_) => panic!("an unknown anchor must refuse the assembly"),
        Err(errors) => {
            let text = errors.to_string();
            assert!(text.contains("shield"), "{text}");
            assert!(text.contains("no_such_stage"), "{text}");
            match errors.update_plan().expect("update half").errors() {
                [UpdatePlanError::UnknownAnchor { entry, anchor }] => {
                    assert_eq!(entry, "shield");
                    assert_eq!(anchor, "no_such_stage");
                }
                other => panic!("unexpected refusals: {other:?}"),
            }
        }
    }
}

/// Two packs anchored to each other have no first stage; the chain says so
/// instead of picking one.
#[test]
fn an_anchor_loop_is_refused() {
    let rules = rules(
        "[A]\nEntry=ares\nUpdate.After=shield\n\
         [S]\nEntry=shield\nUpdate.After=ares\n",
    );
    match ModuleAssembly::from_rules(&rules) {
        Ok(_) => panic!("a loop must refuse the assembly"),
        Err(errors) => {
            let text = errors.to_string();
            assert!(text.contains("loops"), "{text}");
            match errors.update_plan().expect("update half").errors() {
                [UpdatePlanError::Cycle { entries }] => {
                    assert_eq!(entries.len(), 2, "{entries:?}");
                }
                other => panic!("unexpected refusals: {other:?}"),
            }
        }
    }
}

/// Installing the match's assembly replaces the build default the world
/// started with, so the update batch and later construction read the declared
/// chain (§2.5.4).
#[test]
fn installing_the_match_assembly_replaces_the_default_one() {
    let mut sim = crate::sim::world::Simulation::new();
    let names = |sim: &crate::sim::world::Simulation| -> Vec<String> {
        sim.module_assembly()
            .sdk()
            .snapshot()
            .modules()
            .iter()
            .map(|row| row.name.to_string())
            .collect()
    };
    assert!(names(&sim).iter().any(|name| name == "shield"));
    sim.install_module_assembly(&rules("[MyPack]\nEntry=ares\n"))
        .expect("install");
    let installed = names(&sim);
    assert!(installed.iter().any(|name| name == "ares"), "{installed:?}");
    assert!(
        !installed.iter().any(|name| name == "shield"),
        "{installed:?}"
    );
}

/// A rules root and the mode INI above it arrive as one merged document: the
/// later section for an entry is the layer's override, so installing the match
/// assembly must succeed and run the pack at the mode's anchor.
#[test]
fn an_overridden_declaration_installs_and_reanchors() {
    let mut sim = crate::sim::world::Simulation::new();
    let merged = rules(
        "[MyPack]\nEntry=shield\nUpdate.After=bomb\n\
         [Mode.MyPack]\nEntry=Shield\nUpdate.After=infantry\n",
    );
    sim.install_module_assembly(&merged).expect("install");
    let assembly = sim.module_assembly();
    let names = chain(&assembly);
    let infantry = names
        .iter()
        .position(|name| name == "infantry")
        .expect("infantry");
    assert_eq!(names[infantry + 1], "shield", "{names:?}");
}

/// A declaration this build never linked refuses the whole assembly, naming the
/// section and the entry.
#[test]
fn an_unlinked_declaration_refuses_the_assembly() {
    let rules = rules("[General]\nName=Test\n[Pack]\nEntry=my.unknown.pack\n");
    match ModuleAssembly::from_rules(&rules) {
        Ok(_) => panic!("an unlinked pack must refuse the assembly"),
        Err(errors) => {
            let text = errors.to_string();
            assert!(text.contains("my.unknown.pack"), "{text}");
            assert!(text.contains("Pack"), "{text}");
            assert!(errors.catalog().is_some(), "catalog half missing");
        }
    }
}

/// The update stage vocabulary is the builtin module names, in enum order
/// (§2.5.4): the stage a mod writes in `Update.After=` is one of these strings,
/// so renaming a module breaks every declaration anchored on it. Freeze the
/// names here; rename a module only behind an alias.
#[test]
fn the_builtin_stage_vocabulary_is_frozen() {
    let names: Vec<&str> = crate::sim::entity_layout::BuiltinModule::ALL
        .iter()
        .map(|module| module.name())
        .collect();
    assert_eq!(
        names,
        vec![
            "miner",
            "capture",
            "spawn",
            "cloak",
            "slave",
            "bomb",
            "voxel_recoil",
            "infantry",
            "building",
            "building_art",
            "damage_fires",
            "animation",
            "invulnerability",
            "rocking",
            "locomotor",
            "low_bridge_tube",
            "ares_super",
            "disguise",
            "ammo",
            "behind_anim",
        ]
    );
}

/// Any module of this match's table is a legal anchor, external entries too:
/// `Update.After=ares` runs shield right after that pack, in the same case-folded
/// lookup the builtin names use.
#[test]
fn an_external_entry_is_a_legal_anchor() {
    let rules = rules("[A]\nEntry=ares\n[S]\nEntry=shield\nUpdate.After=ARES\n");
    let assembly = ModuleAssembly::from_rules(&rules).expect("assembly");
    let names = chain(&assembly);
    let ares = names.iter().position(|name| name == "ares").expect("ares");
    assert_eq!(names[ares + 1], "shield", "{names:?}");
}

/// A stage name matches whatever case the mod writes, so `Update.After=MineR`
/// anchors where `miner` does and the pack still runs right after it.
#[test]
fn an_anchor_matches_a_stage_name_in_any_case() {
    let rules = rules("[P]\nEntry=ares\nUpdate.After=MineR\n");
    let assembly = ModuleAssembly::from_rules(&rules).expect("assembly");
    let names = chain(&assembly);
    let miner = names
        .iter()
        .position(|name| name == "miner")
        .expect("miner");
    assert_eq!(names[miner + 1], "ares", "{names:?}");
}
