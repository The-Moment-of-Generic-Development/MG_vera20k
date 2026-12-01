//! Module API: cold registration, the capability table, the lifecycle and the
//! hot call routing. Module-owned adapters (a view over one module's row, the
//! `register_*` entry a module bootstraps with) live beside that module, not here.
//! tables (docs/zh-CN/ModuleTrail-proposal.md v2, stage M2).
//!
//! Two stages, one contract:
//!
//! - **Cold path** (once, when the tables are built): a module declares itself
//!   through the fixed entry [`ModuleRegistrar`] — lifecycle hooks
//!   (construction / update) and named capabilities
//!   ([`ModuleRegistrar::provide`]). The engine merges the claims into
//!   [`LifecycleTable`] and [`CallTable`].
//! - **Hot path**: the master frame drives the update batch in chain order
//!   (§2.5.4); unclaimed slots are skipped. A capability
//!   call resolves its name in
//!   [`CallTable`], builds the [`StoreSet`] boundary, then calls the `fn`
//!   pointer. No `Any`, no downcast, no manager lookup on the way.
//!
//! Answers may carry a type; [`reflection`] is the only module that names
//! `Any`, and it is read-only. Managers (the stateful-manager ABI planned for
//! M4) arrive as an addition to these tables, never beside them.
//!
//! ## What is frozen
//! The registration entry, the capability name (a `&'static str`) and the
//! callee shape `fn(QueryCtx<'_>) -> CallResult`. A new capability changes no
//! engine code; a new *kind* of ABI does (proposal §5).
//!
//! ## Dependency rules
//! - Part of sim/: reads the module catalog's indices; no rules, no
//!   presentation, no IO, no JIT, no runtime artifact loading.
//! - sim/ never depends on render/, ui/, audio/, net/.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::sync::OnceLock;

use crate::sim::entity_layout::ModuleIndex;
use crate::sim::world::{InstallCtx, ObjectSubstrate};

mod api_snapshot;
pub mod reflection;
pub mod store_set;

pub use api_snapshot::{ApiSnapshot, CapabilityRow, ModuleRow, UpdateRow};
pub use reflection::{ReflectValue, Reflected};
pub use store_set::StoreSet;

