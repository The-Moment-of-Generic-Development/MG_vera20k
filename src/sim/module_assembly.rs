//! Per-match module assembly (§2.5.4/§2.5.5): the catalog one match declared,
//! and the SDK tables derived from it.
//!
//! The build-time directory (`EXTERNAL_PACKS` + `BuiltinModule`) says which packs
//! exist; a match's rules say which of them this match runs. Both become one
//! frozen [ModuleAssembly] held by [crate::sim::world::Simulation], so two
//! matches in one process can run different pack sets without re-reading the
//! singleton.

use std::fmt;

use crate::rules::external_module::ExternalModuleDecl;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_layout::ModuleIndex;
use crate::sim::external_modules::{self, CatalogErrors, ModuleCatalog, ModuleKind};
use crate::sim::mod_api::{self, SdkErrors, SdkTables};

/// One match's module tables: the catalog it declared, the update chain those
/// declarations ordered, and the SDK tables built from both.
pub(crate) struct ModuleAssembly {
    catalog: ModuleCatalog,
    update_order: Vec<ModuleIndex>,
    sdk: SdkTables,
}

impl ModuleAssembly {
    /// The catalog this match runs (builtin rows plus the declared packs).
    pub(crate) fn catalog(&self) -> &ModuleCatalog {
        &self.catalog
    }

    /// The merged SDK tables: lifecycle hooks, update slot rows, capabilities,
    /// and the frozen [crate::sim::mod_api::ApiSnapshot].
    pub(crate) fn sdk(&self) -> &SdkTables {
        &self.sdk
    }

    /// The update chain's module sequence (§2.5.4): builtin stages in native
    /// order, each external pack after the stage it names.
    pub(crate) fn update_order(&self) -> &[ModuleIndex] {
        &self.update_order
    }

    /// Build the assembly a match declared in its rules. A rules file without
    /// `Entry=` sections keeps every linked pack (§2.5.4).
    pub(crate) fn from_rules(rules: &RuleSet) -> Result<Self, ModuleAssemblyErrors> {
        let catalog = external_modules::catalog_for_rules(rules)
            .map_err(ModuleAssemblyErrors::from_catalog)?;
        let update_order = plan_update_order(&catalog, rules.external_modules().decls())
            .map_err(ModuleAssemblyErrors::from_update_plan)?;
        let sdk = mod_api::tables_for_catalog_ordered(&catalog, &update_order)
            .map_err(ModuleAssemblyErrors::from_sdk)?;
        Ok(Self {
            catalog,
            update_order,
            sdk,
        })
    }
}

impl Default for ModuleAssembly {
    /// The build's default pack set: what a world runs when no start-up path
    /// installed a match's assembly.
    fn default() -> Self {
        let catalog = external_modules::build_catalog_with(
            &external_modules::default_external_declarations(),
        )
        .unwrap_or_else(|errors| panic!("module catalog refused: {errors}"));
        let update_order = plan_update_order(&catalog, &[])
            .unwrap_or_else(|errors| panic!("update chain refused: {errors}"));
        let sdk = mod_api::tables_for_catalog_ordered(&catalog, &update_order)
            .unwrap_or_else(|errors| panic!("module API registration refused: {errors}"));
        Self {
            catalog,
            update_order,
            sdk,
        }
    }
}

/// Why a match's module assembly could not be built: the first stage that
/// refused (catalog, update chain, then SDK claims), because each later stage
/// needs the one before it to succeed.
#[derive(Debug)]
pub(crate) struct ModuleAssemblyErrors {
    catalog: Option<CatalogErrors>,
    update_plan: Option<UpdatePlanErrors>,
    sdk: Option<SdkErrors>,
}

impl ModuleAssemblyErrors {
    fn from_catalog(errors: CatalogErrors) -> Self {
        Self {
            catalog: Some(errors),
            update_plan: None,
            sdk: None,
        }
    }

    fn from_update_plan(errors: UpdatePlanErrors) -> Self {
        Self {
            catalog: None,
            update_plan: Some(errors),
            sdk: None,
        }
    }

    fn from_sdk(errors: SdkErrors) -> Self {
        Self {
            catalog: None,
            update_plan: None,
            sdk: Some(errors),
        }
    }

    /// The update chain's refusals, when the declared stages could not be
    /// ordered (§2.5.4).
    pub(crate) fn update_plan(&self) -> Option<&UpdatePlanErrors> {
        self.update_plan.as_ref()
    }

