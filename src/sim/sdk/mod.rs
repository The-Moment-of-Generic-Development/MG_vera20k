//! Module SDK: cold registration, the capability table and the lifecycle
//! tables (docs/zh-CN/ModuleTrail-proposal.md v2, stage M2).
//!
//! Two stages, one contract:
//!
//! - **Cold path** (once, when the tables are built): a module declares itself
//!   through the fixed entry [`ModuleRegistrar`] — lifecycle hooks
//!   (construction / update) and named capabilities
//!   ([`ModuleRegistrar::provide`]). The engine merges the claims into
//!   [`LifecycleTable`] and [`CallTable`].
//! - **Hot path**: the master frame drives one update slot per catalog module
//!   in registration order (M3); unclaimed slots are skipped. A capability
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

pub mod reflection;
pub mod store_set;

pub use reflection::{ReflectValue, Reflected};
pub use store_set::StoreSet;

/// Construction-hook ABI: the same view the native phases receive.
pub type ConstructHook = fn(&mut InstallCtx<'_>);
/// Update-hook ABI: one frame-step batch (`LifecycleCtx` in the proposal).
pub type UpdateHook = fn(&mut UpdateCtx<'_>);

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
    /// Runs once per frame, in registration order.
    pub update: Option<UpdateHook>,
}

impl LifecycleCaps {
    /// Claims a construction hook only.
    pub fn construction(hook: ConstructHook) -> Self {
        Self {
            construction: Some(hook),
            update: None,
        }
    }

    /// Claims an update hook only.
    pub fn update(hook: UpdateHook) -> Self {
        Self {
            construction: None,
            update: Some(hook),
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
/// Every catalog module owns a row, in registration order, so a module's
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

/// Merged lifecycle claims (proposal §2's `LifecycleTable`). Construction and
/// update order is catalog registration order until a system table re-orders
/// them (P5).
#[derive(Debug, Default, Clone)]
pub struct LifecycleTable {
    /// Construction hooks, in registration order.
    pub construction: Vec<ConstructHook>,
    /// One reserved row per registered module, in registration order.
    pub update: Vec<UpdateSlot>,
}

impl LifecycleTable {
    /// How many modules have claimed their update slot: what `run_update`
    /// runs.
    pub fn claimed_updates(&self) -> usize {
        self.update.iter().filter(|slot| slot.is_claimed()).count()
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
}

impl SdkTables {
    /// The capability table.
    pub fn calls(&self) -> &CallTable {
        &self.calls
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

    /// The construction batch: every claimed construction hook in registration
    /// order, after the native phases (proposal §2's driving order).
    pub fn run_construction(&self, ctx: &mut InstallCtx<'_>) {
        for hook in &self.lifecycle.construction {
            hook(ctx);
        }
    }

    /// The update batch: every claimed slot in registration order, skipping
    /// the placeholders. Returns how many hooks ran (0 keeps the call cheap
    /// for a binary with no module updates).
    pub fn run_update(&self, ctx: &mut UpdateCtx<'_>) -> usize {
        let mut ran = 0;
        for slot in &self.lifecycle.update {
            let Some(hook) = slot.hook else {
                continue;
            };
            hook(ctx);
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
    /// The substrate owning the module stores.
    pub substrate: &'a mut ObjectSubstrate,
    /// The binary frame every step of this master frame observes.
    pub frame: u32,
}

impl UpdateCtx<'_> {
    /// The miner store, for the module that owns it.
    pub fn miner_store(&mut self) -> &mut crate::sim::miner::MinerStore {
        &mut self.substrate.miner_store
    }
}

/// The one SDK entry the engine hosts: the merged tables for this binary's
/// registered modules, built once.
///
/// A binary whose modules contradict each other fails here, loudly, with every
/// refusal listed — models are static, so this cannot fail mid-match.
pub fn sdk_tables() -> &'static SdkTables {
    static TABLES: OnceLock<SdkTables> = OnceLock::new();
    TABLES.get_or_init(|| match build_sdk_tables() {
        Ok(tables) => tables,
        Err(errors) => panic!("{errors}"),
    })
}

/// Cold-path build: register every catalog module through the fixed entry and
/// merge the claims. Pure over the catalog, so tests exercise it directly.
fn build_sdk_tables() -> Result<SdkTables, SdkErrors> {
    let catalog = crate::sim::external_modules::table();
    merge_claims(catalog.iter().map(|module| {
        let mut registrar = ModuleRegistrar::for_module(module.index, module.name);
        if let Some(register) = module.sdk_register {
            register(&mut registrar);
        }
        registrar.take()
    }))
}

/// Merge module claims into the engine tables. Every refusal is collected
/// rather than thrown, so one build reports all of them.
pub fn merge_claims(
    claims: impl IntoIterator<Item = ModuleClaims>,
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
        for entry in claim.provides {
            if !calls.insert(entry) {
                errors.push(RegisterError::DuplicateName { name: entry.name });
            }
        }
    }

    if errors.is_empty() {
        Ok(SdkTables { lifecycle, calls })
    } else {
        Err(SdkErrors { errors })
    }
}
