//! Module catalog: builtin table + the packs that self-declare.
//!
//! - [declare_builtin] owns the engine's dual-track probes.
//! - [register_packs] is the one place that names the linked packs; each pack
//!   declares its own module names, probes and SDK claims. Every pack registers in
//!   every build: a pack contributes a *live* module only when the game's data
//!   installs one, never because a build feature exists.
//! - Identity is the §2.5.5 contract: a builtin module's index is its
//!   [BuiltinModule] discriminant, and an external module's index is
//!   BUILTIN_MODULE_COUNT + rank over canonically ordered entry names.
//!   Declaration order therefore never decides a bit, which keeps the same module
//!   set at the same indices across machines.
//! - [ModuleCatalogBuilder::finish] validates the whole set and returns every
//!   refusal at once; nothing in this path asserts or panics on bad declarations.
//!
//! Lifecycle claims (construction / update) go through the SDK registrar
//! (sim::mod_api, ModuleTrail-proposal v2): a module's sdk_register announces hooks
//! and named capabilities, and the engine drives them from the merged SDK tables.
//! The catalog row keeps only the probe + the fixed registration entry.

use std::sync::LazyLock;

use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::sim::entity_layout::{
    BUILTIN_MODULE_COUNT, BuiltinModule, ModuleBits, ModuleIndex, ModuleMeta, ModuleRegistry,
};
use crate::sim::mod_api::ModuleRegistrar;

use super::GameEntity;

type AttachedFn = fn(&GameEntity) -> bool;

