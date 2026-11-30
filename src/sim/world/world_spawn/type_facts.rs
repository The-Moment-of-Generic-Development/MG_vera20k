//! Type facts copied onto the object at construction and type stores:
//! crush/mover facts, the building cell profile and base-plan facts.
//! Only the construction stamp writes them; the crush, drive, radiation,
//! removal and base-planning passes read the copies without a RuleSet.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::sim::game_entity::GameEntity;

/// Stamps the spotlight capability and the building cell profile of the
/// live type onto the object.
pub(in crate::sim::world::world_spawn) fn stamp_building_cell_profile(
    ge: &mut GameEntity,
    obj: Option<&ObjectType>,
) {
    let Some(obj) = obj else {
        return;
    };
    // Written only on a change, so a type without a spotlight leaves a unit's
    // building part unwritten.
    if ge.building.building_light.spotlight_capable() != obj.has_spotlight {
        ge.building.building_light.stamp(obj.has_spotlight);
    }
    let category = ge.category();
    ge.seldom.type_facts.stamp(category, obj);
}

/// `Crushable=` and `DeployedCrushable=`, copied when the object is built for
/// the crush passes (natively read through the type pointer). Only the
/// shared type projection writes them.
///
/// Nothing reads the `DeployedCrushable=` copy: the deploy completion
/// re-reads the type's key (`0x00520B3B`, `0x00520B9A`) and stamps the
/// object's crush immunity byte instead. The copy stays because saves carry
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CrushableFacts {
    /// `Crushable=`: a crusher may crush the object.
    crushable: bool,
    /// `DeployedCrushable=`: a deployed infantryman stays crushable by a
    /// regular crusher; `no` (low-silhouette infantry) blocks it. Unread
    /// (see the type doc).
    #[serde(default = "default_true")]
    deployed_crushable: bool,
}

impl Default for CrushableFacts {
    /// The object before the stamp: not crushable, crushable when deployed.
    fn default() -> Self {
        Self {
            crushable: false,
            deployed_crushable: true,
        }
    }
}

impl CrushableFacts {
    /// Copy the type's facts.
    pub(in crate::sim::world::world_spawn) fn stamp(obj: &ObjectType) -> Self {
        Self {
            crushable: obj.crushable,
            deployed_crushable: obj.deployed_crushable,
        }
    }

    /// `Crushable=`.
    pub(crate) const fn crushable(self) -> bool {
        self.crushable
    }

    /// Install a fixture's `Crushable=`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_crushable_for_test(&mut self, value: bool) {
        self.crushable = value;
    }
}

/// `OmniCrusher=`, `Crusher=`, `Accelerates=`, `OmniCrushResistant=` and
/// `ImmuneToRadiation=`, copied when the object is built for the crush, drive
/// and radiation passes (natively read through the type pointer). Only the
/// construction stamp writes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct MoverFacts {
    /// `OmniCrusher=`: crushes targets that are not `Crushable=` (only the
    /// Battle Fortress in YR).
    omni_crusher: bool,
    /// `Crusher=`: the ordinary crush, kept apart from MovementZone and
    /// `OmniCrusher=`; it acts on the Drive PerCellProcess path.
    #[serde(default)]
    regular_crusher: bool,
    /// `Accelerates=`: Drive/Ship locomotion ramps toward its target speed
    /// fraction.
    #[serde(default = "default_true")]
    drive_accelerates: bool,
    /// `OmniCrushResistant=`: immune to every crush.
    omni_crush_resistant: bool,
    /// `ImmuneToRadiation=`: per-cell radiation does no damage.
    #[serde(default)]
    immune_to_radiation: bool,
}

impl Default for MoverFacts {
    /// The object before the stamp: accelerates, nothing else.
    fn default() -> Self {
        Self {
            omni_crusher: false,
            regular_crusher: false,
            drive_accelerates: true,
            omni_crush_resistant: false,
            immune_to_radiation: false,
        }
    }
}

