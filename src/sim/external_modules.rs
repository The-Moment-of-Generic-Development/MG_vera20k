//! Module catalog: builtin table + the packs that self-declare.
//!
//! - [`register_builtin`] owns the engine's dual-track probes.
//! - [`register_packs`] is the one place that names the linked packs, in
//!   declaration order; each pack declares its own module names, probes and SDK
//!   claims. Every pack registers in every build: a pack contributes a *live*
//!   module only when the game's data installs one, never because a build
//!   feature exists. The catalog therefore has the same shape everywhere, and a
//!   save records the same module indices for the same game data.
//! - Lifecycle claims (construction / update) go through the SDK registrar
//!   (`sim::sdk`, ModuleTrail-proposal v2): a module's `sdk_register`
//!   announces hooks, named capabilities and its Manager; the engine drives
//!   them from the merged SDK tables. The catalog row keeps only the
//!   probe + the fixed registration entry.

use std::sync::LazyLock;

use crate::sim::entity_layout::{ModuleBits, ModuleIndex, ModuleRegistry};
use crate::sim::sdk::ModuleRegistrar;

use super::GameEntity;

type AttachedFn = fn(&GameEntity) -> bool;

/// The one SDK registration entry per module (proposal §2): modules call
/// `reg.lifecycle / reg.provide` inside it. Builtin modules
/// (like miner) and feature packs both pass through this door.
pub(crate) type SdkRegisterFn = fn(&mut ModuleRegistrar<'_>);

/// One catalog row (builtin or external).
#[derive(Clone, Copy)]
pub(crate) struct CatalogModule {
    pub(crate) name: &'static str,
    pub(crate) index: ModuleIndex,
    pub(crate) attached: AttachedFn,
    /// Builtin/external split; parity checks and diagnostics read it, the
    /// SDK tables key by index (M5's artifact loader names the externals).
    #[allow(dead_code)]
    pub(crate) kind: ModuleKind,
    /// The fixed SDK registration entry (ModuleTrail v2): the module's
    /// lifecycle / provide / manager claims. `None` until the module's
    /// owner migrates it off the direct `on_construct` field.
    pub(crate) sdk_register: Option<SdkRegisterFn>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModuleKind {
    Builtin,
    External,
}

/// Named handles for builtin modules (stable registration order).
pub struct BuiltinModules {
    pub miner: ModuleIndex,
    pub capture: ModuleIndex,
    pub spawn: ModuleIndex,
    pub cloak: ModuleIndex,
    pub slave: ModuleIndex,
    pub bomb: ModuleIndex,
    pub voxel_recoil: ModuleIndex,
    pub infantry: ModuleIndex,
    pub building: ModuleIndex,
    pub building_art: ModuleIndex,
    pub damage_fires: ModuleIndex,
    pub animation: ModuleIndex,
    pub invulnerability: ModuleIndex,
    pub rocking: ModuleIndex,
    pub locomotor: ModuleIndex,
    pub low_bridge_tube: ModuleIndex,
    pub ares_super: ModuleIndex,
    pub disguise: ModuleIndex,
    pub ammo: ModuleIndex,
    pub behind_anim: ModuleIndex,
}

/// Append-only builder used by builtin registration and external entries.
pub struct ModuleCatalogBuilder {
    registry: ModuleRegistry,
    modules: Vec<CatalogModule>,
}

impl ModuleCatalogBuilder {
    fn new() -> Self {
        Self {
            registry: ModuleRegistry::new(),
            modules: Vec::new(),
        }
    }

    /// Declare a module (builtin or external). Returns its bit index.
    pub fn declare(
        &mut self,
        name: &'static str,
        kind: ModuleKind,
        attached: AttachedFn,
    ) -> ModuleIndex {
        let index = self.registry.register(name);
        self.modules.push(CatalogModule {
            name,
            index,
            attached,
            kind,
            sdk_register: None,
        });
        index
    }

    /// Convenience for feature entries.
    pub fn declare_external(&mut self, name: &'static str, attached: AttachedFn) -> ModuleIndex {
        self.declare(name, ModuleKind::External, attached)
    }

    /// Declare an external module whose SDK registration announces a
    /// construction hook (ModuleTrail v2 M0: the former
    /// `declare_external_with_construct` migrated onto the registrar). The
    /// hook runs after every native phase, in registration order, driven by
    /// the merged SDK lifecycle table — not by this catalog row.
    pub fn declare_external_sdk(
        &mut self,
        name: &'static str,
        attached: AttachedFn,
        sdk_register: SdkRegisterFn,
    ) -> ModuleIndex {
        let index = self.registry.register(name);
        self.modules.push(CatalogModule {
            name,
            index,
            attached,
            kind: ModuleKind::External,
            sdk_register: Some(sdk_register),
        });
        index
    }

    /// Declare a builtin module whose SDK registration announces a named
    /// capability (ModuleTrail v2 M2): the module's cold-path claim enters the
    /// merged CallTable. Builtin lifecycle claims (construction phases) stay
    /// native phase entries — only the registrar-visible surface goes here.
    pub fn declare_builtin_sdk(
        &mut self,
        name: &'static str,
        attached: AttachedFn,
        sdk_register: SdkRegisterFn,
    ) -> ModuleIndex {
        let index = self.registry.register(name);
        self.modules.push(CatalogModule {
            name,
            index,
            attached,
            kind: ModuleKind::Builtin,
            sdk_register: Some(sdk_register),
        });
        index
    }
}

/// Finished catalog: builtin rows, then each linked pack's rows.
pub struct ModuleCatalog {
    registry: ModuleRegistry,
    modules: Vec<CatalogModule>,
    pub builtin: BuiltinModules,
}

impl ModuleCatalog {
    pub fn registry(&self) -> &ModuleRegistry {
        &self.registry
    }

    pub fn iter(&self) -> impl Iterator<Item = &CatalogModule> {
        self.modules.iter()
    }

    pub fn by_name(&self, name: &str) -> Option<&CatalogModule> {
        self.modules.iter().find(|m| m.name == name)
    }
}

/// Every linked pack, in declaration order. This is the only list: a pack owns
/// its module names, probes and SDK claims, so adding one adds a module row the
/// engine never has to name. Packs are Rust modules compiled into the binary, so
/// the set is fixed at build time by construction; a pack that loads from an
/// artifact later (M5) names itself at run time instead.
fn register_packs(catalog: &mut ModuleCatalogBuilder) {
    crate::sim::ares_construction::register_external_modules(catalog);
    crate::sim::attach_effect::register_external_modules(catalog);
    declare_shield(catalog);
}

/// The `shield` pack. Its state (`Seldom.shield`, the `Shield.*` readers, the
/// warhead fields) compiles only with `phobos`, so a build without it declares
/// the row with a probe that never fires and no SDK claims. The module keeps its
/// index on every target, which is what a save's part bits refer to, and the
/// game's data — not the build — decides whether the capability does anything.
fn declare_shield(catalog: &mut ModuleCatalogBuilder) {
    #[cfg(feature = "phobos")]
    crate::sim::shield::register_external_modules(catalog);
    #[cfg(not(feature = "phobos"))]
    catalog.declare_external_sdk("shield", |_| false, no_sdk_claims);
}

/// A pack whose implementation is compiled out still registers its row, and a row
/// without claims registers an empty one.
#[cfg(not(feature = "phobos"))]
fn no_sdk_claims(_reg: &mut ModuleRegistrar<'_>) {}

fn build_catalog() -> ModuleCatalog {
    let mut builder = ModuleCatalogBuilder::new();
    let builtin = register_builtin(&mut builder);
    register_packs(&mut builder);
    debug_assert_eq!(builder.registry.len(), builder.modules.len());
    ModuleCatalog {
        registry: builder.registry,
        modules: builder.modules,
        builtin,
    }
}

fn register_builtin(b: &mut ModuleCatalogBuilder) -> BuiltinModules {
    use ModuleKind::Builtin;
    BuiltinModules {
        // The miner module's capability claim (ModuleTrail v2 §3 / M2): the
        // `MinerStore` answers `miner.status` through the SDK CallTable.
        miner: b.declare_builtin_sdk(
            "miner",
            |e| e.miner.is_some(),
            crate::sim::miner::store::register_miner_sdk,
        ),
        capture: b.declare("capture", Builtin, |e| e.capture_manager.is_some()),
        spawn: b.declare("spawn", Builtin, |e| e.spawn_manager.is_some()),
        cloak: b.declare("cloak", Builtin, |e| e.cloak.is_some()),
        slave: b.declare("slave", Builtin, |e| e.slave_manager.is_some()),
        bomb: b.declare("bomb", Builtin, |e| e.bomb.is_some()),
        voxel_recoil: b.declare("voxel_recoil", Builtin, |e| e.voxel_recoil.is_some()),
        infantry: b.declare("infantry", Builtin, |e| e.infantry.is_some()),
        building: b.declare("building", Builtin, |e| e.building.building_body.is_some()),
        building_art: b.declare("building_art", Builtin, |e| e.building_art.is_stored()),
        damage_fires: b.declare("damage_fires", Builtin, |e| e.damage_fires.is_stored()),
        animation: b.declare("animation", Builtin, |e| e.animation.is_some()),
        invulnerability: b.declare("invulnerability", Builtin, |e| e.invulnerability.is_some()),
        rocking: b.declare("rocking", Builtin, |e| e.rocking.is_some()),
        locomotor: b.declare("locomotor", Builtin, |e| e.locomotor.is_some()),
        low_bridge_tube: b.declare("low_bridge_tube", Builtin, |e| {
            e.low_bridge_tube_state.is_some()
        }),
        ares_super: b.declare("ares_super", Builtin, |e| e.ares_super_weapon.is_some()),
        disguise: b.declare("disguise", Builtin, |e| e.seldom.disguise.is_some()),
        ammo: b.declare("ammo", Builtin, |e| e.seldom.ammo.is_some()),
        behind_anim: b.declare("behind_anim", Builtin, |e| e.behind_anim.is_some()),
    }
}

static CATALOG: LazyLock<ModuleCatalog> = LazyLock::new(build_catalog);

/// Catalog for this binary (builtin rows + every linked pack's rows).
pub fn table() -> &'static ModuleCatalog {
    &CATALOG
}

/// Derive [`ModuleBits`] from embedded `Option`/`Sparse` occupancy.
pub fn sync_bits(entity: &GameEntity) -> ModuleBits {
    let catalog = table();
    let mut bits = ModuleBits::empty();
    for module in catalog.iter() {
        bits.set(module.index, (module.attached)(entity));
    }
    bits
}