    /// The catalog refusals, when the catalog itself was refused.
    pub(crate) fn catalog(&self) -> Option<&CatalogErrors> {
        self.catalog.as_ref()
    }

    /// The SDK claim refusals, when the catalog built but claims collided.
    pub(crate) fn sdk(&self) -> Option<&SdkErrors> {
        self.sdk.as_ref()
    }
}

impl fmt::Display for ModuleAssemblyErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(errors) = &self.catalog {
            write!(f, "{errors}")?;
        }
        if let Some(errors) = &self.update_plan {
            write!(f, "{errors}")?;
        }
        if let Some(errors) = &self.sdk {
            write!(f, "{errors}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ModuleAssemblyErrors {}

/// A declared stage the update chain cannot honour (§2.5.4).
#[derive(Debug)]
pub(crate) enum UpdatePlanError {
    /// `Update.After=` named a stage this match does not have.
    UnknownAnchor { entry: String, anchor: String },
    /// The `Update.After=` edges form a loop, so no stage can run first.
    Cycle { entries: Vec<String> },
    /// The chain named a catalog row the catalog no longer holds: an engine
    /// bug, refused instead of silently dropping the pack from the agreement.
    MissingCatalogRow { index: ModuleIndex },
}

impl fmt::Display for UpdatePlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownAnchor { entry, anchor } => write!(
                f,
                "module {entry}: Update.After={anchor} names no module in this match"
            ),
            Self::Cycle { entries } => write!(
                f,
                "module update chain loops between {}",
                entries.join(", ")
            ),
            Self::MissingCatalogRow { index } => write!(
                f,
                "module update chain named catalog row {index:?} this match lost"
            ),
        }
    }
}

/// Every update-chain refusal, collected so one message lists them all.
#[derive(Debug)]
pub(crate) struct UpdatePlanErrors {
    errors: Vec<UpdatePlanError>,
}

impl UpdatePlanErrors {
    /// The individual refusals, in declaration order.
    pub(crate) fn errors(&self) -> &[UpdatePlanError] {
        &self.errors
    }
}