impl MoverFacts {
    /// Copy the type's facts.
    pub(in crate::sim::world::world_spawn) fn stamp(obj: &ObjectType) -> Self {
        Self {
            omni_crusher: obj.omni_crusher,
            regular_crusher: obj.crusher,
            drive_accelerates: obj.accelerates,
            omni_crush_resistant: obj.omni_crush_resistant,
            immune_to_radiation: obj.immune_to_radiation,
        }
    }

    /// `OmniCrusher=`.
    pub(crate) const fn omni_crusher(self) -> bool {
        self.omni_crusher
    }

    /// `Crusher=`.
    pub(crate) const fn regular_crusher(self) -> bool {
        self.regular_crusher
    }

    /// `Accelerates=`.
    pub(crate) const fn drive_accelerates(self) -> bool {
        self.drive_accelerates
    }

    /// `OmniCrushResistant=`.
    pub(crate) const fn omni_crush_resistant(self) -> bool {
        self.omni_crush_resistant
    }

    /// `ImmuneToRadiation=`.
    pub(crate) const fn immune_to_radiation(self) -> bool {
        self.immune_to_radiation
    }

    /// Install a fixture's `OmniCrusher=`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_omni_crusher_for_test(&mut self, value: bool) {
        self.omni_crusher = value;
    }

    /// Install a fixture's `Crusher=`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_regular_crusher_for_test(&mut self, value: bool) {
        self.regular_crusher = value;
    }

    /// Install a fixture's `Accelerates=`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_drive_accelerates_for_test(&mut self, value: bool) {
        self.drive_accelerates = value;
    }

    /// Install a fixture's `OmniCrushResistant=`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_omni_crush_resistant_for_test(&mut self, value: bool) {
        self.omni_crush_resistant = value;
    }
}

fn default_true() -> bool {
    true
}

/// Facts the object's type fixes, copied when the object is built. The
/// cell-list exits of UnInit and Limbo, the House base lists, BasePlan and
/// owner transfer read the copies. Natively a building
/// reads each through its type pointer (`BuildingClass+0x520`); the rules
/// reader owns the native reads (the matching `ObjectType` fields). Only the
/// construction stamp writes them.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TypeFacts {
    /// Aircraft `Spawned=yes` and `MissileSpawn=no`, read by Techno6FCE05
    /// before its mid-attack retarget rejection. Independent of SpawnOwner.
    #[serde(default)]
    spawned_non_missile_aircraft: bool,
    /// `Foundation=`, as its rules string: the structure footprint the cell
    /// lists cover; `1x1` for a type without one.
    #[serde(default = "default_foundation")]
    foundation: crate::rules::foundation::Foundation,
    /// A building's hidden-object counter inputs
    /// (`ObjectType::hidden_occupancy`), so cell-list exit can reverse its
    /// contribution. Boxed: every object carries these facts, and only a
    /// building has a profile.
    #[serde(default)]
    building_hidden_occupancy:
        Option<Box<crate::rules::object_type::BuildingHiddenOccupancyProfile>>,
    /// `[AI] AIBaseSpacing=` for a building that runs the House base
    /// reservation writer; `None` is the native BuildingType gate.
    #[serde(default)]
    base_reservation_spacing: Option<i32>,
    /// Membership in the resolved `[AI] BuildConst=` vector
    /// (`RulesClass__ReadAI @ 0x00672AE0`, `0x00672B14..0x00672C01`).
    #[serde(default)]
    build_const_eligible: bool,
    /// The BuildingType registry index ordered House BasePlan nodes use;
    /// `-1` for any other type.
    #[serde(default = "default_base_plan_type_index")]
    base_plan_type_index: i32,
    /// `IsBaseDefense=` (`BuildingType+0x1706`).
    #[serde(default)]
    base_plan_is_defense: bool,
    /// `UndeploysInto=` resolved to a type (`BuildingType+0x408`, null for
    /// `none`/`<none>` after `UnitTypeClass__FindOrAllocate @ 0x007480D0`).
    #[serde(default)]
    base_plan_has_undeploy_target: bool,
}

fn default_foundation() -> crate::rules::foundation::Foundation {
    crate::rules::foundation::Foundation::default()
}

fn default_base_plan_type_index() -> i32 {
    -1
}