/// Construction-hook ABI: the same view the native phases receive.
pub type ConstructHook = fn(&mut InstallCtx<'_>);
/// Update-hook ABI: one frame-step batch (`LifecycleCtx` in the proposal).
pub type UpdateHook = fn(&mut UpdateCtx<'_>);
/// Release-hook ABI: the object entered `Releasing`; the hook undoes the
/// module's own state for it and returns. It never fails: a panic is isolated
/// and logged, and the chain continues (§2.5.3).
pub type ReleaseHook = fn(&mut ReleaseCtx<'_>);

/// Arguments of one capability call.
///
/// The triple ABI (`a`/`b`) is shelved: a callee that needs more than an
/// entity id receives a typed view through [`CallArgs`] when its first real
/// consumer lands, instead of three untyped slots now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CallArgs {
    /// The entity the question is about (0 = no particular entity).
    pub entity: u64,
}

/// What a capability answers.
///
/// Not `Copy`: [`CallResult::Value`] owns one erased value.
#[derive(Debug)]
pub enum CallResult {
    /// A plain number: counts, flags, ids.
    Ok {
        /// The answer.
        value: i64,
    },
    /// A typed answer; recover it with [`ReflectValue::take`].
    Value(ReflectValue),
    /// No capability is registered under that name.
    UnknownName,
    /// The capability exists but has nothing for this call: no such entity,
    /// no row, not applicable. Not an error.
    Declined,
}

impl CallResult {
    /// The typed answer, when this result carries one.
    pub fn into_value(self) -> Option<ReflectValue> {
        match self {
            Self::Value(value) => Some(value),
            _ => None,
        }
    }

    /// The numeric answer, when this result carries one.
    pub fn into_i64(self) -> Option<i64> {
        match self {
            Self::Ok { value } => Some(value),
            _ => None,
        }
    }
}

/// The callable side of a capability.
///
/// One variant today: the read-only query. A command ABI arrives with its
/// first consumer (M4) as another variant here, not as a second table.
#[derive(Clone, Copy)]
pub enum Callee {
    /// Read-only query over the [`StoreSet`] boundary.
    Query(QueryFn),
}

/// A read-only capability: the stores it may read and the arguments.
pub type QueryFn = fn(QueryCtx<'_>) -> CallResult;

/// The view one query receives.
#[derive(Clone, Copy)]
pub struct QueryCtx<'a> {
    /// What the callee may read — and nothing else is in scope.
    pub stores: StoreSet<'a>,
    /// What is being asked about.
    pub args: CallArgs,
}

/// One row of the [`CallTable`]: a name, its owner and how to call it.
#[derive(Clone, Copy)]
pub struct CallEntry {
    /// The capability name; its stability is the contract.
    pub name: &'static str,
    /// The module that provides it.
    pub source: ModuleIndex,
    /// How to call it.
    pub callee: Callee,
}

/// A module's lifecycle claims. Both hooks are optional: a module with neither
/// says nothing here and costs nothing.
#[derive(Debug, Default, Clone, Copy)]
pub struct LifecycleCaps {
    /// Runs once per object construction, after the native phases.
    pub construction: Option<ConstructHook>,
    /// Runs once per frame, in the match's update-chain order (§2.5.4).
    pub update: Option<UpdateHook>,
    /// Runs once when the object is released. A module that owns state which
    /// outlives the entity (a store row, a queue entry) implements this.
    pub release: Option<ReleaseHook>,
}

impl LifecycleCaps {
    /// Claims a construction hook only.
    pub fn construction(hook: ConstructHook) -> Self {
        Self {
            construction: Some(hook),
            update: None,
            release: None,
        }
    }

    /// Claims an update hook only.
    pub fn update(hook: UpdateHook) -> Self {
        Self {
            construction: None,
            update: Some(hook),
            release: None,
        }
    }

    /// Claims a release hook only.
    pub fn release(hook: ReleaseHook) -> Self {
        Self {
            construction: None,
            update: None,
            release: Some(hook),
        }
    }
}

/// Why a module's claims were refused. Registration reports these; nothing
/// panics on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterError {
    /// Two modules provided the same capability name.
    DuplicateName {
        /// The contested name.
        name: &'static str,
    },
    /// A capability was provided under an empty name (unreachable by callers).
    EmptyName {
        /// The module that tried.
        module: ModuleIndex,
    },
    /// A module claimed lifecycle hooks twice. The first claim is kept.
    DuplicateLifecycle {
        /// The module that tried.
        module: ModuleIndex,
    },
}

impl fmt::Display for RegisterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateName { name } => {
                write!(f, "duplicate capability name {name:?}")
            }
            Self::EmptyName { module } => {
                write!(
                    f,
                    "module {} provided an empty capability name",
                    module.get()
                )
            }
            Self::DuplicateLifecycle { module } => {
                write!(f, "module {} claimed lifecycle hooks twice", module.get())
            }
        }
    }
}

/// Every refusal from one table build, in registration order.
#[derive(Debug, Clone, Default)]
pub struct SdkErrors {
    errors: Vec<RegisterError>,
}

impl SdkErrors {
    /// The refusals, in registration order.
    pub fn errors(&self) -> &[RegisterError] {
        &self.errors
    }

    /// Whether anything was refused (always false in an `Err`).
    pub fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    /// How many claims were refused.
    pub fn len(&self) -> usize {
        self.errors.len()
    }
}

impl fmt::Display for SdkErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "module SDK registration refused")?;
        for error in &self.errors {
            write!(f, "; {error}")?;
        }
        Ok(())
    }
}

impl Error for SdkErrors {}

/// One module's claims, read out of its registrar.
pub struct ModuleClaims {
    /// The claiming module.
    pub module: ModuleIndex,
    /// The module's catalog name, for diagnostics and the reserved slot.
    pub name: &'static str,
    /// Its lifecycle hooks.
    pub lifecycle: LifecycleCaps,
    /// Its capabilities.
    pub provides: Vec<CallEntry>,
    /// Refusals found while recording these claims.
    pub errors: Vec<RegisterError>,
}

/// The one fixed registration entry (proposal §2). A module calls
/// [`Self::lifecycle`] / [`Self::provide`] inside it; the engine reads the
/// claims out afterwards with [`Self::take`]. Builtin and external modules
/// register through the same door.
pub struct ModuleRegistrar<'a> {
    module: ModuleIndex,
    name: &'static str,
    lifecycle: LifecycleCaps,
    claimed_lifecycle: bool,
    provides: Vec<CallEntry>,
    errors: Vec<RegisterError>,
    marker: std::marker::PhantomData<&'a ()>,
}

