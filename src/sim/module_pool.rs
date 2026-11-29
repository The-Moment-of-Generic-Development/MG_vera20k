//! One dense pool per module (docs/zh-CN/Plan.md §2.5.1).
//!
//! A pool is a dense array of slots plus an `id → (slot, generation)` table.
//! Removing a row frees its slot; the next insert into that slot bumps the
//! slot's generation, so a handle taken before the removal resolves to `None`
//! instead of reading a stranger's row. No raw pointers, no chains: iteration
//! walks the dense array and visits one live row per stop.
//!
//! Slot order is not authority — rows are written to snapshots by id and slot
//! order is rebuilt on load — so callers that need a defined order sort by id
//! themselves instead of relying on this pool's memory order.

use std::collections::HashMap;

/// A handle to one row: the slot it sits in and the generation it was taken
/// under. Cheaper than an id lookup, and stale by construction after a reuse.
///
/// Test-only until a production consumer exists (Plan §2.5.1 keeps the row
/// API; handles arrive with the per-module entity pool).
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PoolHandle {
    slot: u32,
    generation: u32,
}

#[cfg(test)]
impl PoolHandle {
    /// The dense slot this handle names.
    pub(crate) fn slot(self) -> u32 {
        self.slot
    }

    /// The generation the slot carried when the handle was taken.
    pub(crate) fn generation(self) -> u32 {
        self.generation
    }
}

#[derive(Debug, Clone)]
struct Slot<T> {
    id: u64,
    generation: u32,
    value: Option<T>,
}

/// Dense rows of one module: `id → value`, plus the slot bookkeeping that
/// makes a removed row's handle stale.
#[derive(Debug, Clone)]
pub(crate) struct ModulePool<T> {
    slots: Vec<Slot<T>>,
    slot_of: HashMap<u64, u32>,
    free: Vec<u32>,
}

// A saved pool is its live rows by id, never its slots: slot numbers and
// generations are bookkeeping that a load rebuilds (the doc above says slot
// order is not authority). Writing rows sorted by id also keeps two runs that
// reached the same rows byte-identical.
impl<T: serde::Serialize> serde::Serialize for ModulePool<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut rows: Vec<(u64, &T)> = self
            .slot_of
            .iter()
            .filter_map(|(&id, &slot)| {
                self.slots[slot as usize]
                    .value
                    .as_ref()
                    .map(|value| (id, value))
            })
            .collect();
        rows.sort_unstable_by_key(|&(id, _)| id);
        let mut seq = serializer.serialize_seq(Some(rows.len()))?;
        for row in rows {
            seq.serialize_element(&row)?;
        }
        seq.end()
    }
}

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for ModulePool<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let rows = <Vec<(u64, T)> as serde::Deserialize>::deserialize(deserializer)?;
        let mut pool = Self::default();
        for (id, value) in rows {
            pool.insert(id, value);
        }
        Ok(pool)
    }
}

impl<T> Default for ModulePool<T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            slot_of: HashMap::new(),
            free: Vec::new(),
        }
    }
}

impl<T> ModulePool<T> {
    /// Insert (or replace) one row.
    pub(crate) fn insert(&mut self, id: u64, value: T) {
        if let Some(&slot) = self.slot_of.get(&id) {
            self.slots[slot as usize].value = Some(value);
            return;
        }
        let slot = match self.free.pop() {
            Some(slot) => {
                let reused = &mut self.slots[slot as usize];
                reused.id = id;
                reused.generation = reused.generation.wrapping_add(1);
                reused.value = Some(value);
                slot
            }
            None => {
                let slot = u32::try_from(self.slots.len()).expect("module pool exceeds u32 slots");
                self.slots.push(Slot {
                    id,
                    generation: 1,
                    value: Some(value),
                });
                slot
            }
        };
        self.slot_of.insert(id, slot);
    }

    /// Remove one row, handing its value back.
    pub(crate) fn remove(&mut self, id: u64) -> Option<T> {
        let slot = self.slot_of.remove(&id)?;
        let value = self.slots[slot as usize].value.take();
        self.free.push(slot);
        value
    }

    /// Read one row.
    pub(crate) fn get(&self, id: u64) -> Option<&T> {
        self.slot_of
            .get(&id)
            .and_then(|&slot| self.slots[slot as usize].value.as_ref())
    }

    /// Mutate one row.
    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut T> {
        self.slot_of
            .get(&id)
            .and_then(|&slot| self.slots[slot as usize].value.as_mut())
    }

    /// Whether one id owns a row.
    pub(crate) fn contains(&self, id: u64) -> bool {
        self.slot_of.contains_key(&id)
    }

    /// How many live rows the pool holds.
    pub(crate) fn len(&self) -> usize {
        self.slot_of.len()
    }

    /// Whether the pool holds no row.
    pub(crate) fn is_empty(&self) -> bool {
        self.slot_of.is_empty()
    }

    /// Drop every row. Slot memory is reused by later inserts.
    pub(crate) fn clear(&mut self) {
        for slot in &mut self.slots {
            slot.value = None;
        }
        self.slot_of.clear();
        self.free.clear();
        self.free.extend(0..self.slots.len() as u32);
    }

    /// Live row ids in slot order. Callers that need id order sort themselves.
    pub(crate) fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.slots
            .iter()
            .filter(|slot| slot.value.is_some())
            .map(|slot| slot.id)
    }

    /// Take a handle to one row.
    #[cfg(test)]
    pub(crate) fn handle(&self, id: u64) -> Option<PoolHandle> {
        let &slot = self.slot_of.get(&id)?;
        Some(PoolHandle {
            slot,
            generation: self.slots[slot as usize].generation,
        })
    }

    /// Read the row one handle names, or `None` once its slot was reused.
    #[cfg(test)]
    pub(crate) fn get_by_handle(&self, handle: PoolHandle) -> Option<&T> {
        let slot = self.slots.get(handle.slot as usize)?;
        if slot.generation != handle.generation {
            return None;
        }
        slot.value.as_ref()
    }
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "module_pool_tests.rs"]
mod pool_tests;
