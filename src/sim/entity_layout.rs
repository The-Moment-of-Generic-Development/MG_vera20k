//! Module identity and enable bits for the `refactor` branch.
//! See `docs/zh-CN/Plan.md` §2.5.5.
//!
//! Identity contract:
//! - A builtin module's index is its [`BuiltinModule`] discriminant. The enum is
//!   `#[repr(u8)]` with explicit values and is **append-only**: inserting a variant
//!   renumbers every later module, reusing a value renames an existing module in
//!   saves written by the old build.
//! - An external module's index is `BUILTIN_MODULE_COUNT + rank`, where `rank`
//!   orders the declared entry names canonically (by name, not by link or INI
//!   order), so the same module set numbers the same on every machine.
//! - [`ModuleBits`] speaks in [`ModuleIndex`]: bit `n` is index `n`, and the
//!   registry row carrying that index names the module the bit refers to.

/// A builtin module: the engine's own modules, identified by a fixed value.
///
/// Append-only and never reused — see §2.5.5. A new module takes the next free
/// value; its row joins [`BuiltinModules`](crate::sim::external_modules::BuiltinModules)
/// at the same position.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BuiltinModule {
    Miner = 0,
    Capture = 1,
    Spawn = 2,
    Cloak = 3,
    Slave = 4,
    Bomb = 5,
    VoxelRecoil = 6,
    Infantry = 7,
    Building = 8,
    BuildingArt = 9,
    DamageFires = 10,
    Animation = 11,
    Invulnerability = 12,
    Rocking = 13,
    Locomotor = 14,
    LowBridgeTube = 15,
    AresSuper = 16,
    Disguise = 17,
    Ammo = 18,
    BehindAnim = 19,
}

impl BuiltinModule {
    /// Every builtin module, in index order.
    pub const ALL: [Self; 20] = [
        Self::Miner,
        Self::Capture,
        Self::Spawn,
        Self::Cloak,
        Self::Slave,
        Self::Bomb,
        Self::VoxelRecoil,
        Self::Infantry,
        Self::Building,
        Self::BuildingArt,
        Self::DamageFires,
        Self::Animation,
        Self::Invulnerability,
        Self::Rocking,
        Self::Locomotor,
        Self::LowBridgeTube,
        Self::AresSuper,
        Self::Disguise,
        Self::Ammo,
        Self::BehindAnim,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Miner => "miner",
            Self::Capture => "capture",
            Self::Spawn => "spawn",
            Self::Cloak => "cloak",
            Self::Slave => "slave",
            Self::Bomb => "bomb",
            Self::VoxelRecoil => "voxel_recoil",
            Self::Infantry => "infantry",
            Self::Building => "building",
            Self::BuildingArt => "building_art",
            Self::DamageFires => "damage_fires",
            Self::Animation => "animation",
            Self::Invulnerability => "invulnerability",
            Self::Rocking => "rocking",
            Self::Locomotor => "locomotor",
            Self::LowBridgeTube => "low_bridge_tube",
            Self::AresSuper => "ares_super",
            Self::Disguise => "disguise",
            Self::Ammo => "ammo",
            Self::BehindAnim => "behind_anim",
        }
    }

    pub const fn index(self) -> ModuleIndex {
        ModuleIndex::from_u8(self as u8)
    }
}

/// Number of builtin modules; external module indices start here.
pub const BUILTIN_MODULE_COUNT: u8 = BuiltinModule::ALL.len() as u8;

/// The builtin set must leave room in the bitmap; a 65th variant fails to build.
const _: () = assert!(BUILTIN_MODULE_COUNT as usize <= 64);

/// Bit index of one module in [`ModuleBits`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct ModuleIndex(u8);

impl ModuleIndex {
    pub const fn new(index: u8) -> Option<Self> {
        if (index as usize) >= 64 {
            None
        } else {
            Some(Self(index))
        }
    }

