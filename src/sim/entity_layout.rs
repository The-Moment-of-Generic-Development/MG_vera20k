//! Module enable bits for the `refactor` branch.
//! See `docs/zh-CN/Plan.md` §2.1.1.
//!
//! Bit indices come from [`ModuleRegistry`] (builtin list + external entries).
//! [`ModuleBits`] only speaks in [`ModuleIndex`] — no raw `1 << n` at call sites.

/// Bit index of one external module in [`ModuleBits`].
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

    /// # Panics
    /// if `index >= 64`.
    pub const fn from_u8_unchecked(index: u8) -> Self {
        assert!((index as usize) < 64);
        Self(index)
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    const fn mask(self) -> u64 {
        1u64 << self.0
    }
}

/// Name + index for one registered external module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleMeta {
    pub name: &'static str,
    pub index: ModuleIndex,
}

/// Append-only name→index registry.
///
/// Builtin modules register first (stable indices). External packs append via
/// their entry's `declare_external` (see `sim::external_modules`).
#[derive(Debug, Clone, Default)]
pub struct ModuleRegistry {
    entries: Vec<ModuleMeta>,
}

impl ModuleRegistry {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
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
        self.entries
            .iter()
            .find(|meta| meta.index == index)
    }

    pub fn by_name(&self, name: &str) -> Option<ModuleIndex> {
        self.entries
            .iter()
            .find(|meta| meta.name == name)
            .map(|meta| meta.index)
    }

    /// Register a module; returns its bit index.
    ///
    /// # Panics
    /// if the name is duplicated, or more than 64 modules are registered.
    pub fn register(&mut self, name: &'static str) -> ModuleIndex {
        assert!(
            self.by_name(name).is_none(),
            "duplicate external module registration: {name}"
        );
        let raw = u8::try_from(self.entries.len()).expect("module catalog exceeds u8");
        let index = ModuleIndex::new(raw).expect("module catalog exceeds 64 bits");
        self.entries.push(ModuleMeta { name, index });
        index
    }
}

/// Enabled functional modules (`ModuleIndex` bit set ⇒ module present).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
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
        let valid = if n == 64 {
            u64::MAX
        } else {
            (1u64 << n) - 1
        };
        self.bits &= valid;
    }

    /// Set bits in ascending index order among registered modules.
    pub fn iter_registered(self, registry: &ModuleRegistry) -> impl Iterator<Item = ModuleIndex> + '_ {
        registry
            .as_slice()
            .iter()
            .map(|meta| meta.index)
            .filter(move |id| self.contains(*id))
    }
}
