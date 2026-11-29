//! Frozen projection of the module SDK: which modules this build hosts, what
//! each one claims, and one hash over all of it.
//!
//! The snapshot is the only object a save manifest, the rules digest or a
//! modder-facing listing needs to read: it holds names and numbers, never a
//! function pointer, and it is derived from [`SdkTables`](super::SdkTables)
//! rather than kept as a second authority.
//!
//! Hash input (in this order, all little-endian):
//! - every module row: index, then its name and a `0` separator;
//! - every capability row, in name order: name, `0`, owner index;
//! - the construction hook count;
//! - the release hook count;
//! - every release row: index, claimed flag, name, `0`;
//! - every update row: index, claimed flag, name, `0`.
//!
//! Two builds that host the same modules with the same claims hash the same;
//! any added, removed or reassigned claim changes the hash.

use super::{CallTable, LifecycleTable};
use crate::sim::entity_layout::ModuleIndex;

/// One hosted module. The index is the identity; the row order is the
/// update-chain order (§2.5.4) and carries no other meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleRow {
    /// Module identity (bitmap bit, table slot).
    pub index: ModuleIndex,
    /// Catalog name.
    pub name: &'static str,
}

/// One named capability and the module that owns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapabilityRow {
    /// The contract name other modules resolve.
    pub name: &'static str,
    /// The module that provides it.
    pub owner: ModuleIndex,
}

/// One module's reserved update row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateRow {
    /// Module identity.
    pub index: ModuleIndex,
    /// Catalog name.
    pub name: &'static str,
    /// Whether the module has claimed its update hook.
    pub claimed: bool,
}

/// One module's reserved release row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleaseRow {
    /// Module identity.
    pub index: ModuleIndex,
    /// Catalog name.
    pub name: &'static str,
    /// Whether the module has claimed its release hook.
    pub claimed: bool,
}

/// The frozen projection. Built once with the tables; read-only afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiSnapshot {
    modules: Vec<ModuleRow>,
    capabilities: Vec<CapabilityRow>,
    construction_hooks: usize,
    release_hooks: usize,
    release: Vec<ReleaseRow>,
    update: Vec<UpdateRow>,
    hash: u64,
}

impl ApiSnapshot {
    /// Every hosted module, in update-chain order.
    pub fn modules(&self) -> &[ModuleRow] {
        &self.modules
    }

    /// Every capability, in name order.
    pub fn capabilities(&self) -> &[CapabilityRow] {
        &self.capabilities
    }

    /// One capability row by name.
    pub fn capability(&self, name: &str) -> Option<&CapabilityRow> {
        self.capabilities
            .binary_search_by(|row| row.name.cmp(name))
            .ok()
            .map(|at| &self.capabilities[at])
    }

    /// How many construction hooks the build registered.
    pub fn construction_hooks(&self) -> usize {
        self.construction_hooks
    }

    /// How many modules claimed a release hook.
    pub fn release_hooks(&self) -> usize {
        self.release_hooks
    }

    /// Every release row, in release-chain order (one per hosted module).
    pub fn release_rows(&self) -> &[ReleaseRow] {
        &self.release
    }

    /// Every update row, in update-chain order (one per hosted module).
    pub fn update_rows(&self) -> &[UpdateRow] {
        &self.update
    }

    /// How many modules claimed their update hook.
    pub fn claimed_updates(&self) -> usize {
        self.update.iter().filter(|row| row.claimed).count()
    }

    /// The projection hash: the value a save manifest or the rules digest
    /// records.
    pub fn hash(&self) -> u64 {
        self.hash
    }
}

/// Project the merged tables into a snapshot.
pub(crate) fn project(lifecycle: &LifecycleTable, calls: &CallTable) -> ApiSnapshot {
    let modules: Vec<ModuleRow> = lifecycle
        .update
        .iter()
        .map(|slot| ModuleRow {
            index: slot.module,
            name: slot.name,
        })
        .collect();
    let capabilities: Vec<CapabilityRow> = calls
        .list()
        .map(|entry| CapabilityRow {
            name: entry.name,
            owner: entry.source,
        })
        .collect();
    let update: Vec<UpdateRow> = lifecycle
        .update
        .iter()
        .map(|slot| UpdateRow {
            index: slot.module,
            name: slot.name,
            claimed: slot.is_claimed(),
        })
        .collect();
    let construction_hooks = lifecycle.construction.len();
    let release_hooks = lifecycle.claimed_releases();
    let release: Vec<ReleaseRow> = lifecycle
        .release
        .iter()
        .map(|slot| ReleaseRow {
            index: slot.module,
            name: slot.name,
            claimed: slot.is_claimed(),
        })
        .collect();

    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for row in &modules {
        hash = mix(hash, row.index.get());
        hash = mix_name(hash, row.name);
    }
    for row in &capabilities {
        hash = mix_name(hash, row.name);
        hash = mix(hash, row.owner.get());
    }
    hash = mix_wide(hash, construction_hooks as u64);
    hash = mix_wide(hash, release_hooks as u64);
    for row in &release {
        hash = mix(hash, row.index.get());
        hash = mix_wide(hash, u64::from(row.claimed));
        hash = mix_name(hash, row.name);
    }
    for row in &update {
        hash = mix(hash, row.index.get());
        hash = mix_wide(hash, u64::from(row.claimed));
        hash = mix_name(hash, row.name);
    }

    ApiSnapshot {
        modules,
        capabilities,
        construction_hooks,
        release_hooks,
        release,
        update,
        hash,
    }
}

/// FNV-1a over one byte.
fn mix(mut hash: u64, byte: u8) -> u64 {
    hash ^= u64::from(byte);
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// FNV-1a over a value's little-endian bytes, so a count or flag is covered
/// without widening the byte loop's signature.
fn mix_wide(mut hash: u64, value: u64) -> u64 {
    for byte in value.to_le_bytes() {
        hash = mix(hash, byte);
    }
    hash
}

/// FNV-1a over a name and its terminating separator.
fn mix_name(mut hash: u64, name: &str) -> u64 {
    for byte in name.bytes() {
        hash = mix(hash, byte);
    }
    mix(hash, 0)
}