    /// Build from a bounded value; 64 or more would shift past the word.
    ///
    /// [BuiltinModule::index] uses the variant's own discriminant, and the
    /// catalog refuses a set wider than the bitmap before it numbers the
    /// external rows, so every caller is already bounded. The assert keeps a
    /// stray public caller from building a mask that shifts wrong in release.
    pub const fn from_u8(index: u8) -> Self {
        assert!(index < 64, "module index does not fit the bitmap");
        Self(index)
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    const fn mask(self) -> u64 {
        1u64 << self.0
    }
}

/// Name + index for one module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleMeta {
    pub name: &'static str,
    pub index: ModuleIndex,
}

/// Index-ordered module registry.
///
/// The catalog builder assigns every index before the registry is built (builtin
/// from [`BuiltinModule`], external from the canonical rank); a row's position is
/// its index. Registration order never decides identity.
#[derive(Debug, Clone)]
pub struct ModuleRegistry {
    entries: Vec<ModuleMeta>,
}

impl ModuleRegistry {
    /// Build from rows whose indices are already final and index-ordered.
    pub(crate) fn from_rows(entries: Vec<ModuleMeta>) -> Self {
        // [Self::get] addresses a row by its index, so the invariant is checked
        // in every build: a misordered registry must refuse to exist, not hand
        // back another module's name in release.
        assert!(
            entries
                .iter()
                .enumerate()
                .all(|(position, meta)| meta.index.get() as usize == position),
            "module rows must be index-ordered"
        );
        assert!(
            entries.iter().enumerate().all(|(position, meta)| entries
                .iter()
                .skip(position + 1)
                .all(|other| other.name != meta.name)),
            "module names must be unique"
        );
        Self { entries }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn as_slice(&self) -> &[ModuleMeta] {
        &self.entries
    }

    pub fn get(&self, index: ModuleIndex) -> Option<&ModuleMeta> {
        self.entries.get(index.get() as usize)
    }

    pub fn by_name(&self, name: &str) -> Option<ModuleIndex> {
        self.entries
            .iter()
            .find(|meta| meta.name == name)
            .map(|meta| meta.index)
    }
}

/// Declared/installed functional modules (bit `n` ⇒ index `n` present).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct ModuleBits {
    bits: u64,
}

impl ModuleBits {
    pub const fn empty() -> Self {
        Self { bits: 0 }
    }

    pub const fn from_raw(bits: u64) -> Self {
        Self { bits }
    }

    pub const fn bits(self) -> u64 {
        self.bits
    }

    pub const fn is_empty(self) -> bool {
        self.bits == 0
    }

    pub const fn contains(self, id: ModuleIndex) -> bool {
        self.bits & id.mask() != 0
    }

    pub fn insert(&mut self, id: ModuleIndex) {
        self.bits |= id.mask();
    }

    pub fn remove(&mut self, id: ModuleIndex) {
        self.bits &= !id.mask();
    }

    pub fn set(&mut self, id: ModuleIndex, on: bool) {
        if on {
            self.insert(id);
        } else {
            self.remove(id);
        }
    }

    pub fn clear(&mut self) {
        self.bits = 0;
    }

    pub fn union(&mut self, other: Self) {
        self.bits |= other.bits;
    }

    pub fn intersect(&mut self, other: Self) {
        self.bits &= other.bits;
    }

    pub fn difference(&mut self, other: Self) {
        self.bits &= !other.bits;
    }

    /// Keep only bits that correspond to currently registered modules.
    pub fn mask_to_registry(&mut self, registry: &ModuleRegistry) {
        let n = registry.len().min(64) as u32;
        let valid = if n == 64 { u64::MAX } else { (1u64 << n) - 1 };
        self.bits &= valid;
    }

    /// Set bits in ascending index order among registered modules.
    pub fn iter_registered(
        self,
        registry: &ModuleRegistry,
    ) -> impl Iterator<Item = ModuleIndex> + '_ {
        registry
            .as_slice()
            .iter()
            .map(|meta| meta.index)
            .filter(move |id| self.contains(*id))
    }
}
