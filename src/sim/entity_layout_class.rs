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

use crate::map::entities::EntityCategory;
use crate::sim::entity_layout::ModuleIndex;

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
    /// Fixed modules riding in the tail, ordered by module index. Empty until
    /// A derives the per-class tables; conditional modules never appear here.
    pub(crate) segments: &'static [SegmentLayout],
}

impl EntityLayoutClass {
    /// This class's layout. One shared empty table today: every class stores
    /// the core only, and the conditional modules stay in their pools.
    pub(crate) const fn layout(self) -> ClassLayout {
        ClassLayout {
            core_stride: core_stride(),
            segments: &[],
        }
    }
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
}