impl TypeFacts {
    /// A new object's facts before the construction stamp: a building's
    /// empty hidden-occupancy profile, no other type's.
    pub(crate) fn new(category: EntityCategory) -> Self {
        Self {
            spawned_non_missile_aircraft: false,
            foundation: default_foundation(),
            building_hidden_occupancy: (category == EntityCategory::Structure).then(Box::default),
            base_reservation_spacing: None,
            build_const_eligible: false,
            base_plan_type_index: default_base_plan_type_index(),
            base_plan_is_defense: false,
            base_plan_has_undeploy_target: false,
        }
    }

    /// Copy the type's facts: the foundation for every object, the rest for
    /// a building.
    pub(in crate::sim::world::world_spawn) fn stamp(
        &mut self,
        category: EntityCategory,
        obj: &ObjectType,
    ) {
        self.spawned_non_missile_aircraft =
            category == EntityCategory::Aircraft && obj.spawned && !obj.missile_spawn;
        self.foundation = obj.foundation.clone();
        if category == EntityCategory::Structure {
            self.building_hidden_occupancy = Some(Box::new(obj.hidden_occupancy));
            self.base_reservation_spacing = obj.base_reservation_spacing;
            self.build_const_eligible = obj.build_const_eligible();
            self.base_plan_type_index = obj.base_plan_type_index;
            self.base_plan_is_defense = obj.is_base_defense;
            self.base_plan_has_undeploy_target = obj.undeploys_into.is_some();
        }
    }

    /// The resolved type foundation, including Ares cells and ordered exits.
    pub fn foundation(&self) -> &crate::rules::foundation::Foundation {
        &self.foundation
    }

    pub(crate) fn spawned_non_missile_aircraft(&self) -> bool {
        self.spawned_non_missile_aircraft
    }

    /// A building's hidden-object counter inputs.
    pub(crate) fn building_hidden_occupancy(
        &self,
    ) -> Option<crate::rules::object_type::BuildingHiddenOccupancyProfile> {
        self.building_hidden_occupancy.as_deref().copied()
    }

    /// `[AI] AIBaseSpacing=` for a base-reserving building.
    pub(crate) fn base_reservation_spacing(&self) -> Option<i32> {
        self.base_reservation_spacing
    }

    /// In `[AI] BuildConst=`.
    pub(crate) fn build_const_eligible(&self) -> bool {
        self.build_const_eligible
    }

    /// The BuildingType registry index, `-1` for any other type.
    pub(crate) fn base_plan_type_index(&self) -> i32 {
        self.base_plan_type_index
    }

    /// `IsBaseDefense=`.
    pub(crate) fn base_plan_is_defense(&self) -> bool {
        self.base_plan_is_defense
    }

    /// `UndeploysInto=` names a type.
    pub(crate) fn base_plan_has_undeploy_target(&self) -> bool {
        self.base_plan_has_undeploy_target
    }

    /// Install a fixture's `foundation`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_foundation_for_test(&mut self, value: crate::rules::foundation::Foundation) {
        self.foundation = value;
    }

    /// Install a fixture's `building_hidden_occupancy`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_building_hidden_occupancy_for_test(
        &mut self,
        value: Option<crate::rules::object_type::BuildingHiddenOccupancyProfile>,
    ) {
        self.building_hidden_occupancy = value.map(Box::new);
    }

    /// Install a fixture's `base_reservation_spacing`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_reservation_spacing_for_test(&mut self, value: Option<i32>) {
        self.base_reservation_spacing = value;
    }

    /// Install a fixture's `build_const_eligible`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_build_const_eligible_for_test(&mut self, value: bool) {
        self.build_const_eligible = value;
    }

    /// Install a fixture's `base_plan_type_index`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_plan_type_index_for_test(&mut self, value: i32) {
        self.base_plan_type_index = value;
    }

    /// Install a fixture's `base_plan_is_defense`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_plan_is_defense_for_test(&mut self, value: bool) {
        self.base_plan_is_defense = value;
    }

    /// Install a fixture's `base_plan_has_undeploy_target`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_plan_has_undeploy_target_for_test(&mut self, value: bool) {
        self.base_plan_has_undeploy_target = value;
    }
}