impl fmt::Display for UpdatePlanErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for error in &self.errors {
            writeln!(f, "{error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for UpdatePlanErrors {}

/// One external pack waiting for its place in the chain.
struct PendingUpdate<'a> {
    index: ModuleIndex,
    name: &'static str,
    anchor: Option<&'a str>,
    priority: i32,
}

/// Order the update chain (§2.5.4), frozen: builtin modules in native stage
/// order, and every external pack emitted after the stage its `Update.After=` names —
/// packs that share an anchor in `Update.Priority` order (smaller first), then
/// by entry name. A pack with no anchor runs after the builtin stages.
///
/// The order is the chain the update batch walks; identity does not move, so a
/// pack's bitmap bit and its catalog index are unchanged by where it runs.
///
/// The chain is frozen: builtin stages keep their numbering order and a pack
/// only ever inserts itself after the stage it names, so changing this order
/// changes both the chain a replay walks and the multiplayer rules digest.
pub(crate) fn plan_update_order(
    catalog: &ModuleCatalog,
    decls: &[ExternalModuleDecl],
) -> Result<Vec<ModuleIndex>, UpdatePlanErrors> {
    let mut pending: Vec<PendingUpdate<'_>> = Vec::new();
    let mut errors = Vec::new();
    for module in catalog.iter() {
        if module.kind != ModuleKind::External {
            continue;
        }
        let decl = decls
            .iter()
            .find(|decl| decl.entry.eq_ignore_ascii_case(module.name));
        let anchor = decl.and_then(|decl| decl.after.as_deref());
        if let Some(anchor) = anchor
            && !catalog
                .iter()
                .any(|known| known.name.eq_ignore_ascii_case(anchor))
        {
            errors.push(UpdatePlanError::UnknownAnchor {
                entry: module.name.to_string(),
                anchor: anchor.to_string(),
            });
            continue;
        }
        pending.push(PendingUpdate {
            index: module.index,
            name: module.name,
            anchor,
            priority: decl.map_or(0, |decl| decl.priority),
        });
    }
    if !errors.is_empty() {
        return Err(UpdatePlanErrors { errors });
    }

    // Frozen: the builtin stages run in their module numbering order, which is
    // the native stage order `BuiltinModule` was laid down in. Sorting explicitly
    // keeps a catalog built in another order from moving them, and the assertion
    // makes an accidental renumbering fail every test instead of silently
    // changing the chain a replay and the multiplayer digest cover.
    let mut builtin: Vec<ModuleIndex> = catalog
        .iter()
        .filter(|module| module.kind == ModuleKind::Builtin)
        .map(|module| module.index)
        .collect();
    builtin.sort_unstable_by_key(|index| index.get());
    debug_assert!(
        builtin
            .iter()
            .map(|index| usize::from(index.get()))
            .eq(0..builtin.len()),
        "builtin stages are numbered 0..BUILTIN_MODULE_COUNT, not {builtin:?}"
    );
    let mut chain: Vec<ModuleIndex> = Vec::with_capacity(catalog.len());
    for index in builtin {
        chain.push(index);
        if let Some(module) = catalog.get(index) {
            emit_anchored(Some(module.name), &pending, &mut chain);
        }
    }
    emit_anchored(None, &pending, &mut chain);
    if chain.len() != catalog.len() {
        let leftovers = pending
            .iter()
            .filter(|pending| !chain.contains(&pending.index))
            .map(|pending| pending.name.to_string())
            .collect();
        return Err(UpdatePlanErrors {
            errors: vec![UpdatePlanError::Cycle { entries: leftovers }],
        });
    }
    Ok(chain)
}

/// Emit every pack waiting on `anchor` (then, recursively, the packs waiting on
/// those), in priority then name order.
fn emit_anchored(
    anchor: Option<&str>,
    pending: &[PendingUpdate<'_>],
    chain: &mut Vec<ModuleIndex>,
) {
    let mut children: Vec<&PendingUpdate<'_>> = pending
        .iter()
        .filter(|child| match (anchor, child.anchor) {
            (None, None) => true,
            (Some(anchor), Some(child_anchor)) => child_anchor.eq_ignore_ascii_case(anchor),
            _ => false,
        })
        .collect();
    children.sort_by(|left, right| {
        left.priority
            .cmp(&right.priority)
            .then_with(|| crate::sim::external_modules::canonical_name_order(left.name, right.name))
    });
    for child in children {
        if chain.contains(&child.index) {
            continue;
        }
        chain.push(child.index);
        emit_anchored(Some(child.name), pending, chain);
    }
}

/// One module a match declares, as the rules agreement names it: the pack's
/// canonical entry and the stage it follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeclaredModule {
    pub(crate) entry: String,
    pub(crate) after: Option<String>,
}

/// The modules this match's rules declare, in the order the update chain runs
/// them (§2.5.4), for the multiplayer rules agreement.
///
/// The digested INIs hold the declarations only as bytes; which stage a pack
/// runs after is what plays, so it enters the agreement by name. A rules file
/// that declares none gives an empty list: a stock game's agreement keeps the
/// form it had before modules entered it.
pub(crate) fn declared_chain(
    declared: &crate::rules::external_module::ExternalModuleCatalog,
) -> Result<Vec<DeclaredModule>, ModuleAssemblyErrors> {
    let decls = declared.decls();
    if decls.is_empty() {
        return Ok(Vec::new());
    }
    let catalog = external_modules::catalog_for_declarations(declared)
        .map_err(ModuleAssemblyErrors::from_catalog)?;
    let order =
        plan_update_order(&catalog, decls).map_err(ModuleAssemblyErrors::from_update_plan)?;
    let mut rows = Vec::new();
    for index in order {
        // The chain is built from this catalog, so a missing row is an engine
        // bug, not modder data: refuse rather than silently drop the pack from
        // the agreement, which would let two games disagree on the chain.
        let Some(module) = catalog.get(index) else {
            return Err(ModuleAssemblyErrors::from_update_plan(UpdatePlanErrors {
                errors: vec![UpdatePlanError::MissingCatalogRow { index }],
            }));
        };
        if module.kind != ModuleKind::External {
            continue;
        }
        let decl = decls
            .iter()
            .find(|decl| decl.entry.eq_ignore_ascii_case(module.name));
        rows.push(DeclaredModule {
            entry: module.name.to_string(),
            after: decl.and_then(|decl| decl.after.clone()),
        });
    }
    Ok(rows)
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "module_assembly_tests.rs"]
mod tests;