impl<'a> ModuleRegistrar<'a> {
    /// A registrar for one catalog module.
    pub(crate) fn for_module(module: ModuleIndex, name: &'static str) -> Self {
        Self {
            module,
            name,
            lifecycle: LifecycleCaps::default(),
            claimed_lifecycle: false,
            provides: Vec::new(),
            errors: Vec::new(),
            marker: std::marker::PhantomData,
        }
    }

    /// The module being registered.
    pub fn module(&self) -> ModuleIndex {
        self.module
    }

    /// Claim lifecycle hooks. A second claim is refused
    /// ([`RegisterError::DuplicateLifecycle`]) and the first one stands: a
    /// silent overwrite would drop a hook the module meant to keep.
    pub fn lifecycle(&mut self, caps: LifecycleCaps) {
        if self.claimed_lifecycle {
            self.errors.push(RegisterError::DuplicateLifecycle {
                module: self.module,
            });
            return;
        }
        self.claimed_lifecycle = true;
        self.lifecycle = caps;
    }

    /// Provide one named capability (proposal §4.2). The name is the contract:
    /// other modules resolve it, so an empty or duplicated name is refused
    /// rather than silently unreachable.
    pub fn provide(&mut self, name: &'static str, callee: Callee) {
        if name.is_empty() {
            self.errors.push(RegisterError::EmptyName {
                module: self.module,
            });
            return;
        }
        self.provides.push(CallEntry {
            name,
            source: self.module,
            callee,
        });
    }

    /// Read the claims out. Called once by the table builder.
    pub(crate) fn take(&mut self) -> ModuleClaims {
        ModuleClaims {
            module: self.module,
            name: self.name,
            lifecycle: std::mem::take(&mut self.lifecycle),
            provides: std::mem::take(&mut self.provides),
            errors: std::mem::take(&mut self.errors),
        }
    }
}

/// One module's reserved row in the update batch.
///
/// Every catalog module owns a row, in chain order (§2.5.4), so a module's
/// position never depends on whether it has claimed its hook yet. A module
/// that claims nothing leaves `hook: None`: the slot is a placeholder, and
/// the batch skips it.
#[derive(Debug, Clone, Copy)]
pub struct UpdateSlot {
    /// The module this row belongs to.
    pub module: ModuleIndex,
    /// The module's catalog name.
    pub name: &'static str,
    /// The module's claimed hook; `None` while the slot is a placeholder.
    pub hook: Option<UpdateHook>,
}

impl UpdateSlot {
    /// Whether the module has claimed this slot.
    pub fn is_claimed(&self) -> bool {
        self.hook.is_some()
    }
}

/// One module's reserved row in the release batch.
///
/// The row is reserved for the same reason as an update row: a module's
/// identity never depends on whether it has something to release yet. A
/// module that owns no state beyond its entity leaves `hook: None`.
#[derive(Debug, Clone, Copy)]
pub struct ReleaseSlot {
    /// The module this row belongs to.
    pub module: ModuleIndex,
    /// The module's catalog name.
    pub name: &'static str,
    /// The module's claimed hook; `None` while the slot is a placeholder.
    pub hook: Option<ReleaseHook>,
}

impl ReleaseSlot {
    /// Whether the module has claimed this slot.
    pub fn is_claimed(&self) -> bool {
        self.hook.is_some()
    }
}

/// Merged lifecycle claims (proposal §2's `LifecycleTable`). Construction hooks
/// run in claim order; update and release rows follow this match's declared
/// chain (§2.5.4), which is catalog order when no pack names an anchor.
#[derive(Debug, Default, Clone)]
pub struct LifecycleTable {
    /// Construction hooks, in claim order.
    pub construction: Vec<ConstructHook>,
    /// One reserved row per registered module, in update-chain order.
    pub update: Vec<UpdateSlot>,
    /// One reserved row per registered module, in the same chain order.
    /// Release runs in that order until §2.5.3's cascade order is pinned by a
    /// golden trace.
    pub release: Vec<ReleaseSlot>,
}

impl LifecycleTable {
    /// How many modules have claimed their update slot: what `run_update`
    /// runs.
    pub fn claimed_updates(&self) -> usize {
        self.update.iter().filter(|slot| slot.is_claimed()).count()
    }

