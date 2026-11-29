//! Builtin module rows (docs/zh-CN/Plan.md §2.5.1).
//!
//! The bit is the module's index; the payload is a row in that module's dense
//! pool, keyed by the entity's stable id. Installing or removing one owns both
//! at once — a row without its bit, or a bit without its row, is the defect the
//! gate in `debug_check_module_rows` looks for — so callers go through these
//! owners instead of touching `GameEntity::note_module` themselves.
//!
//! `behind_anim` and `ares_super` are the builtin payloads moved here so far.
//! The rest still live as `GameEntity` fields until their own move; a module
//! keeps a field and a row at the same time only while that move is in progress.

use std::hash::Hash;

use crate::sim::anim_class::AnimId;
use crate::sim::entity_layout::BuiltinModule;
use crate::sim::module_pool::ModulePool;
use crate::sim::world::ObjectSubstrate;

/// The per-match builtin module row tables, one pool per module.
///
/// Serialized with the substrate: an installed row is state (a behind
/// animation is playing on the map), so a save restores it rather than
/// rebuilding it from the entity's fields.
/// Ares TechnoExt::SuperWeapon (+0xA0) and SuperTarget (+0xA4) on one row:
/// a cannon that began firing and the cell its Super aimed it at are one
/// installation, so the module's bit covers both stores.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresSuperRow {
    pub(crate) origin: Option<crate::sim::hunter_seeker::AttachedSuper>,
    pub(crate) target: Option<(u16, u16)>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct ModuleRows {
    #[serde(default)]
    pub(crate) behind_anim: ModulePool<AnimId>,
    #[serde(default)]
    pub(crate) ares_super: ModulePool<AresSuperRow>,
}

impl ObjectSubstrate {
    /// The behind animation `id` shows, if it has one.
    pub(crate) fn behind_anim(&self, id: u64) -> Option<AnimId> {
        self.module_rows.behind_anim.get(id).copied()
    }

    /// Attach a behind animation to `id`. The row and its bit move together:
    /// the bit is what a module probe, the frame gate and the saved manifest
    /// read, so an installed row that left it clear would answer both ways.
    pub(crate) fn install_behind_anim(&mut self, id: u64, anim: AnimId) {
        if self.entities.get(id).is_none() {
            return;
        }
        self.note_behind_anim_row(id, true);
        self.module_rows.behind_anim.insert(id, anim);
    }

    /// Clear the behind animation only when it is the one `anim` names: an
    /// expired animation that already made way for a new one leaves that one.
    pub(crate) fn expire_behind_anim(&mut self, id: u64, anim: AnimId) {
        if self.behind_anim(id) == Some(anim) {
            self.take_behind_anim(id);
        }
    }

    /// Remove and return the behind animation, clearing its bit with the row.
    pub(crate) fn take_behind_anim(&mut self, id: u64) -> Option<AnimId> {
        let anim = self.module_rows.behind_anim.remove(id)?;
        self.note_behind_anim_row(id, false);
        Some(anim)
    }

    fn note_behind_anim_row(&mut self, id: u64, installed: bool) {
        if let Some(entity) = self.entities.get_mut(id) {
            entity.note_module(BuiltinModule::BehindAnim, installed);
        }
    }

    /// The Ares attached-super row `id` carries, if any.
    pub(crate) fn ares_super(&self, id: u64) -> Option<AresSuperRow> {
        self.module_rows.ares_super.get(id).copied()
    }

    /// Ares TechnoExt::SuperWeapon (+0xA0): the Super attached to this Techno.
    pub(crate) fn ares_super_weapon(
        &self,
        id: u64,
    ) -> Option<crate::sim::hunter_seeker::AttachedSuper> {
        self.ares_super(id).and_then(|row| row.origin)
    }

    /// Ares TechnoExt::SuperTarget (+0xA4): the cell a cannon's Super aimed at.
    pub(crate) fn ares_super_target(&self, id: u64) -> Option<(u16, u16)> {
        self.ares_super(id).and_then(|row| row.target)
    }

    /// Record the attached Super, keeping any aimed cell on the same row.
    pub(crate) fn set_ares_super_weapon(
        &mut self,
        id: u64,
        origin: crate::sim::hunter_seeker::AttachedSuper,
    ) {
        let mut row = self.ares_super(id).unwrap_or_default();
        row.origin = Some(origin);
        self.install_ares_super_row(id, row);
    }

    /// SW_EMPulse::Activate's two stores (10071245..1007126C).
    pub(crate) fn attach_ares_super_target(
        &mut self,
        id: u64,
        origin: crate::sim::hunter_seeker::AttachedSuper,
        target: Option<(u16, u16)>,
    ) {
        self.install_ares_super_row(
            id,
            AresSuperRow {
                origin: Some(origin),
                target,
            },
        );
    }

    fn install_ares_super_row(&mut self, id: u64, row: AresSuperRow) {
        if self.entities.get(id).is_none() {
            return;
        }
        self.note_ares_super_row(id, true);
        self.module_rows.ares_super.insert(id, row);
    }

    fn note_ares_super_row(&mut self, id: u64, installed: bool) {
        if let Some(entity) = self.entities.get_mut(id) {
            entity.note_module(BuiltinModule::AresSuper, installed);
        }
    }

    /// Re-name the bits of every row that moved to the module table.
    ///
    /// A save carries the table's rows, not the bit masks (§2.5.5), so the load
    /// re-stamps declarations first (`Simulation::restamp_module_bits`) and then
    /// lets each moved row name its own bit again: the row *is* the installation,
    /// and a stamp that only knows type declarations would leave bit 0, row 1.
    pub(crate) fn renote_moved_module_bits(&mut self) {
        let behind_anims: Vec<u64> = self.module_rows.behind_anim.ids().collect();
        let ares_supers: Vec<u64> = self.module_rows.ares_super.ids().collect();
        for id in behind_anims {
            self.note_behind_anim_row(id, true);
        }
        for id in ares_supers {
            self.note_ares_super_row(id, true);
        }
    }
}

/// Hash the behind-animation row where the entity's own fields are hashed, so
/// a save/load that moved the row changes nothing in the state digest.
pub(crate) fn hash_behind_anim(anim: Option<AnimId>, hasher: &mut impl std::hash::Hasher) {
    if let Some(anim) = anim {
        b"behind-anim".hash(hasher);
        anim.hash(hasher);
    }
}

/// Hash the attached-super row where the entity's own fields are hashed, so a
/// save that moved the row keeps the same state digest.
pub(crate) fn hash_ares_super(row: Option<AresSuperRow>, hasher: &mut impl std::hash::Hasher) {
    let Some(row) = row else {
        return;
    };
    if let Some(origin) = row.origin {
        b"hunter-seeker-source-v1".hash(hasher);
        origin.hash(hasher);
    }
    if let Some(target) = row.target {
        b"ares-super-target-v1".hash(hasher);
        target.hash(hasher);
    }
}
