//! Entity layout classes: the storage shape the entity table clusters into.
//! See `docs/zh-CN/Plan.md` §2.5.7 (E46–E49).
//!
//! **Frozen contract (E47).** Three streams land on top of this file:
//!
//! - **A** derives the per-class tables: `EntityLayoutClass::layout` and the
//!   segment list per class, from the modules a class can carry.
//! - **B** owns the storage (`src/sim/entity_store.rs`): the chunks each class
//!   allocates, the free list, and the generation counters. It keeps the
//!   accessor signatures below.
//! - **C** owns the access layer (`substrate.rs`, `module_rows.rs`,
//!   `mod_api/mod.rs`) and reads rows through [`SlotRef`].
//!
//! Changing a type or a signature in this file goes through the integrator: a
//! stream that finds it insufficient stops and reports the gap instead of
//! amending it, because three branches read it at once.
//!
//! Invariants:
//! - A class's core is fixed size: a row's address is `core.base + slot * core.stride`,
//!   so a slot never moves once allocated.
//! - A class's tail holds one fixed-stride segment per module it always carries,
//!   ordered by [`ModuleIndex`]; modules installed only on some entities stay in
//!   `ModuleRows` pools (§2.5.7 rule 2).
//! - [`SlotRef::class`] must be the class of the row it names; a reference is
//!   never used across classes.
//! - [`EntityHandle::generation`] increments only when the slot is reused, so a
//!   stale handle never resolves to a later entity.
//! - Reserving `n` consecutive slots in a class belongs to the storage (B):
//!   `EntityStore` grows that API; this file fixes only what A and C share.

use std::sync::OnceLock;

use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::sim::entity_layout::{BuiltinModule, ModuleIndex};
use crate::sim::external_modules::ModuleCatalog;

/// The four storage classes a match's entities split into.
///
/// One per `EntityCategory`, so the class of an entity is known before its
/// type is: the store reads the category column and never the entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub(crate) enum EntityLayoutClass {
    Infantry = 0,
    Unit = 1,
    Building = 2,
    Aircraft = 3,
}

/// Every class, in the order their chunks are laid out.
pub(crate) const LAYOUT_CLASSES: [EntityLayoutClass; 4] = [
    EntityLayoutClass::Infantry,
    EntityLayoutClass::Unit,
    EntityLayoutClass::Building,
    EntityLayoutClass::Aircraft,
];

impl EntityLayoutClass {
    /// Position in [`LAYOUT_CLASSES`]; dense, so it indexes per-class arrays.
    pub(crate) const fn index(self) -> usize {
        self as usize
    }

    /// The class that stores this category.
    pub(crate) const fn of_category(category: EntityCategory) -> Self {
        match category {
            EntityCategory::Infantry => Self::Infantry,
            EntityCategory::Unit => Self::Unit,
            EntityCategory::Structure => Self::Building,
            EntityCategory::Aircraft => Self::Aircraft,
        }
    }

    /// The class that stores this entity.
    pub(crate) fn of(entity: &crate::sim::game_entity::GameEntity) -> Self {
        Self::of_category(entity.category())
    }
}

/// One fixed module's block in a class's tail.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SegmentLayout {
    /// Which module this segment stores; segments are ordered by it.
    pub(crate) module: ModuleIndex,
    /// Distance between two cells' rows of this module.
    pub(crate) stride: usize,
}

/// Storage layout of one class: core cells, then one block per segment.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ClassLayout {
    /// Distance between two core cells.
    pub(crate) core_stride: usize,
    /// Fixed modules riding in the tail, ordered by module index. Derived once
    /// per match by [`install_tables`]; conditional modules never appear here.
    pub(crate) segments: &'static [SegmentLayout],
}

/// The match's layout tables, derived once at construction (`docs/zh-CN/Plan.md`
/// §2.5.7: a class's layout follows its object types, not its entities).
///
/// `None` until [`install_tables`] runs, so a reader that arrives before the
/// match is built sees the core-only shape the storage allocates today instead
/// of a half-derived table.
static TABLES: OnceLock<[ClassLayout; 4]> = OnceLock::new();

impl EntityLayoutClass {
    /// This class's layout, as [`install_tables`] derived it.
    ///
    /// Before installation every class answers the core-only layout, which is
    /// exactly what the storage allocates until a module has a tail row.
    pub(crate) fn layout(self) -> ClassLayout {
        match TABLES.get() {
            Some(tables) => tables[self.index()],
            None => ClassLayout {
                core_stride: core_stride(),
                segments: &[],
            },
        }
    }

    /// The category this class stores; the inverse of [`Self::of_category`].
    pub(crate) const fn category(self) -> EntityCategory {
        match self {
            Self::Infantry => EntityCategory::Infantry,
            Self::Unit => EntityCategory::Unit,
            Self::Building => EntityCategory::Structure,
            Self::Aircraft => EntityCategory::Aircraft,
        }
    }
}