    /// How many modules have claimed their release slot.
    pub fn claimed_releases(&self) -> usize {
        self.release.iter().filter(|slot| slot.is_claimed()).count()
    }
}

/// The name → callee table (proposal §2's `CallTable`).
///
/// `BTreeMap`: iteration order is the name order, so `list` and any
/// table-driven batch are deterministic across runs and machines.
#[derive(Default)]
pub struct CallTable {
    entries: BTreeMap<&'static str, CallEntry>,
}

impl CallTable {
    /// Look one capability up by name.
    pub fn get(&self, name: &str) -> Option<&CallEntry> {
        self.entries.get(name)
    }

    /// Every capability, in name order (proposal §4.2's `list`).
    pub fn list(&self) -> impl Iterator<Item = &CallEntry> {
        self.entries.values()
    }

    /// Every capability name, in name order.
    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        self.entries.keys().copied()
    }

    /// How many capabilities are registered.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the table is empty (no modules provide capabilities).
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Insert one row; `false` when the name was taken.
    fn insert(&mut self, entry: CallEntry) -> bool {
        self.entries.insert(entry.name, entry).is_none()
    }
}

/// The merged cold-path result: everything the modules claimed, in one place
/// for the engine to drive.
pub struct SdkTables {
    /// Merged lifecycle claims.
    pub lifecycle: LifecycleTable,
    calls: CallTable,
    snapshot: ApiSnapshot,
}

impl SdkTables {
    /// The capability table.
    pub fn calls(&self) -> &CallTable {
        &self.calls
    }

    /// The frozen projection of these tables: modules, capabilities, claims
    /// and one hash. What a save manifest, the rules digest or a modder-facing
    /// listing reads instead of the function pointers.
    pub fn snapshot(&self) -> &ApiSnapshot {
        &self.snapshot
    }

    /// Dispatch one named capability: resolve the row, then call its `fn`
    /// pointer under the read boundary. This is the whole hot path — there is
    /// no manager lookup and no type recovery on the way in.
    pub fn query(&self, name: &str, args: CallArgs, stores: StoreSet<'_>) -> CallResult {
        let Some(entry) = self.calls.get(name) else {
            return CallResult::UnknownName;
        };
        match entry.callee {
            Callee::Query(query) => query(QueryCtx { stores, args }),
        }
    }

    /// The construction batch: every claimed construction hook in claim order,
    /// after the native phases (proposal §2's driving order).
    pub fn run_construction(&self, ctx: &mut InstallCtx<'_>) {
        for hook in &self.lifecycle.construction {
            hook(ctx);
        }
    }

    /// The update batch: every claimed slot in update-chain order (§2.5.4),
    /// skipping the placeholders. Returns how many hooks ran (0 keeps the call cheap
    /// for a binary with no module updates).
    pub fn run_update(&self, ctx: &mut UpdateCtx<'_>) -> usize {
        let mut ran = 0;
        for slot in &self.lifecycle.update {
            let Some(hook) = slot.hook else {
                continue;
            };
            ctx.enter_module(slot.module);
            hook(ctx);
            ctx.leave_module();
            ran += 1;
        }
        ran
    }

    /// The release batch: every claimed release hook in chain order (§2.5.3).
    ///
    /// Each hook runs inside the isolation layer, so a panicking module is
    /// logged and the remaining modules still release. Returns how many hooks
    /// were attempted, panics included: the chain always walks every row.
    pub fn run_release(&self, ctx: &mut ReleaseCtx<'_>) -> usize {
        let mut ran = 0;
        for slot in &self.lifecycle.release {
            let Some(hook) = slot.hook else {
                continue;
            };
            ctx.enter_module(slot.module);
            crate::sim::world::release::isolate_extension(slot.name, || hook(ctx));
            ctx.leave_module();
            ran += 1;
        }
        ran
    }
}

/// The frame-context slice an update hook receives (proposal §1 `update`).
///
/// It carries the substrate (module stores live there) and the frame ordinal;
/// it does not carry the world, because an update hook is a module-batch step,
/// not a second master frame.
pub struct UpdateCtx<'a> {
    substrate: &'a mut ObjectSubstrate,
    frame: u32,
    /// The chain row this step runs (§2.5.4): the batch sets it before each
    /// hook, so a module can walk the entities that declare it.
    module: Option<ModuleIndex>,
}