/// The one SDK registration entry per module (proposal §2): modules call
/// reg.lifecycle / reg.provide inside it. Builtin modules (like miner) and
/// feature packs both pass through this door.
pub(crate) type SdkRegisterFn = fn(&mut ModuleRegistrar<'_>);

/// One catalog row (builtin or external).
#[derive(Clone, Copy)]
pub(crate) struct CatalogModule {
    pub(crate) name: &'static str,
    pub(crate) index: ModuleIndex,
    pub(crate) attached: AttachedFn,
    /// Builtin/external split: the update chain walks builtin rows first and
    /// then emits the external packs under their anchors.
    pub(crate) kind: ModuleKind,
    /// The fixed SDK registration entry (ModuleTrail v2): the module's
    /// lifecycle / capability claims. None until the module's owner migrates it
    /// off the direct on_construct field.
    pub(crate) sdk_register: Option<SdkRegisterFn>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModuleKind {
    Builtin,
    External,
}

/// One declaration, before indices are assigned.
#[derive(Clone, Copy)]
struct Decl {
    name: &'static str,
    attached: AttachedFn,
    sdk_register: Option<SdkRegisterFn>,
}

/// Named handles for builtin modules. Every handle reads its index from
/// [BuiltinModule]; the struct stays a readable name table, not the numbering.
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

fn builtin_handles() -> BuiltinModules {
    use BuiltinModule as B;
    BuiltinModules {
        miner: B::Miner.index(),
        capture: B::Capture.index(),
        spawn: B::Spawn.index(),
        cloak: B::Cloak.index(),
        slave: B::Slave.index(),
        bomb: B::Bomb.index(),
        voxel_recoil: B::VoxelRecoil.index(),
        infantry: B::Infantry.index(),
        building: B::Building.index(),
        building_art: B::BuildingArt.index(),
        damage_fires: B::DamageFires.index(),
        animation: B::Animation.index(),
        invulnerability: B::Invulnerability.index(),
        rocking: B::Rocking.index(),
        locomotor: B::Locomotor.index(),
        low_bridge_tube: B::LowBridgeTube.index(),
        ares_super: B::AresSuper.index(),
        disguise: B::Disguise.index(),
        ammo: B::Ammo.index(),
        behind_anim: B::BehindAnim.index(),
    }
}

/// One refused declaration, named so a start-up message can point at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    /// A builtin row sits where the enum expects another module.
    BuiltinOrder {
        position: usize,
        expected: &'static str,
        found: &'static str,
    },
    /// The builtin list is missing a row (or carries an extra one).
    BuiltinCount { expected: usize, declared: usize },
    /// The same module name is declared twice (builtin or external).
    DuplicateName { name: &'static str },
    /// More modules than the 64-bit enable bitmap can hold.
    TooManyModules { count: usize },
    /// A declaration names a pack this build never linked.
    UnknownPack { entry: &'static str },
    /// The same pack is declared twice for one match.
    DuplicatePack { entry: &'static str },
    /// A rules section declared a pack this build never linked.
    UnknownDeclaredPack { section: String, entry: String },
    /// The rules layer refused a declaration while reading it.
    RejectedDeclaration { reason: String },
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BuiltinOrder {
                position,
                expected,
                found,
            } => write!(
                f,
                "builtin module #{position} is '{found}', but BuiltinModule expects '{expected}' \
                 (the enum is append-only; a new module takes the next value)"
            ),
            Self::BuiltinCount { expected, declared } => write!(
                f,
                "the builtin catalog declares {declared} modules, BuiltinModule lists {expected}"
            ),
            Self::DuplicateName { name } => {
                write!(f, "module '{name}' is declared more than once")
            }
            Self::TooManyModules { count } => write!(
                f,
                "{count} modules declared; ModuleBits holds at most 64 bits"
            ),
            Self::UnknownPack { entry } => write!(
                f,
                "pack '{entry}' is declared but this build never linked it                  (only compiled-in packs exist; nothing is loaded at run time)"
            ),
            Self::DuplicatePack { entry } => {
                write!(f, "pack '{entry}' is declared more than once")
            }
            Self::UnknownDeclaredPack { section, entry } => write!(
                f,
                "section [{section}] declares pack '{entry}', but this build never linked it \
                 (only compiled-in packs exist; nothing is loaded at run time)"
            ),
            Self::RejectedDeclaration { reason } => f.write_str(reason),
        }
    }
}

impl std::error::Error for CatalogError {}

/// Every refusal from one catalog build, listed together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogErrors {
    errors: Vec<CatalogError>,
}

impl CatalogErrors {
    /// Build one refusal report from already-classified errors.
    pub(crate) fn new(errors: Vec<CatalogError>) -> Self {
        Self { errors }
    }

    pub fn errors(&self) -> &[CatalogError] {
        &self.errors
    }

    pub fn len(&self) -> usize {
        self.errors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }
}

impl std::fmt::Display for CatalogErrors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} module catalog error(s):", self.errors.len())?;
        for error in &self.errors {
            write!(f, "\n  - {error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for CatalogErrors {}

/// Declaration-only builder: no index is assigned until [Self::finish].
pub struct ModuleCatalogBuilder {
    builtin: Vec<Decl>,
    external: Vec<Decl>,
}

impl ModuleCatalogBuilder {
    fn new() -> Self {
        Self {
            builtin: Vec::new(),
            external: Vec::new(),
        }
    }

    /// Declare a module. External declarations are numbered after the builtin set
    /// in canonical name order, so this call does not hand back a usable index.
    pub fn declare(&mut self, name: &'static str, kind: ModuleKind, attached: AttachedFn) {
        self.push(
            Decl {
                name,
                attached,
                sdk_register: None,
            },
            kind,
        );
    }

    /// Convenience for feature entries.
    pub fn declare_external(&mut self, name: &'static str, attached: AttachedFn) {
        self.declare(name, ModuleKind::External, attached);
    }

    /// Declare an external module whose SDK registration announces a
    /// construction hook (ModuleTrail v2 M0). The hook runs after every native
    /// phase, in table order, driven by the merged SDK lifecycle table.
    pub fn declare_external_sdk(
        &mut self,
        name: &'static str,
        attached: AttachedFn,
        sdk_register: SdkRegisterFn,
    ) {
        self.push(
            Decl {
                name,
                attached,
                sdk_register: Some(sdk_register),
            },
            ModuleKind::External,
        );
    }

    /// Declare a builtin module whose SDK registration announces a named
    /// capability (ModuleTrail v2 M2). Builtin lifecycle claims (construction
    /// phases) stay native phase entries; only the registrar-visible surface goes
    /// here.
    pub fn declare_builtin_sdk(
        &mut self,
        name: &'static str,
        attached: AttachedFn,
        sdk_register: SdkRegisterFn,
    ) {
        self.push(
            Decl {
                name,
                attached,
                sdk_register: Some(sdk_register),
            },
            ModuleKind::Builtin,
        );
    }

    fn push(&mut self, decl: Decl, kind: ModuleKind) {
        match kind {
            ModuleKind::Builtin => self.builtin.push(decl),
            ModuleKind::External => self.external.push(decl),
        }
    }

    /// Assign every index and validate the set. Builtin indices come from
    /// [BuiltinModule]; external indices are BUILTIN_MODULE_COUNT + rank over
    /// name-sorted entries.
    fn finish(mut self) -> Result<ModuleCatalog, CatalogErrors> {
        let mut errors = Vec::new();
        if self.builtin.len() != BuiltinModule::ALL.len() {
            errors.push(CatalogError::BuiltinCount {
                expected: BuiltinModule::ALL.len(),
                declared: self.builtin.len(),
            });
        }
        for (position, decl) in self.builtin.iter().enumerate() {
            let Some(expected) = BuiltinModule::ALL.get(position) else {
                break;
            };
            if decl.name != expected.name() {
                errors.push(CatalogError::BuiltinOrder {
                    position,
                    expected: expected.name(),
                    found: decl.name,
                });
            }
        }

        self.external
            .sort_by(|left, right| canonical_name_order(left.name, right.name));
        let mut seen: Vec<&'static str> = BuiltinModule::ALL
            .iter()
            .map(|module| module.name())
            .collect();
        for decl in &self.external {
            if seen.contains(&decl.name) {
                errors.push(CatalogError::DuplicateName { name: decl.name });
            }
            seen.push(decl.name);
        }

        let total = self.builtin.len() + self.external.len();
        if total > 64 {
            errors.push(CatalogError::TooManyModules { count: total });
        }
        if !errors.is_empty() {
            return Err(CatalogErrors { errors });
        }

        let mut modules = Vec::with_capacity(total);
        let mut metas = Vec::with_capacity(total);
        for (position, decl) in self.builtin.iter().enumerate() {
            let index = BuiltinModule::ALL[position].index();
            metas.push(ModuleMeta {
                name: decl.name,
                index,
            });
            modules.push(CatalogModule {
                name: decl.name,
                index,
                attached: decl.attached,
                kind: ModuleKind::Builtin,
                sdk_register: decl.sdk_register,
            });
        }
        for (rank, decl) in self.external.iter().enumerate() {
            let index = ModuleIndex::from_u8(BUILTIN_MODULE_COUNT + rank as u8);
            metas.push(ModuleMeta {
                name: decl.name,
                index,
            });
            modules.push(CatalogModule {
                name: decl.name,
                index,
                attached: decl.attached,
                kind: ModuleKind::External,
                sdk_register: decl.sdk_register,
            });
        }

        Ok(ModuleCatalog {
            registry: ModuleRegistry::from_rows(metas),
            modules,
            builtin: builtin_handles(),
        })
    }
}

/// Finished catalog: builtin rows, then the packs' rows in canonical order.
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

    pub fn get(&self, index: ModuleIndex) -> Option<&CatalogModule> {
        self.modules.get(index.get() as usize)
    }

    pub fn len(&self) -> usize {
        self.modules.len()
    }

    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }

    pub fn builtin_count(&self) -> u8 {
        BUILTIN_MODULE_COUNT
    }

    pub fn by_name(&self, name: &str) -> Option<&CatalogModule> {
        self.modules.iter().find(|m| m.name == name)
    }
}