/// Derive and install the match's per-class layout tables, once per process.
///
/// The catalog answers "this match carries this module", not "this type declares
/// it": the type side of §2.5.5 is `external_modules::type_declared`, which that
/// module keeps private, and the catalog holds no object types at all. So the
/// match constructor passes both halves — `types` from `RuleSet::all_objects`,
/// and `declares` = `external_modules::type_declared`, whose signature this takes
/// so the derivation runs against the real gate rather than a copy of it.
///
/// The engine builds one match per process, so a second call keeps the first
/// tables; a debug build checks that the second catalog derives the same ones.
pub(crate) fn install_tables(
    catalog: &ModuleCatalog,
    types: &[&ObjectType],
    declares: impl Fn(BuiltinModule, EntityCategory, &ObjectType) -> Option<bool>,
) -> &'static [ClassLayout; 4] {
    if let Some(tables) = TABLES.get() {
        debug_assert!(
            tables_agree(tables, &derive_tables(catalog, types, &declares)),
            "layout tables are installed once per process, and this catalog derives another"
        );
        return tables;
    }
    TABLES.get_or_init(|| derive_tables(catalog, types, &declares))
}

/// Whether this process already installed the class layouts. The match
/// constructor installs once; a later start keeps the first tables.
pub(crate) fn tables_installed() -> bool {
    TABLES.get().is_some()
}

/// Derive all four class tables from one match's catalog and object types.
fn derive_tables(
    catalog: &ModuleCatalog,
    types: &[&ObjectType],
    declares: &impl Fn(BuiltinModule, EntityCategory, &ObjectType) -> Option<bool>,
) -> [ClassLayout; 4] {
    std::array::from_fn(|index| ClassLayout {
        core_stride: core_stride(),
        // The tables keep them, so the segment lists live as long as the
        // process: a match has one layout, and it is not rebuilt per call.
        segments: &*Vec::leak(derive_class_segments(
            LAYOUT_CLASSES[index],
            catalog,
            types,
            declares,
            tail_row_stride,
        )),
    })
}

/// The fixed segments of one class.
///
/// A module becomes a segment only when the match carries it, every object type
/// of the class declares it, and it has a fixed tail row ([`tail_row_stride`]).
/// Types that disagree — a harvester and a tank over the miner module — leave it
/// conditional, and §2.5.7 rule 2 keeps it in its pool instead.
fn derive_class_segments(
    class: EntityLayoutClass,
    catalog: &ModuleCatalog,
    types: &[&ObjectType],
    declares: &impl Fn(BuiltinModule, EntityCategory, &ObjectType) -> Option<bool>,
    tail_stride: impl Fn(BuiltinModule) -> Option<usize>,
) -> Vec<SegmentLayout> {
    let category = class.category();
    let class_types: Vec<&ObjectType> = types
        .iter()
        .copied()
        .filter(|object| {
            EntityLayoutClass::of_category(EntityCategory::from(object.category)) == class
        })
        .collect();
    // A class with no types has nothing to lay out. Without this, an empty type
    // set would make "every type declares it" vacuously true for every module.
    if class_types.is_empty() {
        return Vec::new();
    }
    // `BuiltinModule::ALL` runs in module-index order, so the tail is stored in
    // the order a walk steps through it and needs no sort of its own.
    BuiltinModule::ALL
        .into_iter()
        .filter(|module| catalog.get(module.index()).is_some())
        .filter_map(|module| {
            // No tail row yet: the module's state is still in the core or in a
            // pool, and a segment would store the same state twice.
            let stride = tail_stride(module)?;
            let every_type = class_types
                .iter()
                .all(|object| declares(module, category, object) == Some(true));
            every_type.then_some(SegmentLayout {
                module: module.index(),
                stride,
            })
        })
        .collect()
}

/// Modules whose state lives in a fixed-stride tail row, with that row's size.
///
/// Empty at this stage of §2.5.7, and deliberately so: the six modules the plan
/// keeps inline in `GameEntity` (locomotor, infantry, building, building_art,
/// animation, ammo) have no row type yet, so a tail block would double-store
/// their state, and the fourteen with a `ModuleRows` pool are exactly the
/// conditional modules rule 2 keeps out of the tail. The stage that lifts a
/// module's row out of the core appends `(BuiltinModule::X, size_of::<XRow>())`
/// here, and the derivation places it in every class whose types all declare it.
const TAIL_ROW_STRIDES: &[(BuiltinModule, usize)] = &[];