impl<'a> UpdateCtx<'a> {
    /// Build the context for one batch step.
    pub(crate) fn new(substrate: &'a mut ObjectSubstrate, frame: u32) -> Self {
        Self {
            substrate,
            frame,
            module: None,
        }
    }

    /// The binary frame every step of this master frame observes.
    pub fn frame(&self) -> u32 {
        self.frame
    }

    /// The module whose hook is running, or `None` outside a batch step. The
    /// batch sets it before the row's hook and clears it after, so a step never
    /// sees another row's identity.
    pub fn module(&self) -> Option<ModuleIndex> {
        self.module
    }

    /// The ids of the entities that declare **this step's** module, in storage
    /// order `(class, slot)` (§2.5.1, §2.5.5, §2.5.7), or `None` outside a batch
    /// step.
    ///
    /// There is no way to ask for another module's rows: the answer is the
    /// chain row's own set. The walk reads the module's own dense member table
    /// (§2.5.1), so it costs the step's own objects, not the store; modules
    /// should still call it once per step, not per entity. The order is storage
    /// order, not id order, so a step's rows come in the order the store keeps
    /// them.
    pub fn own_entity_ids(&self) -> Option<Vec<u64>> {
        self.module
            .map(|module| self.substrate.ids_with_module(module))
    }

    /// The rows of the entities that declare **this step's** module, as
    /// `(handle, id)` in storage order `(class, slot)` (§2.5.7), or `None`
    /// outside a batch step.
    ///
    /// One walk answers both questions a step asks of its objects: the handle
    /// is the row to read (`substrate.entities.row(handle.slot)`), the id is
    /// the key its module store keeps. A step that needs both calls this once
    /// rather than walking twice through [`Self::own_handles`] and
    /// [`Self::own_entity_ids`].
    pub fn own_rows(&self) -> Option<Vec<(crate::sim::entity_layout_class::EntityHandle, u64)>> {
        self.module
            .map(|module| self.substrate.module_rows_in_storage_order(module))
    }

    /// The handles of the entities that declare **this step's** module, in
    /// storage order `(class, slot)` (§2.5.7), or `None` outside a batch step.
    ///
    /// Same ownership rule as [`Self::own_entity_ids`]: the answer is the chain
    /// row's own set. A handle names the row's slot and generation, so the step
    /// reads it with the substrate's slot row instead of looking the id up
    /// first; the generation is the store's, so a handle read here names the
    /// row the walk will read.
    pub fn own_handles(&self) -> Option<Vec<crate::sim::entity_layout_class::EntityHandle>> {
        self.module
            .map(|module| self.substrate.handles_with_module(module))
    }

    /// Enter one chain row; the batch calls this before the row's hook.
    pub(crate) fn enter_module(&mut self, module: ModuleIndex) {
        self.module = Some(module);
    }

    /// Leave the row; the batch calls this after the row's hook returns.
    pub(crate) fn leave_module(&mut self) {
        self.module = None;
    }
}

/// The context a release hook receives (proposal §3.3).
///
/// It carries the substrate and the id being released, and nothing else: the
/// hook undoes its own module's state for that one object, while the object is
/// still `Releasing` and its row is present. Cascading to other objects is the
/// engine's job, not the module's (§2.5.3).
pub struct ReleaseCtx<'a> {
    substrate: &'a mut ObjectSubstrate,
    stable_id: u64,
    /// The chain row this step runs (§2.5.3), set before the hook and cleared
    /// after it, symmetrically to the update batch.
    module: Option<ModuleIndex>,
}

impl<'a> ReleaseCtx<'a> {
    /// Build the context for one released object.
    pub(crate) fn new(substrate: &'a mut ObjectSubstrate, stable_id: u64) -> Self {
        Self {
            substrate,
            stable_id,
            module: None,
        }
    }

    /// The object whose release is running.
    pub fn stable_id(&self) -> u64 {
        self.stable_id
    }

    /// The module whose release hook is running, or `None` outside a step.
    pub fn module(&self) -> Option<ModuleIndex> {
        self.module
    }

    /// Enter one chain row; the batch calls this before the row's hook.
    pub(crate) fn enter_module(&mut self, module: ModuleIndex) {
        self.module = Some(module);
    }

    /// Leave the row; the batch calls this after the row's hook returns.
    pub(crate) fn leave_module(&mut self) {
        self.module = None;
    }

    /// Drop the released object's miner row (and bit) through the substrate.
    pub fn remove_miner(&mut self) {
        self.substrate.install_miner(self.stable_id, None);
    }
}