/// One pack compiled into this build: the entry a declaration names, and the
/// function that declares its module rows.
pub(crate) struct ExternalPack {
    pub entry: &'static str,
    pub register: fn(&mut ModuleCatalogBuilder),
}

/// Every pack linked into this binary. A match's table lists exactly the entries
/// it declares (§2.5.5); this is the closed set such a declaration resolves in,
/// and nothing is loaded at run time.
pub(crate) const EXTERNAL_PACKS: &[ExternalPack] = &[
    ExternalPack {
        entry: "ares",
        register: crate::sim::ares_construction::register_external_modules,
    },
    ExternalPack {
        entry: "phobos_attach_effect",
        register: crate::sim::attach_effect::register_external_modules,
    },
    ExternalPack {
        entry: "shield",
        register: declare_shield,
    },
];

/// Resolve one declaration to its registrar.
fn pack_register(entry: &str) -> Option<fn(&mut ModuleCatalogBuilder)> {
    EXTERNAL_PACKS
        .iter()
        .find(|pack| pack.entry == entry)
        .map(|pack| pack.register)
}

/// The shield pack. Its state (Seldom.shield, the Shield.* readers, the warhead
/// fields) compiles only with phobos, so a build without it declares the row with
/// a probe that never fires and no SDK claims. The module keeps its index on
/// every target, which is what a save's part bits refer to, and the game's data —
/// not the build — decides whether the capability does anything.
fn declare_shield(catalog: &mut ModuleCatalogBuilder) {
    #[cfg(feature = "phobos")]
    crate::sim::shield::register_external_modules(catalog);
    // A build without the shield state still claims the same lifecycle rows, so
    // the §2.4.1d hash and the save manifest name one module set either way. The
    // state's fields are compile-time, so a cross-build save is refused by the
    // snapshot layout, not by a claim count that says nothing to the player.
    #[cfg(not(feature = "phobos"))]
    catalog.declare_external_sdk(
        "shield",
        |_| false,
        |reg| {
            reg.lifecycle(crate::sim::mod_api::LifecycleCaps::construction(|_| {}));
        },
    );
}

