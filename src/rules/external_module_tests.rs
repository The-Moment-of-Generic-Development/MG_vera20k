//! §2.5.4/§2.5.5: a section carrying `Entry=` declares one external module.
//!
//! These read through `RuleSet::from_ini`, the production reader, so the
//! declaration list is exactly what a match would see.

use crate::rules::external_module::{ExternalModuleCatalog, parse_external_modules};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

/// A rules file whose only interesting content is one declaration section.
fn rules(extra: &str) -> RuleSet {
    let text = format!("[General]\nName=Test\n{extra}");
    RuleSet::from_ini(&IniFile::from_str(&text)).expect("rules")
}

/// One section with all four keys becomes one declaration with those values.
#[test]
fn a_section_with_an_entry_declares_a_pack() {
    let rules = rules(
        "[MyShieldPack]\nEntry=shield\nName=My Shield Pack\nUpdate.After=BombList\nUpdate.Priority=100\n",
    );
    let catalog = rules.external_modules();
    assert_eq!(catalog.decls().len(), 1, "{catalog:?}");
    let decl = &catalog.decls()[0];
    assert_eq!(decl.section, "MyShieldPack");
    assert_eq!(decl.entry, "shield");
    assert_eq!(decl.label, "My Shield Pack");
    assert_eq!(decl.after.as_deref(), Some("BombList"));
    assert_eq!(decl.priority, 100);
    assert!(catalog.rejected().is_empty(), "{:?}", catalog.rejected());
}

/// Sections that do not carry `Entry=` declare nothing: a section name is a
/// label, never an identity.
#[test]
fn sections_without_an_entry_are_not_declarations() {
    let rules = rules("[MyShieldPack]\nName=Not A Pack\nUpdate.Priority=5\n");
    assert_eq!(rules.external_modules(), &ExternalModuleCatalog::default());
    assert!(rules.external_modules().is_empty());
}

/// One pack, one declaration: a later section naming the same entry is the
/// later layer's override (a merged rules root carries mode and map sections
/// after the root's), so it replaces in place instead of refusing the match.
#[test]
fn a_later_section_overrides_the_same_entry() {
    let rules = rules(
        "[PackA]\nEntry=ares\nUpdate.After=miner\n[PackB]\nEntry=ARES\nUpdate.After=infantry\n",
    );
    let catalog = rules.external_modules();
    assert_eq!(catalog.decls().len(), 1, "{catalog:?}");
    assert_eq!(catalog.decls()[0].section, "PackB");
    assert_eq!(catalog.decls()[0].after.as_deref(), Some("infantry"));
    assert!(catalog.rejected().is_empty(), "{:?}", catalog.rejected());
}

/// A later INI layer overrides one entry in place and appends a new one, so a
/// mode INI can re-anchor a pack without reordering the rules root.
#[test]
fn a_later_layer_overrides_one_entry_and_appends_the_rest() {
    let base = parse_external_modules(&IniFile::from_str(
        "[First]\nEntry=shield\nUpdate.After=miner\n[Second]\nEntry=ares\n",
    ));
    let mode = parse_external_modules(&IniFile::from_str(
        "[Mode.She]\nEntry=Shield\nUpdate.After=infantry\nUpdate.Priority=5\n[Mode.New]\nEntry=phobos_attach_effect\n",
    ));
    let merged = base.layered_over(mode);
    let decls = merged.decls();
    assert_eq!(decls.len(), 3);
    assert_eq!(
        decls[0].entry, "Shield",
        "the later layer replaces in place"
    );
    assert_eq!(decls[0].after.as_deref(), Some("infantry"));
    assert_eq!(decls[0].priority, 5);
    assert_eq!(decls[1].entry, "ares", "the earlier order survives");
    assert_eq!(decls[2].entry, "phobos_attach_effect");
}