/// The one SDK entry the engine hosts: the merged tables for this binary's
/// registered modules, built once.
///
/// A binary whose modules contradict each other fails here, loudly, with every
/// refusal listed — models are static, so this cannot fail mid-match.
pub fn api_tables() -> &'static SdkTables {
    static TABLES: OnceLock<SdkTables> = OnceLock::new();
    TABLES.get_or_init(|| match build_api_tables() {
        Ok(tables) => tables,
        Err(errors) => panic!("{errors}"),
    })
}

/// Cold-path build: register every catalog module through the fixed entry and
/// merge the claims. Pure over the catalog, so tests exercise it directly.
fn build_api_tables() -> Result<SdkTables, SdkErrors> {
    tables_for_catalog(crate::sim::external_modules::table())
}

/// Build the merged tables for any catalog, not only the process-wide one: the
/// per-match assembly (§2.5.4) builds its own, and a test can build one without
/// touching the singleton.
pub(crate) fn tables_for_catalog(
    catalog: &crate::sim::external_modules::ModuleCatalog,
) -> Result<SdkTables, SdkErrors> {
    tables_for_catalog_ordered(catalog, &[])
}

/// Build the merged tables with the update chain in `order` (§2.5.4).
///
/// `order` lists the modules in the sequence their update hooks run; a module
/// it omits keeps its catalog position after every ranked row. The catalog
/// still fixes identity (index = bitmap bit); this only permutes rows.
pub(crate) fn tables_for_catalog_ordered(
    catalog: &crate::sim::external_modules::ModuleCatalog,
    order: &[ModuleIndex],
) -> Result<SdkTables, SdkErrors> {
    let claims = catalog.iter().map(|module| {
        let mut registrar = ModuleRegistrar::for_module(module.index, module.name);
        if let Some(register) = module.sdk_register {
            register(&mut registrar);
        }
        registrar.take()
    });
    merge_claims_in_order(claims, order)
}

/// Stable sort of lifecycle rows into the declared chain: ranked rows first in
/// `order`'s sequence, unranked rows after them in claim order. Used for both
/// the update and release batches so they share one chain (§2.5.4).
fn order_chain<T>(
    mut rows: Vec<T>,
    order: &[ModuleIndex],
    module: impl Fn(&T) -> ModuleIndex,
) -> Vec<T> {
    if order.is_empty() {
        return rows;
    }
    let rank = |row: &T| {
        order
            .iter()
            .position(|index| *index == module(row))
            .unwrap_or(usize::MAX)
    };
    rows.sort_by_key(rank);
    rows
}

/// Merge module claims into the engine tables. Every refusal is collected
/// rather than thrown, so one build reports all of them.
pub fn merge_claims(
    claims: impl IntoIterator<Item = ModuleClaims>,
) -> Result<SdkTables, SdkErrors> {
    merge_claims_in_order(claims, &[])
}

/// [`merge_claims`] with the update chain permuted into `order` (§2.5.4).
pub(crate) fn merge_claims_in_order(
    claims: impl IntoIterator<Item = ModuleClaims>,
    order: &[ModuleIndex],
) -> Result<SdkTables, SdkErrors> {
    let mut errors = Vec::new();
    let mut lifecycle = LifecycleTable::default();
    let mut calls = CallTable::default();

    for claim in claims {
        errors.extend(claim.errors);
        if let Some(hook) = claim.lifecycle.construction {
            lifecycle.construction.push(hook);
        }
        lifecycle.update.push(UpdateSlot {
            module: claim.module,
            name: claim.name,
            hook: claim.lifecycle.update,
        });
        lifecycle.release.push(ReleaseSlot {
            module: claim.module,
            name: claim.name,
            hook: claim.lifecycle.release,
        });
        for entry in claim.provides {
            if !calls.insert(entry) {
                errors.push(RegisterError::DuplicateName { name: entry.name });
            }
        }
    }

    lifecycle.update = order_chain(lifecycle.update, order, |row| row.module);
    lifecycle.release = order_chain(lifecycle.release, order, |row| row.module);
    if errors.is_empty() {
        let snapshot = api_snapshot::project(&lifecycle, &calls);
        Ok(SdkTables {
            lifecycle,
            calls,
            snapshot,
        })
    } else {
        Err(SdkErrors { errors })
    }
}
