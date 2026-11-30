//! A save carries the module table by name, never an object's module bits
//! (Plan §2.5.5): the bits are re-derived on load from the saved type.

use super::*;

#[test]
fn saved_manifest_equals_the_sdk_projection() {
    let manifest = SavedModuleManifest::current();
    let snapshot = crate::sim::mod_api::api_tables().snapshot();
    let names: Vec<String> = snapshot
        .modules()
        .iter()
        .map(|row| row.name.to_string())
        .collect();
    assert_eq!(manifest.entries, names);
    assert_eq!(manifest.hash, snapshot.hash());
    assert!(!manifest.entries.is_empty());
}

#[test]
fn a_missing_module_refuses_admission_by_name() {
    let current = SavedModuleManifest::current();
    let mut saved = SavedModuleManifest {
        entries: current.entries.clone(),
        hash: current.hash ^ 1,
    };
    saved.entries.push("not.a.module".to_string());
    let error = saved
        .admits(&current)
        .expect_err("a table naming a module this build lacks is refused");
    let rendered = error.to_string();
    assert!(rendered.contains("not.a.module"), "{rendered}");
    match error {
        SnapshotError::ModuleManifestMismatch { missing, extra, .. } => {
            assert_eq!(missing, vec!["not.a.module".to_string()]);
            assert!(extra.is_empty());
        }
        other => panic!("expected a module manifest refusal, got {other:?}"),
    }
}

#[test]
fn a_capability_only_difference_is_named_as_such() {
    let current = SavedModuleManifest::current();
    let saved = SavedModuleManifest {
        entries: current.entries.clone(),
        hash: current.hash ^ 1,
    };
    let error = saved
        .admits(&current)
        .expect_err("the same names with different claims are refused");
    assert!(
        matches!(error, SnapshotError::ModuleCapabilitiesMismatch { .. }),
        "{error:?}"
    );
    let rendered = error.to_string();
    assert!(rendered.contains("same modules"), "{rendered}");
}

#[test]
fn module_bits_are_not_saved() {
    let mut entity =
        crate::sim::game_entity::GameEntity::test_default(7, "HARV", "Americans", 10, 10);
    let miner = crate::sim::entity_layout::BuiltinModule::Miner.index();
    entity.modules.set(miner, true);
    let bytes = crate::util::save_codec::serialize(&entity).expect("serialize entity");
    let restored: crate::sim::game_entity::GameEntity =
        crate::util::save_codec::deserialize(&bytes).expect("deserialize entity");
    assert!(entity.modules.contains(miner));
    assert!(
        restored.modules.is_empty(),
        "module bits come from the load's table, not the wire"
    );
}