/// The row size of a module's tail block, or `None` while it has none.
fn tail_row_stride(module: BuiltinModule) -> Option<usize> {
    TAIL_ROW_STRIDES
        .iter()
        .find(|(tail, _)| *tail == module)
        .map(|(_, stride)| *stride)
}

/// Whether two derived tables describe the same layout.
fn tables_agree(left: &[ClassLayout; 4], right: &[ClassLayout; 4]) -> bool {
    left.iter().zip(right).all(|(left, right)| {
        left.core_stride == right.core_stride
            && left.segments.len() == right.segments.len()
            && left
                .segments
                .iter()
                .zip(right.segments)
                .all(|(left, right)| left.module == right.module && left.stride == right.stride)
    })
}

/// Bytes between two core cells. Every class stores a whole `GameEntity` core
/// today; A narrows this per class as fields move into the tails.
pub(crate) const fn core_stride() -> usize {
    std::mem::size_of::<crate::sim::game_entity::GameEntity>()
}

/// Where a row lives: `core.base + slot * core.stride`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct SlotRef {
    /// The class whose chunk holds the row.
    pub(crate) class: EntityLayoutClass,
    /// Position inside that class.
    pub(crate) slot: u32,
}

/// A row reference that survives its slot being reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct EntityHandle {
    /// The slot the entity occupied.
    pub(crate) slot: SlotRef,
    /// The slot's generation at the time; a reused slot holds a new one.
    pub(crate) generation: u32,
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    #[test]
    fn every_category_has_one_dense_class() {
        for (index, class) in LAYOUT_CLASSES.into_iter().enumerate() {
            assert_eq!(class.index(), index, "classes are dense and in table order");
        }
        assert_eq!(
            EntityLayoutClass::of_category(EntityCategory::Infantry),
            EntityLayoutClass::Infantry
        );
        assert_eq!(
            EntityLayoutClass::of_category(EntityCategory::Structure),
            EntityLayoutClass::Building
        );
        assert_eq!(
            EntityLayoutClass::of_category(EntityCategory::Aircraft),
            EntityLayoutClass::Aircraft
        );
        assert_eq!(
            EntityLayoutClass::of_category(EntityCategory::Unit),
            EntityLayoutClass::Unit
        );
    }

    #[test]
    fn a_slot_reference_names_its_class_and_slot() {
        let slot = SlotRef {
            class: EntityLayoutClass::Unit,
            slot: 7,
        };
        assert_eq!(slot.slot, 7);
        assert_eq!(
            EntityHandle {
                slot,
                generation: 2
            }
            .slot,
            slot
        );
    }

    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::external_modules::table;

    /// The type side of §2.5.5 for the modules these tests exercise.
    ///
    /// The production gate is `external_modules::type_declared`, private to its
    /// module; it has this signature so a test can stand in for it and the
    /// derivation stays under test. Its own arms are covered by
    /// `external_modules_tests`.
    fn declares(
        module: BuiltinModule,
        category: EntityCategory,
        object: &ObjectType,
    ) -> Option<bool> {
        match module {
            BuiltinModule::Miner => {
                Some(crate::sim::miner::miner_kind_for_object(object).is_some())
            }
            BuiltinModule::Ammo | BuiltinModule::Bomb => Some(true),
            BuiltinModule::Locomotor => Some(object.declares_locomotor(category)),
            BuiltinModule::Infantry => Some(category == EntityCategory::Infantry),
            BuiltinModule::Building => Some(category == EntityCategory::Structure),
            _ => None,
        }
    }

    /// A stride table that gives the modules these tests can declare a row, so
    /// the derivation is seen placing them before those rows exist.
    fn every_module_has_a_row(module: BuiltinModule) -> Option<usize> {
        match module {
            BuiltinModule::Miner
            | BuiltinModule::Bomb
            | BuiltinModule::Infantry
            | BuiltinModule::Building
            | BuiltinModule::Locomotor
            | BuiltinModule::Ammo => Some(std::mem::size_of::<u64>()),
            _ => None,
        }
    }

    /// One type per class, plus a second vehicle that disagrees with the
    /// harvester over the miner module.
    fn match_rules() -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=SPY\n\
             [VehicleTypes]\n0=HARV\n1=MTNK\n\
             [AircraftTypes]\n0=ORCA\n\
             [BuildingTypes]\n0=GAPOWR\n\
             [SPY]\nSpeed=4\n\
             [HARV]\nHarvester=yes\nSpeed=4\n\
             [MTNK]\nSpeed=4\n\
             [ORCA]\nSpeed=4\n\
             [GAPOWR]\n",
        ))
        .expect("rules")
    }

    fn modules_of(segments: &[SegmentLayout]) -> Vec<u8> {
        segments
            .iter()
            .map(|segment| segment.module.get())
            .collect()
    }

    fn class_types<'a>(rules: &'a RuleSet, class: EntityLayoutClass) -> Vec<&'a ObjectType> {
        rules
            .all_objects()
            .filter(|object| {
                EntityLayoutClass::of_category(EntityCategory::from(object.category)) == class
            })
            .collect()
    }

    fn every_type_declares(
        class: EntityLayoutClass,
        segments: &[SegmentLayout],
        types: &[&ObjectType],
        declares: &impl Fn(BuiltinModule, EntityCategory, &ObjectType) -> Option<bool>,
    ) -> bool {
        let category = class.category();
        segments.iter().all(|segment| {
            let module = BuiltinModule::ALL
                .into_iter()
                .find(|module| module.index() == segment.module)
                .expect("a segment names a builtin module");
            types
                .iter()
                .all(|object| declares(module, category, object) == Some(true))
        })
    }

    #[test]
    fn segments_follow_module_index_order() {
        let rules = match_rules();
        let all: Vec<&ObjectType> = rules.all_objects().collect();
        let segments = derive_class_segments(
            EntityLayoutClass::Unit,
            table(),
            &all,
            &declares,
            every_module_has_a_row,
        );
        // Bomb (5), Locomotor (14), Ammo (18): the tank lacks the harvester's
        // miner module, so that one stays conditional.
        assert_eq!(modules_of(&segments), vec![5, 14, 18]);
        assert!(
            segments
                .windows(2)
                .all(|pair| pair[0].module.get() < pair[1].module.get()),
            "a tail is walked in segment order, so its order must be the module index"
        );
    }

    #[test]
    fn every_segment_is_declared_by_every_type_of_its_class() {
        let rules = match_rules();
        let all: Vec<&ObjectType> = rules.all_objects().collect();
        for class in LAYOUT_CLASSES {
            let types = class_types(&rules, class);
            assert!(!types.is_empty(), "the fixture has a type for every class");
            let segments =
                derive_class_segments(class, table(), &all, &declares, every_module_has_a_row);
            assert!(!segments.is_empty(), "{class:?} has a fixed module");
            assert!(
                every_type_declares(class, &segments, &types, &declares),
                "{class:?} may keep in its tail only modules all its types carry"
            );
        }
    }

    #[test]
    fn only_some_types_declaring_a_module_keeps_it_out_of_the_tail() {
        let rules = match_rules();
        let all: Vec<&ObjectType> = rules.all_objects().collect();
        let segments = derive_class_segments(
            EntityLayoutClass::Unit,
            table(),
            &all,
            &declares,
            every_module_has_a_row,
        );
        assert!(
            !modules_of(&segments).contains(&BuiltinModule::Miner.index().get()),
            "the tank does not declare the miner module, so the pool keeps it"
        );
        // The invariant this rests on does catch an admitting derivation: the
        // same check fails on a tail that lists the conditional module.
        let admitted = [SegmentLayout {
            module: BuiltinModule::Miner.index(),
            stride: 8,
        }];
        assert!(
            !every_type_declares(EntityLayoutClass::Unit, &admitted, &all, &declares),
            "a module one type of the class lacks is not always carried"
        );
    }

    #[test]
    fn a_class_with_no_always_declared_module_has_no_segments() {
        // Only the miner module counts, and it is conditional, so nothing is
        // fixed for the class.
        let rules = match_rules();
        let all: Vec<&ObjectType> = rules.all_objects().collect();
        let segments = derive_class_segments(
            EntityLayoutClass::Unit,
            table(),
            &all,
            &|module: BuiltinModule, _: EntityCategory, object: &ObjectType| match module {
                BuiltinModule::Miner => {
                    Some(crate::sim::miner::miner_kind_for_object(object).is_some())
                }
                _ => Some(false),
            },
            |module: BuiltinModule| match module {
                BuiltinModule::Miner => Some(std::mem::size_of::<u64>()),
                _ => None,
            },
        );
        assert!(
            segments.is_empty(),
            "a conditional module never becomes a segment"
        );
    }

    #[test]
    fn install_tables_is_idempotent() {
        let rules = match_rules();
        let all: Vec<&ObjectType> = rules.all_objects().collect();
        let first = install_tables(table(), &all, declares);
        let second = install_tables(table(), &all, declares);
        assert!(
            std::ptr::eq(first, second),
            "a second install keeps the tables it already derived"
        );
        for class in LAYOUT_CLASSES {
            let layout = class.layout();
            let installed = first[class.index()];
            assert_eq!(layout.core_stride, core_stride());
            assert_eq!(layout.segments.len(), installed.segments.len());
            for (segment, expected) in layout.segments.iter().zip(installed.segments) {
                assert_eq!(segment.module, expected.module);
                assert_eq!(segment.stride, expected.stride);
            }
        }
    }
}