/// Case-folded ascending order (§2.5.4): external ranks and equal-priority
/// anchors ignore ASCII case, with the byte order as the stable tie-break.
pub(crate) fn canonical_name_order(left: &str, right: &str) -> std::cmp::Ordering {
    left.to_ascii_lowercase()
        .cmp(&right.to_ascii_lowercase())
        .then_with(|| left.cmp(right))
}

/// The pack entries this build declares when no data narrows the set: every
/// linked pack, in [EXTERNAL_PACKS] order.
pub(crate) fn default_external_declarations() -> Vec<&'static str> {
    EXTERNAL_PACKS.iter().map(|pack| pack.entry).collect()
}

/// Build one match's catalog from the pack entries it declares. Unknown or
/// repeated entries are refused by name, together with every catalog refusal, so
/// a start-up message can list them all at once.
pub(crate) fn build_catalog_with(
    externals: &[&'static str],
) -> Result<ModuleCatalog, CatalogErrors> {
    let mut errors = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut builder = ModuleCatalogBuilder::new();
    for &entry in externals {
        if !seen.insert(entry) {
            errors.push(CatalogError::DuplicatePack { entry });
            continue;
        }
        match pack_register(entry) {
            Some(register) => register(&mut builder),
            None => errors.push(CatalogError::UnknownPack { entry }),
        }
    }
    declare_builtin(&mut builder);
    let built = builder.finish();
    if errors.is_empty() {
        return built;
    }
    if let Err(catalog_errors) = built {
        errors.extend_from_slice(catalog_errors.errors());
    }
    Err(CatalogErrors::new(errors))
}

fn build_catalog() -> Result<ModuleCatalog, CatalogErrors> {
    build_catalog_with(&default_external_declarations())
}

/// Build one match's catalog from the external modules its rules declare
/// (§2.5.4): a rules file with no declaring section keeps every linked pack, and
/// a file with declarations replaces the external set with exactly those packs.
///
/// A declared entry this build never linked, and a declaration the rules layer
/// itself refused, are reported by section and entry; numbering stays with
/// [ModuleCatalogBuilder::finish] (external = `BUILTIN_COUNT + canonical rank`).
pub(crate) fn catalog_for_rules(
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<ModuleCatalog, CatalogErrors> {
    catalog_for_declarations(rules.external_modules())
}

/// The catalog one declaration set selects: the same refusals as
/// [catalog_for_rules], for a caller that read the declarations itself (the
/// rules agreement reads the selected rules root, not a loaded [crate::rules::ruleset::RuleSet]).
pub(crate) fn catalog_for_declarations(
    declared: &crate::rules::external_module::ExternalModuleCatalog,
) -> Result<ModuleCatalog, CatalogErrors> {
    let mut errors: Vec<CatalogError> = declared
        .rejected()
        .iter()
        .map(|reason| CatalogError::RejectedDeclaration {
            reason: reason.clone(),
        })
        .collect();
    if declared.is_empty() && errors.is_empty() {
        return build_catalog_with(&default_external_declarations());
    }
    let mut entries: Vec<&'static str> = Vec::new();
    for decl in declared.decls() {
        match EXTERNAL_PACKS
            .iter()
            .find(|pack| pack.entry.eq_ignore_ascii_case(&decl.entry))
        {
            Some(pack) => entries.push(pack.entry),
            None => errors.push(CatalogError::UnknownDeclaredPack {
                section: decl.section.clone(),
                entry: decl.entry.clone(),
            }),
        }
    }
    match build_catalog_with(&entries) {
        Ok(catalog) if errors.is_empty() => Ok(catalog),
        Ok(_) => Err(CatalogErrors::new(errors)),
        Err(catalog_errors) => {
            errors.extend_from_slice(catalog_errors.errors());
            Err(CatalogErrors::new(errors))
        }
    }
}

/// The external modules one match's rules declare, in update-chain order, for
/// the multiplayer rules agreement (§2.5.4): each pack's canonical entry and the
/// stage it follows. Empty when the rules declare none, so a stock game's
/// agreement keeps the form it had before modules entered it.
pub fn declared_module_chain(
    declared: &crate::rules::external_module::ExternalModuleCatalog,
) -> Result<Vec<(String, Option<String>)>, String> {
    crate::sim::module_assembly::declared_chain(declared)
        .map(|rows| rows.into_iter().map(|row| (row.entry, row.after)).collect())
        .map_err(|errors| errors.to_string())
}

/// Declare one builtin row per [BuiltinModule], in enum order. The enum is the
/// single source of both names and numbers (§2.5.5): adding a module means adding
/// a variant and its probe here, and the exhaustive match refuses to compile
/// until it gets one.
fn declare_builtin(b: &mut ModuleCatalogBuilder) {
    for module in BuiltinModule::ALL {
        let attached = builtin_probe(module);
        if module == BuiltinModule::Miner {
            // The miner module's capability claim (ModuleTrail v2 §3 / M2): the
            // module answers miner.status over its table row through the SDK
            // CallTable.
            b.declare_builtin_sdk(
                module.name(),
                attached,
                crate::sim::miner::store::register_miner_sdk,
            );
        } else {
            b.declare(module.name(), ModuleKind::Builtin, attached);
        }
    }
}

/// The interim install probe for one builtin module.
///
/// §2.5.5 wants this to read the type's declaration; the embedded Option/Sparse
/// occupancy is what exists today, so a probe answers "installed" for most
/// variants and "field present" for the container-style ones (`disguise`), see
/// [sync_bits]. Keeping one probe per variant keeps the two roles visibly apart.
fn builtin_probe(module: BuiltinModule) -> AttachedFn {
    match module {
        BuiltinModule::Miner => |e| e.modules.contains(BuiltinModule::Miner.index()),
        BuiltinModule::Capture => |e| e.modules.contains(BuiltinModule::Capture.index()),
        BuiltinModule::Spawn => |e| e.modules.contains(BuiltinModule::Spawn.index()),
        BuiltinModule::Cloak => |e| e.modules.contains(BuiltinModule::Cloak.index()),
        BuiltinModule::Slave => |e| e.modules.contains(BuiltinModule::Slave.index()),
        BuiltinModule::Bomb => |e| e.modules.contains(BuiltinModule::Bomb.index()),
        BuiltinModule::VoxelRecoil => |e| e.modules.contains(BuiltinModule::VoxelRecoil.index()),
        BuiltinModule::Infantry => |e| e.infantry.is_some(),
        BuiltinModule::Building => |e| e.building.building_body.is_some(),
        BuiltinModule::BuildingArt => |e| e.building_art.is_stored(),
        BuiltinModule::DamageFires => |e| e.modules.contains(BuiltinModule::DamageFires.index()),
        BuiltinModule::Animation => |e| e.animation.is_some(),
        BuiltinModule::Invulnerability => {
            |e| e.modules.contains(BuiltinModule::Invulnerability.index())
        }
        BuiltinModule::Rocking => |e| e.modules.contains(BuiltinModule::Rocking.index()),
        BuiltinModule::Locomotor => |e| e.locomotor.is_some(),
        BuiltinModule::LowBridgeTube => {
            |e| e.modules.contains(BuiltinModule::LowBridgeTube.index())
        }
        BuiltinModule::AresSuper => |e| e.modules.contains(BuiltinModule::AresSuper.index()),
        BuiltinModule::Disguise => |e| e.modules.contains(BuiltinModule::Disguise.index()),
        BuiltinModule::Ammo => |e| e.seldom.ammo.is_some(),
        BuiltinModule::BehindAnim => |e| e.modules.contains(BuiltinModule::BehindAnim.index()),
    }
}

static CATALOG: LazyLock<ModuleCatalog> = LazyLock::new(|| {
    build_catalog().unwrap_or_else(|errors| panic!("module catalog refused: {errors}"))
});

/// Catalog for this binary (builtin rows + every linked pack's rows).
pub fn table() -> &'static ModuleCatalog {
    &CATALOG
}

/// Derive [ModuleBits] from embedded Option/Sparse occupancy.
///
/// This probe answers "the entity carries the module's state right now" for
/// most variants, but not all. A container field the techno constructor fills
/// in for every type makes it answer "field present": `disguise` is
/// `Some(DisguiseRuntime)` from construction (`src/sim/game_entity.rs:1961`),
/// so "installed implies its bit" is not a property of this probe and cannot
/// be asserted generically.
///
/// §2.5.5 wants a bit to mean *declared for this object's type*;
/// [declared_bits] is what the engine stamps, and it overrides the modules
/// whose type gate is ported here. Every other module still reads this probe,
/// so its bit means "installed at the last stamp". Rows installed after the
/// stamp name their own bit through `GameEntity::note_module`: cloak
/// (`install_cloak`, `install_cloak_if_absent`), invulnerability, Ares
/// superweapons and behind anims (E27), and the foot tube row (E28). The
/// behind anim now reports its bit from the module table's owner
/// (`ObjectSubstrate::install_behind_anim`, E30), so this arm reads the bit
/// instead of a field. The rows whose installer still does not name the bit are
/// the remaining stamping-time gap in §2.5.5: damage fires, animation and
/// building art. Recorded in Plan
/// §2.5.4's residual list, not a property of this probe.
pub(crate) fn sync_bits(entity: &GameEntity, catalog: &ModuleCatalog) -> ModuleBits {
    let mut bits = ModuleBits::empty();
    for module in catalog.iter() {
        bits.set(module.index, (module.attached)(entity));
    }
    bits
}

/// The bits this entity's type declares (§2.5.5).
///
/// `object` is the type the entity carries now: construction passes it and a type
/// conversion passes the destination, because that is when the declared set
/// changes. A bit set here may have no store row (declared, not installed); a
/// store row without its bit is refused by [debug_check_module_rows].
///
/// Ported type gates: `miner`, `locomotor`, `infantry`, `building`, `ammo`,
/// `spawn`, `slave` and `bomb` ([type_declared]).
/// The remaining ten still take their bit from the install probe above until each
/// one's type gate is ported; that gap is recorded in Plan §2.5.5.
pub(crate) fn declared_bits(
    object: Option<&ObjectType>,
    entity: &GameEntity,
    catalog: &ModuleCatalog,
) -> ModuleBits {
    let mut bits = sync_bits(entity, catalog);
    let Some(object) = object else {
        return bits;
    };
    let category = entity.category();
    for module in BuiltinModule::ALL {
        if let Some(declared) = type_declared(module, category, object) {
            bits.set(module.index(), declared);
        }
    }
    bits
}

/// What this object's type declares for one module (§2.5.5), or `None` while the
/// module's gate is not ported and its bit still means "installed".
///
/// Each arm reads a fact about the type, so the answer is the same on every
/// machine and survives a save: a declared module may have no state row yet
/// (bit 1, row 0 is legal), and only a row without its bit is a defect.
pub(crate) fn type_declared(
    module: BuiltinModule,
    category: EntityCategory,
    object: &ObjectType,
) -> Option<bool> {
    match module {
        // `Harvester=yes` or `Enslaves=` (`miner` install phase).
        BuiltinModule::Miner => Some(crate::sim::miner::miner_kind_for_object(object).is_some()),
        // The locomotor install gate (`locomotor` phase).
        BuiltinModule::Locomotor => Some(object.declares_locomotor(category)),
        // Foot constructors own the runtime (`infantry` installs).
        BuiltinModule::Infantry => Some(category == EntityCategory::Infantry),
        // BuildingClass's body is a Structure's (`structure_constructor_facts`).
        BuiltinModule::Building => Some(category == EntityCategory::Structure),
        // InitialAmmo/Ammo for the four techno categories (`ammo` phase).
        BuiltinModule::Ammo => Some(matches!(
            category,
            EntityCategory::Unit
                | EntityCategory::Infantry
                | EntityCategory::Aircraft
                | EntityCategory::Structure
        )),
        // RecoilConfig's own gate (`gunner_and_recoil` phase).
        BuiltinModule::VoxelRecoil => Some(object.recoil.enabled()),
        // Disguise keeps the install probe: the runtime row is created by the
        // first disguise write (`ObjectSubstrate::disguise_mut`) and grants
        // arrive per entity (CanDisguise, DisguiseWhenStill, spy
        // infiltration), so its bit means "installed" for this module.
        BuiltinModule::Disguise => None,
        // The spawn descriptor: `Spawns=` resolving to an aircraft and
        // `SpawnsNumber>0` (SpawnManagerClass ctor 0x006B6C90).
        BuiltinModule::Spawn => Some(object.spawns.is_some() && object.spawns_number > 0),
        // `SlaveManagerClass` on an `Enslaves=` master (`TechnoClass+0x2D8`).
        BuiltinModule::Slave => Some(object.enslaves.is_some()),
        // `BombListClass::Attach @ 0x00438E70` stores the bomb on the carrier's
        // `ObjectClass+0x38` for any Techno; alliance, `Bombable=` and health are not
        // tested, so every techno category can host one.
        BuiltinModule::Bomb => Some(matches!(
            category,
            EntityCategory::Unit
                | EntityCategory::Infantry
                | EntityCategory::Aircraft
                | EntityCategory::Structure
        )),
        // `TechnoClass::Init_Managers @ 0x006F3F40` (0x006F4090..0x006F40F2) makes a
        // manager whose `GetWeapon(0)` warhead is MindControl; that reads the rules,
        // which this gate does not have, so Capture keeps its install probe.
        //
        // Cloak keeps the probe for a different reason: a type's `Cloakable=` is
        // only the constructor seed (`UnitClass`/`InfantryClass` copy it into
        // `Techno+0x3D2`), while the install path also grants the ability per
        // entity — a rank weapon with `Ability=Cloak` (`has_weapon_ability`), a
        // crate's `StealthAbility`, and an Ares attached effect
        // (`GameEntity::cloak_ability_active`). Those installs record their own
        // bit (`GameEntity::install_cloak`), so a type-only gate here would clear
        // the bit under a live cloak row, which §2.5.5 forbids (bit 0, row 1);
        // the installed probe stays the accurate answer.
        BuiltinModule::Capture
        | BuiltinModule::Cloak
        | BuiltinModule::BuildingArt
        | BuiltinModule::DamageFires
        | BuiltinModule::Animation
        | BuiltinModule::Invulnerability
        | BuiltinModule::Rocking
        | BuiltinModule::LowBridgeTube
        | BuiltinModule::AresSuper
        | BuiltinModule::BehindAnim => None,
    }
}

/// §2.5.5 gate: a module row must belong to an entity that carries its bit.
///
/// Bit = declared; row = installed now. Declared but not installed (bit 1, row 0)
/// is legal; installed without a declaration (bit 0, row 1) means something grew
/// a module outside the declaration path, and a row whose entity is gone means a
/// release skipped its store.
///
/// Coverage is partial by design of what exists today: this function walks the
/// module table's rows and the bits. It does not close the
/// row-without-bit direction for the modules whose rows are created after the
/// stamp without recording it — animation and building art; those are the
/// stamping-time gap Plan §2.5.4 records, not something this gate can see. Cloak, invulnerability,
/// Ares superweapons, behind anims, the foot tube row, damage fires, rocking,
/// the voxel recoil row and the bomb are covered: their installers record the
/// bit through `GameEntity::note_module`.
///
/// Debug-only. `sync_module_bits` checks the other direction (a stamped bit
/// must name a row of this match's table); this runs once after the frame's
/// last store write. Cost is one hash lookup per row that exists.
///
/// Every module whose payload moved to the module table (§2.5.1) is checked
/// here too: a row must belong to a live entity that carries its bit. Today
/// that is `behind_anim` (E30), `ares_super` (E31), `voxel_recoil` (E32),
/// `damage_fires` (E34), `low_bridge_tube` (E35), `rocking` (E36),
/// `invulnerability` (E37), `bomb` (E38), `capture_manager` (E39),
/// `slave_manager` (E40), `cloak` (E41), `spawn_manager` (E42), `disguise` (E43)
/// and `miner` (E44); the check grows with each moved module.
#[cfg(debug_assertions)]
pub(crate) fn debug_check_module_rows(
    entities: &crate::sim::entity_store::EntityStore,
    module_rows: &crate::sim::module_rows::ModuleRows,
    catalog: &ModuleCatalog,
) {
    for entity in entities.values() {
        let mut hosted = entity.modules;
        hosted.mask_to_registry(catalog.registry());
        assert_eq!(
            hosted,
            entity.modules,
            "entity {} carries a module bit this match does not host (§2.5.5: a bit names a table row)",
            entity.stable_id()
        );
    }
    // §2.5.1: the dense side table is the bitmap's index, so it must answer
    // exactly the bits the entities carry — no missing member, no stale one.
    for entity in entities.values() {
        let id = entity.stable_id();
        assert_eq!(
            module_rows.members.mask(id),
            entity.modules.bits(),
            "entity {id} carries module bits its member table does not index (§2.5.1: the bitmap and the table answer the same set)"
        );
    }
    for meta in catalog.registry().as_slice() {
        for &id in module_rows.members.ids(meta.index) {
            let entity = entities.get(id).unwrap_or_else(|| {
                panic!(
                    "member {id} of module {} outlives its entity (§2.5.1: a member names a live entity)",
                    meta.name
                )
            });
            assert!(
                entity.modules.contains(meta.index),
                "entity {id} is a member of module {} without carrying its bit (§2.5.1)",
                meta.name
            );
        }
    }
    let miner = BuiltinModule::Miner.index();
    for id in module_rows.miner.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!("miner row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)")
        });
        assert!(
            entity.modules.contains(miner),
            "entity {id} carries a miner row but no miner module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let behind_anim = BuiltinModule::BehindAnim.index();
    for id in module_rows.behind_anim.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!(
                "behind anim row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)"
            )
        });
        assert!(
            entity.modules.contains(behind_anim),
            "entity {id} carries a behind anim row but no behind anim module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let ares_super = BuiltinModule::AresSuper.index();
    for id in module_rows.ares_super.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!(
                "attached super row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)"
            )
        });
        assert!(
            entity.modules.contains(ares_super),
            "entity {id} carries an attached super row but no Ares super module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let damage_fires = BuiltinModule::DamageFires.index();
    for id in module_rows.damage_fires.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!(
                "damage-fire row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)"
            )
        });
        assert!(
            entity.modules.contains(damage_fires),
            "entity {id} carries a damage-fire row but no damage-fire module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let tube = BuiltinModule::LowBridgeTube.index();
    for id in module_rows.low_bridge_tube.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!(
                "foot tube row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)"
            )
        });
        assert!(
            entity.modules.contains(tube),
            "entity {id} carries a foot tube row but no foot tube module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let bomb = BuiltinModule::Bomb.index();
    for id in module_rows.bomb.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!("bomb row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)")
        });
        assert!(
            entity.modules.contains(bomb),
            "entity {id} carries a bomb row but no bomb module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let capture = BuiltinModule::Capture.index();
    for id in module_rows.capture_manager.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!(
                "capture manager row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)"
            )
        });
        assert!(
            entity.modules.contains(capture),
            "entity {id} carries a capture manager row but no capture module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let slave = BuiltinModule::Slave.index();
    for id in module_rows.slave_manager.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!(
                "slave manager row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)"
            )
        });
        assert!(
            entity.modules.contains(slave),
            "entity {id} carries a slave manager row but no slave module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let cloak = BuiltinModule::Cloak.index();
    for id in module_rows.cloak.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!(
                "cloak row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)"
            )
        });
        assert!(
            entity.modules.contains(cloak),
            "entity {id} carries a cloak row but no cloak module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let disguise = BuiltinModule::Disguise.index();
    for id in module_rows.disguise.ids() {
        let entity = entities.get(id).unwrap_or_else(|| panic!("disguise row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)"));
        assert!(
            entity.modules.contains(disguise),
            "entity {id} carries a disguise row but no disguise module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let spawn = BuiltinModule::Spawn.index();
    for id in module_rows.spawn_manager.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!(
                "spawn manager row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)"
            )
        });
        assert!(
            entity.modules.contains(spawn),
            "entity {id} carries a spawn manager row but no spawn module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let recoil = BuiltinModule::VoxelRecoil.index();
    for id in module_rows.voxel_recoil.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!(
                "recoil row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)"
            )
        });
        assert!(
            entity.modules.contains(recoil),
            "entity {id} carries a recoil row but no recoil module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let invulnerability = BuiltinModule::Invulnerability.index();
    for id in module_rows.invulnerability.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!(
                "curtain row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)"
            )
        });
        assert!(
            entity.modules.contains(invulnerability),
            "entity {id} carries a curtain row but no invulnerability module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
    let rocking = BuiltinModule::Rocking.index();
    for id in module_rows.rocking.ids() {
        let entity = entities.get(id).unwrap_or_else(|| {
            panic!(
                "rocking row for entity {id} outlives its entity (§2.5.5: a row belongs to a live entity)"
            )
        });
        assert!(
            entity.modules.contains(rocking),
            "entity {id} carries a rocking row but no rocking module bit (§2.5.5: bit 0, row 1 is forbidden)"
        );
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "external_modules_tests.rs"]
mod tests;
