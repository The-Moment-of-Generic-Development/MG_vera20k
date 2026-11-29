//! Unified entity struct replacing hecs ECS components.
//!
//! All 31 former ECS components are fields on `GameEntity`. Always-present
//! data is stored directly; optional/conditional components use `Option<T>`.
//! Zero-size markers (Selected, Repairing, VoxelModel/SpriteModel) become bools.
//!
//! ## Why plain structs?
//! - Deterministic iteration (sorted by stable_id) without per-query sorting
//! - Direct field access (`entity.position`) instead of `world.get::<&Position>(e)`
//! - No two-phase snapshot patterns needed for simple mutations
//! - Simpler borrow checker interactions than ECS archetype queries
//!
//! ## Dependency rules
//! - Part of sim/ — depends on map/ (EntityCategory), sim/components, sim/locomotor,
//!   sim/combat (TarCom), sim/animation, sim/miner, and special movement modules.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::entities::EntityCategory;
use crate::sim::ammo::TechnoAmmo;
use crate::sim::animation::Animation;
use crate::sim::cloak_disguise::{CloakRuntime, DisguiseRuntime, StealthAbility};
use crate::sim::combat::base_defense_response::BaseDefenseResponseState;
use crate::sim::combat::{Health, TarCom};
use crate::sim::components::{NavigationState, Position};
use crate::sim::intern::InternedId;
use crate::sim::miner::Miner;
use crate::sim::mission::{MissionCom, MissionLeafState, MissionType};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
use crate::sim::passenger::PassengerRole;
use crate::sim::radio::Contacts;
use crate::sim::superweapon::invulnerability::InvulnerabilityState;
use crate::sim::world::ObjectLifecycle;
use crate::util::sparse::Sparse;

mod attach_effect;
mod distributed_fire;
mod emp;
#[path = "external_modules.rs"]
pub mod external_modules;
mod foot_air;
mod pip_fill;
mod type_conversion;
pub(crate) use distributed_fire::DistributedFireCandidate;
pub use pip_fill::rounded_pip_quantity;
pub(in crate::sim) use type_conversion::LiveTypeStore;

use crate::sim::object_fall::ObjectFallState;

/// The barrel elevation's rate: the TechnoClass constructor passes 3 (`PUSH 3` at; native notes: docs/zh-CN/game-entity-native-notes.md §const
const BARREL_ELEVATION_ROT: i32 = 3;

/// A level barrel: the draw pitches by `d32 - 8`, which is zero at `0x4000`.
pub const BARREL_LEVEL: u16 = 0x4000;

/// The elevation Unlimbo turns a barrel toward: level minus the low byte of `FireAngle=`; native notes: docs/zh-CN/game-entity-native-notes.md §unlimbo_barrel_target
pub fn unlimbo_barrel_target(fire_angle: i32) -> u16 {
    BARREL_LEVEL.wrapping_sub(u16::from(fire_angle as u8) << 8)
}

pub(crate) use crate::sim::gate_runtime::BuildingGateRuntime;

/// Constructor state captured while a generated-map Techno still owns the launch-time; native notes: docs/zh-CN/game-entity-native-notes.md §generatedtechnoinit
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedTechnoInit {
    pub entity_index: usize,
    pub techno_type: String,
    pub cell: (u16, u16),
    pub techno_ctor_random_word: u16,
    pub native_unique_id: i32,
}

/// The two evidence-backed ways a live Techno obtains its persistent constructor word; native notes: docs/zh-CN/game-entity-native-notes.md §technoconstructorinit
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TechnoConstructorInit {
    FreshScenario,
    PreconsumedGenerated(GeneratedTechnoInit),
}

/// One object's +214 and network-game local group slot, read together when a conversion; native notes: docs/zh-CN/game-entity-native-notes.md §objectgroupcopy
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ObjectGroupCopy {
    object_group: i32,
    local_control_group: Option<i32>,
}

/// Every game object (unit, infantry, building, aircraft) is one `GameEntity`; native notes: docs/zh-CN/game-entity-native-notes.md §gameentity
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GameEntity {
    // --- Always present (every entity has these) ---
    // The object's identity (stable id, native UniqueID, the constructor's
    // Scenario word, owner, type and class) is private to this module:
    // readers use the getters, construction and decoding establish it, and
    // only the owner-change path below moves the owner.
    /// Deterministic stable ID; native notes: docs/zh-CN/game-entity-native-notes.md §stable_id
    stable_id: u64,
    /// Techno+504 and Ares held sparkle; native notes: docs/zh-CN/game-entity-native-notes.md §emp
    #[serde(default)]
    emp: emp::EmpState,
    /// One native Techno stage clock; native notes: docs/zh-CN/game-entity-native-notes.md §stage
    stage: crate::sim::stage::StageClass,
    /// World position in isometric cell coordinates + cached screen position.
    pub position: Position,
    /// The body heading, `TechnoClass+0x388` (PrimaryFacing), and its only copy: every class; native notes: docs/zh-CN/game-entity-native-notes.md §body_facing
    pub body_facing: crate::sim::movement::FacingClass,
    /// The body-animation counter (`FootClass+0x538`), a [`BodyFrameCounter`] that; native notes: docs/zh-CN/game-entity-native-notes.md §body_frame_counter
    #[serde(default)]
    pub body_frame_counter: crate::sim::animation::BodyFrameCounter,
    /// UnitClass+6C0, owned by sim::animation; native notes: docs/zh-CN/game-entity-native-notes.md §unit_firing_counter
    #[serde(default)]
    pub unit_firing_counter: crate::sim::animation::UnitFiringCounter,
    /// UnitClass+6D8, owned by sim::animation: the art `DeathFrames=` count a lethal hit; native notes: docs/zh-CN/game-entity-native-notes.md §unit_death_counter
    #[serde(default)]
    pub unit_death_counter: crate::sim::animation::UnitDeathCounter,
    /// The owning house (`TechnoClass+0x21C`), interned; native notes: docs/zh-CN/game-entity-native-notes.md §owner
    owner: InternedId,
    /// The object's health (`ObjectClass+0x6C`), a [`Health`] that `combat::object_health`; native notes: docs/zh-CN/game-entity-native-notes.md §health
    pub health: Health,
    /// Object+70: signed damage reservations/recovery, not an actual-HP cache; native notes: docs/zh-CN/game-entity-native-notes.md §estimated_health
    pub estimated_health: crate::sim::estimated_health::EstimatedHealth,
    /// rules.ini section name (e.g., "HTNK", "E1", "GAPOWR") — interned for zero-cost clones.
    type_ref: InternedId,
    /// The concrete class (`AbstractClass::What_Am_I`): Unit, Infantry, Aircraft or Structure; native notes: docs/zh-CN/game-entity-native-notes.md §category
    category: EntityCategory,
    /// The object's veterancy: the running accumulator every rank is sampled from, and the; native notes: docs/zh-CN/game-entity-native-notes.md §veterancy
    #[serde(default)]
    pub veterancy: crate::sim::combat::veterancy::Veterancy,
    /// The flash countdown (`TechnoClass+0xF0`) the elite promotion, vt+0x148 Flash and team; native notes: docs/zh-CN/game-entity-native-notes.md §flashing
    #[serde(default)]
    pub flashing: crate::sim::flashing::Flashing,

    // --- Render model (mutually exclusive) ---
    /// Whether this actor uses a VXL/HVA model; native notes: docs/zh-CN/game-entity-native-notes.md §is_voxel
    is_voxel: bool,

    /// Offline for want of a powering building (`TechnoClass+0x1C8`), a [`Deactivation`] that; native notes: docs/zh-CN/game-entity-native-notes.md §deactivated
    #[serde(default)]
    pub deactivated: crate::sim::powered_unit::Deactivation,
    /// Independent, serialized ObjectClass lifecycle facts, an [`ObjectLifecycle`] that; native notes: docs/zh-CN/game-entity-native-notes.md §lifecycle
    #[serde(default)]
    pub lifecycle: ObjectLifecycle,
    /// Module declaration mask (§2.5.5: bit = declaration, row = state). Not
    /// saved: a load re-derives it from the saved type and the per-match module
    /// table, and the save carries that table as a name manifest instead
    /// (`GameSnapshot::modules`). State still lives in `Option`/`Sparse`.
    #[serde(skip, default)]
    pub(crate) modules: crate::sim::entity_layout::ModuleBits,
    /// The playfield membership (`TechnoClass+0x3D5`), a [`PlayfieldMembership`] that; native notes: docs/zh-CN/game-entity-native-notes.md §in_playfield
    #[serde(default)]
    pub(crate) in_playfield: crate::sim::world::PlayfieldMembership,
    /// Foot's independent tracker Cell, slot-notification Cell and retained airborne-vector; native notes: docs/zh-CN/game-entity-native-notes.md §foot_air
    #[serde(default)]
    foot_air: foot_air::FootAirState,
    // --- Optional subsystem components ---
    /// Locomotor state; native notes: docs/zh-CN/game-entity-native-notes.md §locomotor
    pub locomotor: Option<LocomotorState>,
    /// FootClass-style owner navigation destination state; native notes: docs/zh-CN/game-entity-native-notes.md §navigation
    #[serde(default)]
    pub navigation: NavigationState,
    /// Live Foot-owned applied speed; survives active locomotor replacement.
    #[serde(default)]
    pub foot_speed: crate::sim::components::FootSpeedState,
    /// Techno+2E8, ctor6F2E00 zero, saved70C354; native notes: docs/zh-CN/game-entity-native-notes.md §flight_attitude
    #[serde(default)]
    pub(crate) flight_attitude: crate::sim::movement::fly_height::FlightAttitude,
    /// Foot+6B4, ctor4D343E zero; IonBlast53CF7F writes a signed pixel lift; native notes: docs/zh-CN/game-entity-native-notes.md §ion_blast_lift
    #[serde(default)]
    ion_blast_lift: i8,
    /// The Foot occupation enable (`Foot+0x6B6`), an [`OccupationEnable`] that; native notes: docs/zh-CN/game-entity-native-notes.md §foot_occupation_enabled
    pub(crate) foot_occupation_enabled: crate::sim::movement::foot_mark::OccupationEnable,
    /// The Magnetron lift's latches and links (Foot `+0x6AD`/`+0x6AE`, Techno; native notes: docs/zh-CN/game-entity-native-notes.md §lift
    #[serde(default)]
    pub lift: crate::sim::locomotor_lift::LocomotorLift,
    /// The object's target (`TechnoClass+0x2B4`), a [`TarCom`] that the class target setter; native notes: docs/zh-CN/game-entity-native-notes.md §attack_target
    pub attack_target: TarCom,
    /// The turret heading, `TechnoClass+0x3A0` (SecondaryFacing), a [`FacingClass`] that moves; native notes: docs/zh-CN/game-entity-native-notes.md §barrel_facing
    pub barrel_facing: Option<crate::sim::movement::FacingClass>,
    /// The turret rotation latch (`UnitClass+0x6AF`), a [`TurretRotationLatch`] that; native notes: docs/zh-CN/game-entity-native-notes.md §turret_rotation_latch
    #[serde(default)]
    pub(crate) turret_rotation_latch: crate::sim::world::unit_post::TurretRotationLatch,
    /// The frame of the object's own last shot (`TechnoClass+0x120`), a [`LastFireFrame`] that; native notes: docs/zh-CN/game-entity-native-notes.md §last_fire_frame
    #[serde(default)]
    pub last_fire_frame: crate::sim::combat::world_fire::LastFireFrame,
    /// The turret rotation-sound latch (`TechnoClass+0x49C`), a [`TurretRotateLatch`] that; native notes: docs/zh-CN/game-entity-native-notes.md §turret_rotate_latch
    #[serde(default)]
    pub(crate) turret_rotate_latch: crate::sim::world::TurretRotateLatch,
    /// Gattling stage, value and report latch (`TechnoClass+0x140`, `+0x144`, `+0x4B8`), owned; native notes: docs/zh-CN/game-entity-native-notes.md §gattling
    #[serde(default)]
    pub gattling: crate::sim::combat::gattling::GattlingState,
    /// Optional presentation-only native recoil, owned by voxel_recoil.
    voxel_recoil: Option<Box<voxel_recoil::VoxelRecoil>>,
    /// The state only a Building has, a [`BuildingPart`] kept out of line and only once; native notes: docs/zh-CN/game-entity-native-notes.md §building
    #[serde(default)]
    pub building: Sparse<BuildingPart>,
    /// The Building's animation art: its AnimClass slots, their replay marks, the damaged-art; native notes: docs/zh-CN/game-entity-native-notes.md §building_art
    #[serde(default)]
    pub building_art: Sparse<crate::sim::building_art::BuildingArt>,
    /// Per-instance Deliver.BaseNormal override, not a mutation of its type.
    #[serde(default)]
    unit_delivery_no_base: bool,
    /// Ares TechnoExt::SuperWeapon (+0xA0), the Super attached to this Techno:; native notes: docs/zh-CN/game-entity-native-notes.md §ares_super_weapon
    #[serde(default)]
    ares_super_weapon: Option<crate::sim::hunter_seeker::AttachedSuper>,
    /// Ares TechnoExt::SuperTarget (+0xA4): the cell SW_EMPulse::Activate (10071200) aims its; native notes: docs/zh-CN/game-entity-native-notes.md §ares_super_target
    #[serde(default)]
    ares_super_target: Option<(u16, u16)>,
    /// The damage-fire transition cache and its eight AnimClass slots (`BuildingClass+0x5E8`; native notes: docs/zh-CN/game-entity-native-notes.md §damage_fires
    #[serde(default)]
    pub(crate) damage_fires: Sparse<crate::sim::anim_class::DamageFires>,
    /// ObjectClass::OnBridge (`Object+0x8C`), an [`OnBridge`] that `movement::movement_bridge`; native notes: docs/zh-CN/game-entity-native-notes.md §on_bridge
    #[serde(default)]
    pub(crate) on_bridge: crate::sim::movement::movement_bridge::OnBridge,
    /// Infantry sprite animation state (sequence + frame + timing).
    pub animation: Option<Animation>,
    /// The harvester's hold, unload and harvest latches, a [`Miner`] that `sim::miner` owns; native notes: docs/zh-CN/game-entity-native-notes.md §miner
    pub miner: Option<Box<Miner>>,
    /// `SlaveManagerClass` of an `Enslaves=` master (`TechnoClass+0x2D8`).
    #[serde(default)]
    pub slave_manager: Option<Box<crate::sim::slave_manager::SlaveManager>>,
    /// The cloak state, progress and timers, a [`CloakRuntime`] that `sim::cloak_disguise` owns; native notes: docs/zh-CN/game-entity-native-notes.md §cloak
    #[serde(default)]
    pub cloak: Option<Box<CloakRuntime>>,
    /// Instance stealth grant; sim::cloak_disguise owns its mutations.
    #[serde(default)]
    pub(crate) stealth_ability: StealthAbility,
    /// Foot's retained map tunnel byte, cursor and target; native notes: docs/zh-CN/game-entity-native-notes.md §low_bridge_tube_state
    #[serde(default)]
    pub low_bridge_tube_state: Option<LowBridgeTubeMovementState>,
    /// Controller-owned reversible mind-control manager (`TechnoClass+0x2BC`), owned by; native notes: docs/zh-CN/game-entity-native-notes.md §capture_manager
    #[serde(default)]
    pub capture_manager: Option<Box<crate::sim::capture_manager::CaptureManagerState>>,
    /// Spawn-manager pool carried by a `Spawns=` parent (V3 Launcher, Dreadnought, Boomer; native notes: docs/zh-CN/game-entity-native-notes.md §spawn_manager
    #[serde(default)]
    pub spawn_manager: Option<Box<crate::sim::spawn_manager::SpawnManagerState>>,
    /// Object-level fall state, shared by Paradrop and DropAsBomb.
    #[serde(default)]
    fall: ObjectFallState,
    /// The IronCurtain or ForceShield state: the curtain's timer and its tint stage; native notes: docs/zh-CN/game-entity-native-notes.md §invulnerability
    #[serde(default)]
    pub invulnerability: Option<InvulnerabilityState>,
    /// Techno+1A8/+1B4/+1C0: outer timer and independent tint phase.
    #[serde(default)]
    pub airstrike_tint: crate::sim::superweapon::airstrike_tint::AirstrikeTintState,
    /// TemporalClass state (`TechnoClass+0x274` TemporalImUsing and `+0x278`; native notes: docs/zh-CN/game-entity-native-notes.md §temporal
    #[serde(default)]
    pub temporal: crate::sim::temporal::TemporalState,
    /// The Crazy Ivan bomb it carries (`ObjectClass+0x38` and its `BombClass`), written only; native notes: docs/zh-CN/game-entity-native-notes.md §bomb
    #[serde(default)]
    pub bomb: Option<Box<crate::sim::bomb::Bomb>>,
    /// Psychedelic/chaos runtime, separate from reversible mind control: a [`BerserkState`]; native notes: docs/zh-CN/game-entity-native-notes.md §berserk
    #[serde(default)]
    pub berserk: crate::sim::combat::BerserkState,
    /// The pending entry (`Unit+0x500`), a [`PendingEntry`] that `docking::building_dock` owns; native notes: docs/zh-CN/game-entity-native-notes.md §pending_entry
    pub(crate) pending_entry: crate::sim::docking::building_dock::PendingEntry,
    /// `OmniCrusher=`, `Crusher=`, `Accelerates=`, `OmniCrushResistant=` and; native notes: docs/zh-CN/game-entity-native-notes.md §mover_facts
    pub(crate) mover_facts: crate::sim::world::MoverFacts,
    /// The dying mark, a [`TerminalLifetime`] that `world::lifecycle` owns; native notes: docs/zh-CN/game-entity-native-notes.md §death
    pub death: crate::sim::world::TerminalLifetime,
    /// Foot+53C/+540 latch and countdown; native notes: docs/zh-CN/game-entity-native-notes.md §move_sound
    #[serde(default)]
    pub move_sound: crate::sim::world::MoveSoundState,
    /// The crash latch (`FootClass+0x425`/`+0x426`), a [`CrashLatch`] that `world::crash` owns; native notes: docs/zh-CN/game-entity-native-notes.md §crash
    #[serde(default)]
    pub crash: crate::sim::world::CrashLatch,
    /// Techno+3CD/+3CE retained sinking lifetime and prior Foot AI sound edge; native notes: docs/zh-CN/game-entity-native-notes.md §sinking
    #[serde(default)]
    pub sinking: crate::sim::world::SinkingState,

    // --- Passenger/transport system ---
    /// The passenger relation and cargo hold (`TechnoClass+0x114` CargoClass, `+0x11C`; native notes: docs/zh-CN/game-entity-native-notes.md §passenger_role
    passenger_role: PassengerRole,
    /// Both ends of the tank-bunker reciprocal link, a [`BunkerLinks`] that; native notes: docs/zh-CN/game-entity-native-notes.md §bunker
    #[serde(default)]
    pub bunker: crate::sim::docking::bunker_link::BunkerLinks,
    /// Shared Techno+350 door; native notes: docs/zh-CN/game-entity-native-notes.md §door
    #[serde(default)]
    door: crate::sim::door::DoorClass,
    /// The Behind indicator Anim (`TechnoClass+0x12C`) that `game_entity::behind_indicator`; native notes: docs/zh-CN/game-entity-native-notes.md §behind_anim
    behind_anim: Option<crate::sim::anim_class::AnimId>,
    /// Infantry fear/prone runtime. `None` for non-infantry entities.
    #[serde(default)]
    pub(crate) infantry: Option<crate::sim::infantry::InfantryRuntime>,
    /// Optional body-rocking state only; native notes: docs/zh-CN/game-entity-native-notes.md §rocking
    #[serde(default)]
    pub rocking: Option<crate::sim::rocking::RockingState>,
    /// Exact native-width Mission state, owned by `sim::mission`: all writes pass through a; native notes: docs/zh-CN/game-entity-native-notes.md §mission
    pub mission: MissionCom,
    /// The passive target scan's timer, last frame and acquisition mark; native notes: docs/zh-CN/game-entity-native-notes.md §passive_scan
    #[serde(default)]
    pub passive_scan: crate::sim::world::PassiveScan,
    /// Category-specific bytes read by Mission readiness and Aircraft policy.
    pub mission_leaf: MissionLeafState,
    /// Oil derricks' ProduceCash timer ([`credit_income`](crate::sim::credit_income)).
    #[serde(default)]
    pub(crate) produce_cash: crate::sim::credit_income::ProduceCash,
    /// The Floating Disc drain link pair ([`credit_income`](crate::sim::credit_income)).
    #[serde(default)]
    pub drain: crate::sim::credit_income::Drain,
    /// The parasite fields: the ParasiteClass a dog or drone owns, the eater attached to a; native notes: docs/zh-CN/game-entity-native-notes.md §parasite
    #[serde(default)]
    pub parasite: crate::sim::combat::parasite::FootParasite,
    /// The voxel turret's animation counter (`TechnoClass+0x148`), a [`TurretAnimCounter`]; native notes: docs/zh-CN/game-entity-native-notes.md §turret_anim_frame
    #[serde(default)]
    pub turret_anim_frame: crate::sim::combat::gattling::TurretAnimCounter,
    /// Techno `+0x508`, a [`SpatialThreat`] that `sim::house_threat` owns; native notes: docs/zh-CN/game-entity-native-notes.md §cached_spatial_threat
    #[serde(default)]
    pub(crate) cached_spatial_threat: crate::sim::house_threat::SpatialThreat,
    /// The state this object's turn does not read each step, stored apart.
    pub seldom: Box<Seldom>,
}

/// The `BuildingClass` state; native notes: docs/zh-CN/game-entity-native-notes.md §buildingpart
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BuildingPart {
    /// Building+6F4, constructor43B9B5 null; native notes: docs/zh-CN/game-entity-native-notes.md §secret_lab_fallback
    secret_lab_fallback: Option<(crate::rules::object_type::ObjectCategory, InternedId)>,
    /// Building-owned upgrade count and installed type identities; native notes: docs/zh-CN/game-entity-native-notes.md §building_upgrades
    #[serde(default)]
    building_upgrades: crate::sim::building_upgrades::BuildingUpgrades,
    /// Building43FB20 operational edge and Techno6FB170/6FB470 deposit latch.
    pub(crate) gap_generator: crate::sim::world::GapGeneratorRuntime,
    /// A building's repair byte (`BuildingClass+0x6E8`), a [`RepairByte`] that; native notes: docs/zh-CN/game-entity-native-notes.md §repairing
    pub repairing: crate::sim::production::RepairByte,
    /// A building's delayed fire: a delayed shot, or a Prism support beam; native notes: docs/zh-CN/game-entity-native-notes.md §pending_building_fire
    #[serde(default)]
    pub pending_building_fire: crate::sim::world::BuildingDelayedFire,
    /// The Prism master's recruited supporters (`BuildingClass+0x664`), a [`PrismSupport`]; native notes: docs/zh-CN/game-entity-native-notes.md §prism_support_count
    #[serde(default)]
    pub prism_support_count: crate::sim::world::PrismSupport,
    /// Sole native Building+534/+538 body state; native notes: docs/zh-CN/game-entity-native-notes.md §building_body
    building_body: Option<crate::sim::building_construction::BuildingBody>,
    /// Building `+0x544`, a [`PowerHealthSample`] that `sim::power_system` owns; native notes: docs/zh-CN/game-entity-native-notes.md §building_power_health_sample
    building_power_health_sample: crate::sim::power_system::PowerHealthSample,
    /// Sale route metadata, never a second mission, ready byte or timer.
    building_sale: Option<crate::sim::building_construction::BuildingDown>,
    /// The wait before the building's computer factory tries its finished object again, an; native notes: docs/zh-CN/game-entity-native-notes.md §ai_placement_timer
    #[serde(default)]
    pub(crate) ai_placement_timer: crate::sim::production::AiPlacementTimer,
    /// Independent Building+660, owned by sim::building_power.
    #[serde(default)]
    pub(crate) building_online: crate::sim::building_power::BuildingOnline,
    /// Building+66C charger pointers and +661 weapon latch, owned by `sim::tesla_charging`; native notes: docs/zh-CN/game-entity-native-notes.md §tesla_charge
    #[serde(default)]
    pub(crate) tesla_charge: crate::sim::tesla_charging::BuildingCharge,
    /// The last operational sample (`BuildingClass+0x6C8`), a [`LastOperational`] that; native notes: docs/zh-CN/game-entity-native-notes.md §building_last_operational
    #[serde(default)]
    pub building_last_operational: crate::sim::world::LastOperational,
    /// Building+53C, a signed index: constructor43B783 starts at zero, InitManagers442C5C; native notes: docs/zh-CN/game-entity-native-notes.md §building_loss_index
    building_loss_index: i32,
    /// A `PowersUnit=` building's share in its house's powered centers; native notes: docs/zh-CN/game-entity-native-notes.md §building_powered_center
    #[serde(default)]
    pub(crate) building_powered_center: crate::sim::powered_unit::PoweredCenter,
    /// HasEngineer (`BuildingClass+0x6CC`), a [`HasEngineer`] that `sim::building_art` owns; native notes: docs/zh-CN/game-entity-native-notes.md §building_has_engineer
    #[serde(default)]
    pub(crate) building_has_engineer: crate::sim::building_art::HasEngineer,
    /// The `HasSpotlight=` fact and the owned BuildingLight, a [`BuildingLight`] that; native notes: docs/zh-CN/game-entity-native-notes.md §building_light
    #[serde(default)]
    pub(crate) building_light: crate::sim::world::BuildingLight,
    /// The `NaturalParticleSystem=` link (`TechnoClass+0x30C`, written only by BuildingClass; native notes: docs/zh-CN/game-entity-native-notes.md §natural_particle_system
    #[serde(default)]
    pub(crate) natural_particle_system: crate::sim::particles::spawn::AttachedParticleSystem,
    /// The destroy-smoke link (`TechnoClass+0x320`) DestructionEffects fills once; native notes: docs/zh-CN/game-entity-native-notes.md §destroy_smoke_particle_system
    #[serde(default)]
    pub(crate) destroy_smoke_particle_system: crate::sim::particles::spawn::AttachedParticleSystem,
    /// Shared Building C4/PostMortem detonation latch: the marker `+0x6DF` with its C4Timer; native notes: docs/zh-CN/game-entity-native-notes.md §pending_c4_detonation
    #[serde(default)]
    pub(crate) pending_c4_detonation: crate::sim::c4_plant::C4Detonation,
    /// A building's HasBeenCaptured byte (`BuildingClass+0x6E3`), a [`HasBeenCaptured`] that; native notes: docs/zh-CN/game-entity-native-notes.md §has_been_captured
    #[serde(default)]
    pub(crate) has_been_captured: crate::sim::crew_survival::HasBeenCaptured,
    /// A building's NoSurvivor byte (`BuildingClass+0x6E0`), a [`NoSurvivor`] that; native notes: docs/zh-CN/game-entity-native-notes.md §no_survivor
    #[serde(default)]
    pub(crate) no_survivor: crate::sim::crew_survival::NoSurvivor,
    /// Runtime state for `Gate=yes` building passability; native notes: docs/zh-CN/game-entity-native-notes.md §building_gate
    #[serde(default)]
    pub(crate) building_gate: Option<BuildingGateRuntime>,
    /// Tank-bunker install state machine; native notes: docs/zh-CN/game-entity-native-notes.md §bunker_runtime
    #[serde(default)]
    pub bunker_runtime: Option<crate::sim::docking::bunker_install::BunkerRuntime>,
}

impl crate::util::sparse::SparseDefault for BuildingPart {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<BuildingPart> =
            std::sync::LazyLock::new(BuildingPart::default);
        &DEFAULT
    }
}

/// The part of an object's record its own turn does not read each step: state read on; native notes: docs/zh-CN/game-entity-native-notes.md §seldom
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Seldom {
    /// Bounded optional observations; absent from saves and normal builds.
    #[cfg(feature = "debug-tools")]
    #[serde(skip)]
    pub(crate) debug_log: Option<crate::sim::debug_event_log::DebugEventLog>,
    /// AbstractClass+10, assigned by the concrete constructor after the base Techno Scenario; native notes: docs/zh-CN/game-entity-native-notes.md §native_unique_id
    native_unique_id: i32,
    /// Techno+3D0: TechnoClass::Constructor `0x006F2B40` clears it at `0x006F2F3D`; native notes: docs/zh-CN/game-entity-native-notes.md §useless
    #[serde(default)]
    useless: bool,
    /// Techno+300: constructor6F2EA4 initializes zero; native notes: docs/zh-CN/game-entity-native-notes.md §production_start_price
    production_start_price: i32,
    /// Phobos AttachEffect instances, owned by `sim::attach_effect`.
    #[cfg(feature = "phobos")]
    #[serde(default)]
    phobos_attach_effects: crate::sim::attach_effect::AttachEffectList,
    /// Derived from those instances each AI frame; never hashed.
    #[cfg(feature = "phobos")]
    #[serde(default)]
    phobos_stat_multipliers: crate::sim::attach_effect::PhobosStatMultipliers,
    /// Phobos ShieldClass state: shield points and their recovery timers.
    #[cfg(feature = "phobos")]
    #[serde(default)]
    pub(super) shield: Option<crate::sim::shield::ShieldState>,
    /// Low word of the one raw Scenario RNG draw performed by the active-retail `TechnoClass`; native notes: docs/zh-CN/game-entity-native-notes.md §techno_ctor_random_word
    techno_ctor_random_word: u16,
    /// gamemd.exe TechnoClass::Constructor @0x006F2B40 stores -1 at6F2D0F; native notes: docs/zh-CN/game-entity-native-notes.md §object_group
    object_group: i32,
    /// VERA network adaptation: a network game's group key (TeamAssign731060) writes the local; native notes: docs/zh-CN/game-entity-native-notes.md §local_control_group
    #[serde(skip)]
    local_control_group: Option<i32>,
    /// The client-relative discovery bytes (`+0x41A..+0x41C`), a [`TechnoDiscoveryHistory`]; native notes: docs/zh-CN/game-entity-native-notes.md §discovery
    pub discovery: crate::sim::world::TechnoDiscoveryHistory,
    /// The barrel elevation, `TechnoClass+0x370`, the first of the three FacingClasses (the; native notes: docs/zh-CN/game-entity-native-notes.md §barrel_elevation
    barrel_elevation: crate::sim::movement::FacingClass,
    /// UnitClass+6C8; native notes: docs/zh-CN/game-entity-native-notes.md §unit_follower
    unit_follower: Option<u64>,
    /// UnitClass+6D0, constructed false at7353F8; native notes: docs/zh-CN/game-entity-native-notes.md §is_unit_follower
    is_unit_follower: bool,
    /// The Techno constructor's House argument, retained at +0x14C (`0x006F322B..0x006F3241`); native notes: docs/zh-CN/game-entity-native-notes.md §initial_owner
    initial_owner: InternedId,
    /// Facts the object's type fixes (its foundation and a building's base and cell-list; native notes: docs/zh-CN/game-entity-native-notes.md §type_facts
    pub type_facts: crate::sim::world::TypeFacts,
    /// The armor and firepower crate multipliers (`Techno+0x158`, `+0x160`), a; native notes: docs/zh-CN/game-entity-native-notes.md §crate_multipliers
    #[serde(default)]
    pub(crate) crate_multipliers: crate::sim::crates::CrateMultipliers,
    /// The type facts the house counts and the score test (`DontScore=` and the rest), a; native notes: docs/zh-CN/game-entity-native-notes.md §tracking_facts
    #[serde(default)]
    tracking_facts: crate::sim::house_tracking::TrackingFacts,
    /// Native infantry total-count latches (`Techno+0x438/+0x439`), owned by; native notes: docs/zh-CN/game-entity-native-notes.md §house_tracking_latches
    #[serde(default)]
    house_tracking_latches: crate::sim::house_tracking::InfantryTrackingLatches,
    /// Phobos placement history, written only by the house-tracking owner.
    #[cfg(feature = "phobos")]
    #[serde(default)]
    pub(crate) phobos_placement: crate::sim::house_tracking::PhobosPlacement,
    /// Phobos `TechnoExt::WHAnimRemainingCreationInterval`: shared by every interval-bearing; native notes: docs/zh-CN/game-entity-native-notes.md §wh_anim_remaining_creation_interval
    #[cfg(feature = "phobos")]
    #[serde(default)]
    pub(crate) wh_anim_remaining_creation_interval:
        crate::sim::warhead_anim::TechnoWarheadAnimInterval,
    /// The raw signed type `Sight=`, a [`SightFacts`] that `sim::vision` owns; native notes: docs/zh-CN/game-entity-native-notes.md §sight
    pub(crate) sight: crate::sim::vision::SightFacts,
    /// Foot65C/664 high-flying sight refresh timer, virtualized per viewer; native notes: docs/zh-CN/game-entity-native-notes.md §sight_refresh_timers
    pub(crate) sight_refresh_timers: crate::sim::vision::SightRefreshTimers,
    // --- Bool markers (were zero-size ECS components) ---
    /// IsSelected (`ObjectClass+0x83`), a [`Selection`] that the Select and Deselect owners; native notes: docs/zh-CN/game-entity-native-notes.md §selection
    pub selection: crate::sim::world::Selection,
    /// IsInLogic (`ObjectClass+0x98`), a [`LogicMembership`] that `world::logic_vector` owns; native notes: docs/zh-CN/game-entity-native-notes.md §in_logic_vector
    #[serde(skip)]
    pub in_logic_vector: crate::sim::world::LogicMembership,
    /// Techno `+0x3D4`, a [`MissionOnly`] that `sim::aircraft` owns; native notes: docs/zh-CN/game-entity-native-notes.md §mission_only
    #[serde(default)]
    pub mission_only: crate::sim::aircraft::MissionOnly,
    /// Foot `+0x424` IsOnCarryall, an [`OnCarryall`] that `sim::aircraft::carryall` owns; native notes: docs/zh-CN/game-entity-native-notes.md §on_carryall
    #[serde(default)]
    pub(crate) on_carryall: crate::sim::aircraft::carryall::OnCarryall,
    /// The type facts the removal paths read (Limbo's dirty-rect branch and `Occupier=`), a; native notes: docs/zh-CN/game-entity-native-notes.md §removal_facts
    #[serde(default)]
    pub(crate) removal_facts: crate::sim::world::RemovalFacts,
    /// The kill credit and the closed-record guard, a [`KillRecord`] that; native notes: docs/zh-CN/game-entity-native-notes.md §kill_record
    #[serde(default)]
    pub(crate) kill_record: crate::sim::combat::KillRecord,
    /// Techno's runtime accepted candidate/score pairs and fired history; native notes: docs/zh-CN/game-entity-native-notes.md §distributed_fire
    #[serde(default)]
    distributed_fire: distributed_fire::DistributedFireState,

    /// Foot+5DC, retained across mission changes and swizzled by native Load.
    #[serde(default)]
    pub(crate) patrol_post: crate::sim::world::PatrolPost,
    /// The drop's and the Chrono Warp's kill credit (Techno `+0x427`, `+0x428`, `+0x42C`), a; native notes: docs/zh-CN/game-entity-native-notes.md §drop_credit
    #[serde(default)]
    pub(crate) drop_credit: crate::sim::locomotor_lift::DropCredit,
    /// Techno+0x1F8, a [`SetterForceReassign`] that `movement::track_path` owns; native notes: docs/zh-CN/game-entity-native-notes.md §setter_force_reassign
    #[serde(default)]
    pub(crate) setter_force_reassign: crate::sim::movement::SetterForceReassign,
    /// Techno+0x284, a [`ChronoWarpDelay`] that `movement::teleport_movement` owns; native notes: docs/zh-CN/game-entity-native-notes.md §chrono_warp_delay
    #[serde(default)]
    pub(crate) chrono_warp_delay: crate::sim::movement::teleport_movement::ChronoWarpDelay,
    /// The current weapon and turret (`TechnoClass+0x138`, `+0x124`) and the charge turret's; native notes: docs/zh-CN/game-entity-native-notes.md §turret_selection
    turret_selection: gunner::TurretSelection,
    /// RadioClass-style live contacts for this entity, stored as stable IDs; native notes: docs/zh-CN/game-entity-native-notes.md §radio_contacts
    #[serde(default)]
    pub radio_contacts: Contacts,
    /// The tether latch (`TechnoClass+0x418`), a [`Tether`] that `sim::radio` owns; native notes: docs/zh-CN/game-entity-native-notes.md §tether
    #[serde(default)]
    pub tether: crate::sim::radio::Tether,
    /// The computer's sale and repair inputs (`TechnoClass+0x3D1`, `BuildingClass+0x6DC`; native notes: docs/zh-CN/game-entity-native-notes.md §ai_sell_repair
    #[serde(default)]
    pub(crate) ai_sell_repair: crate::sim::production::AiSellRepair,
    /// Techno `+0x4F8`, a [`DeployVoiceSuppression`] that `world::selection_voice` owns; native notes: docs/zh-CN/game-entity-native-notes.md §suppress_deploy_voice
    #[serde(default)]
    pub suppress_deploy_voice: crate::sim::world::DeployVoiceSuppression,
    /// The rearm countdown (`TechnoClass+0x2EC`), a [`RearmTimer`] whose writers `combat::rof`; native notes: docs/zh-CN/game-entity-native-notes.md §rearm_timer
    #[serde(default)]
    pub rearm_timer: crate::sim::combat::rof::RearmTimer,
    /// The radar combat flash countdown (`TechnoClass+0x174`); native notes: docs/zh-CN/game-entity-native-notes.md §radar_combat_flash
    #[serde(default)]
    pub radar_combat_flash: crate::sim::timer::CdTimer,
    /// Techno+3B8 burst and +43C radial launch indices, owned by `combat::burst`; native notes: docs/zh-CN/game-entity-native-notes.md §weapon_burst
    #[serde(default)]
    pub(crate) weapon_burst: crate::sim::combat::burst::WeaponBurst,
    /// Foot+68E automatic charging-target intent, owned by `sim::tesla_charging`.
    #[serde(default)]
    pub(crate) tesla_charger: crate::sim::tesla_charging::TeslaCharger,
    /// Runtime-only Foot bridge mismatch latch (`FootClass+0x68b` in YR).
    #[serde(default)]
    pub(crate) runtime_bridge_transition:
        crate::sim::movement::movement_bridge::RuntimeBridgeTransitionState,
    /// The slave side of `SlaveManagerClass`: the master whose manager holds this slave; native notes: docs/zh-CN/game-entity-native-notes.md §slave
    #[serde(default)]
    pub slave: crate::sim::slave_manager::SlaveLink,
    /// The Foot's MegaMission order, the attack-move (`FootClass +0x5C4..+0x5D1`), owned by; native notes: docs/zh-CN/game-entity-native-notes.md §mega_mission
    #[serde(default)]
    pub(crate) mega_mission: crate::sim::mission::mega_mission::MegaMission,
    /// Core disguise identity, timestamp, and reveal tuple, owned by `cloak_disguise`; native notes: docs/zh-CN/game-entity-native-notes.md §disguise
    #[serde(default)]
    pub disguise: Option<DisguiseRuntime>,
    /// A spawned child's SpawnOwner (`TechnoClass+0x2D4`), a [`SpawnOwner`] that; native notes: docs/zh-CN/game-entity-native-notes.md §spawn_owner_id
    #[serde(default)]
    pub spawn_owner_id: crate::sim::spawn_manager::SpawnOwner,
    /// Techno+294 owned manager or borrowed plane/building link; native notes: docs/zh-CN/game-entity-native-notes.md §airstrike
    #[serde(default)]
    pub airstrike: crate::sim::airstrike::AirstrikeState,
    /// The victim side of mind control (`TechnoClass+0x2C0` MindControlledBy, `+0x2C8` the; native notes: docs/zh-CN/game-entity-native-notes.md §mind_control
    #[serde(default)]
    pub mind_control: crate::sim::capture_manager::MindControlLink,
    /// Foot `+0x68F..+0x691`, cleared by the Foot constructor (`0x004D33D2..0x004D33DE`) and; native notes: docs/zh-CN/game-entity-native-notes.md §building_entry
    #[serde(default)]
    pub(crate) building_entry: crate::sim::building_entry::BuildingEntryLatches,
    /// Shared signed Techno+0x2FC, with aircraft release/dock state where applicable; native notes: docs/zh-CN/game-entity-native-notes.md §ammo
    ammo: Option<TechnoAmmo>,
    /// Techno+1FC/+204, constructed running at (binary frame,0) by TechnoClass6F2CE7..6F2CF3; native notes: docs/zh-CN/game-entity-native-notes.md §ammo_reload_timer
    ammo_reload_timer: crate::sim::timer::CdTimer,
    /// The spot an infantryman holds in its cell, an [`InfantrySpot`] cache that; native notes: docs/zh-CN/game-entity-native-notes.md §sub_cell
    pub(crate) sub_cell: crate::sim::movement::foot_mark::InfantrySpot,
    /// `Crushable=` and `DeployedCrushable=`, a [`CrushableFacts`] that construction stamps; native notes: docs/zh-CN/game-entity-native-notes.md §crushable_facts
    pub(crate) crushable_facts: crate::sim::world::CrushableFacts,
    /// Techno `+0x2A4`, a [`CrushImmunity`] that `sim::deploy` owns; native notes: docs/zh-CN/game-entity-native-notes.md §native_crush_immunity
    #[serde(default)]
    pub(crate) native_crush_immunity: crate::sim::deploy::CrushImmunity,
    /// The image a harvester shows while it unloads, an [`UnloadImage`] that; native notes: docs/zh-CN/game-entity-native-notes.md §display_type_override
    pub display_type_override: crate::sim::miner::UnloadImage,
    /// Techno `+0x338`, a [`CapturedInfantryType`] that `world::world_orders` owns; native notes: docs/zh-CN/game-entity-native-notes.md §capture_infantry_type_index
    pub(crate) capture_infantry_type_index: crate::sim::world::CapturedInfantryType,
    /// A Unit's `IdleWanderDirection` (`+0x6D4`), an [`IdleWander`] that `sim::visceroid` owns; native notes: docs/zh-CN/game-entity-native-notes.md §idle_wander
    #[serde(default)]
    pub(crate) idle_wander: crate::sim::visceroid::IdleWander,
    /// Infantry+6D9, initialized clear at517A98; native notes: docs/zh-CN/game-entity-native-notes.md §nominal_survivor
    #[serde(default)]
    nominal_survivor: bool,
    /// The deploy animation (`TechnoClass+0x130`) and Jumpjet landing request (`+0x134`), a; native notes: docs/zh-CN/game-entity-native-notes.md §deploy_attachment
    deploy_attachment: simple_deploy::DeployAttachment,
    /// Unit+0x68C: runtime Deploy continuation, not the type's DeployToFire; native notes: docs/zh-CN/game-entity-native-notes.md §mcv_deploy_pending
    #[serde(default)]
    pub(crate) mcv_deploy_pending: crate::sim::mcv_deploy::DeployContinuation,
    /// Foot `+0x688`, a [`RetargetAfterStop`] that `combat::greatest_threat` owns; native notes: docs/zh-CN/game-entity-native-notes.md §foot_retarget_after_stop
    #[serde(default)]
    pub(crate) foot_retarget_after_stop: crate::sim::combat::greatest_threat::RetargetAfterStop,
    /// SuspendedTarCom (`TechnoClass+0x2B8`), a [`SuspendedTarget`] that `mission::authority`; native notes: docs/zh-CN/game-entity-native-notes.md §suspended_attack_target
    pub suspended_attack_target: crate::sim::mission::authority::SuspendedTarget,
    /// Active House/base-defence recruitment, archive and attacker-cooldown bytes; native notes: docs/zh-CN/game-entity-native-notes.md §base_defense_response
    #[serde(default)]
    pub(crate) base_defense_response: BaseDefenseResponseState,
    /// The actual Spark system link (`TechnoClass+0x308`), shared by FireAt and Cyborg AI; native notes: docs/zh-CN/game-entity-native-notes.md §spark_particle_system
    #[serde(default)]
    pub(crate) spark_particle_system: crate::sim::particles::spawn::AttachedParticleSystem,
    /// The Fire system link (`TechnoClass+0x304`) FireAt's `UseFireParticles` arm creates; native notes: docs/zh-CN/game-entity-native-notes.md §fire_particle_system
    #[serde(default)]
    pub(crate) fire_particle_system: crate::sim::particles::spawn::AttachedParticleSystem,
    /// The Railgun system link (`TechnoClass+0x314`) FireAt's `IsRailgun` arm creates; native notes: docs/zh-CN/game-entity-native-notes.md §railgun_particle_system
    #[serde(default)]
    pub(crate) railgun_particle_system: crate::sim::particles::spawn::AttachedParticleSystem,
    /// The damage-Smoke system handle (`TechnoClass+0x310`), a [`DamageSmoke`] that; native notes: docs/zh-CN/game-entity-native-notes.md §damage_smoke_system_id
    #[serde(default)]
    pub damage_smoke_system_id: crate::sim::particles::spawn::DamageSmoke,
    /// The passengers a transport's Unload keeps aboard (`UnitClass+0x6E4`), an [`UnloadKeep`]; native notes: docs/zh-CN/game-entity-native-notes.md §transport_unload_keep_count
    #[serde(default)]
    pub(crate) transport_unload_keep_count: crate::sim::transport_unload::UnloadKeep,
    /// The Ares 3.0 TechnoExt and BuildingExt state, an [`AresPart`] kept out of line and only; native notes: docs/zh-CN/game-entity-native-notes.md §ares
    #[serde(default)]
    pub(crate) ares: Sparse<AresPart>,
}

/// The Ares 3.0 extension state of an object (its TechnoExt and BuildingExt fields); native notes: docs/zh-CN/game-entity-native-notes.md §arespart
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresPart {
    /// Ares builtin attachments: ordered instance vector, owned by attach_effect.
    #[serde(default)]
    attach_effects: attach_effect::AttachEffects,
    /// Ares100460A0's derived `Techno+0x160` and `+0x158`, while the attachments make them; native notes: docs/zh-CN/game-entity-native-notes.md §attached_firepower
    #[serde(default)]
    attached_firepower: Option<crate::util::native_x87::NativeF64Bits>,
    #[serde(default)]
    attached_armor: Option<crate::util::native_x87::NativeF64Bits>,
    /// Ares100460A0's derived Foot `+0x580`, likewise against the Ext+90 baseline; native notes: docs/zh-CN/game-entity-native-notes.md §attached_speed
    #[serde(default)]
    attached_speed: Option<crate::util::native_x87::NativeF64Bits>,
    /// Ares RecalculateStats1004617D/1004613B ORs descriptor+38 into the raw cloak capability; native notes: docs/zh-CN/game-entity-native-notes.md §attached_cloak
    #[serde(default)]
    attached_cloak: bool,
    /// Ares BuildingExt+0x50 `SecretLab_Placed` (constructor false): the lab's UpdateSecretLab; native notes: docs/zh-CN/game-entity-native-notes.md §ares_secret_lab_placed
    #[serde(default)]
    ares_secret_lab_placed: bool,
    /// Ares3.0 TechnoExt+40, initialized by1004A776..1004A791 and transferred by10045B54; native notes: docs/zh-CN/game-entity-native-notes.md §original_factory_country
    original_factory_country: Option<crate::rules::ruleset::CountryIdx>,
    /// Ares3.0 TechnoExt+8 `idxSlot_Wave`: the weapon index (a BYTE) of the last wave this; native notes: docs/zh-CN/game-entity-native-notes.md §ares_wave_weapon_slot
    #[serde(default)]
    ares_wave_weapon_slot: u8,
    /// A building's Ares Prism network (BuildingExt `+0x10`), an [`AresPrismForwarding`] that; native notes: docs/zh-CN/game-entity-native-notes.md §ares_prism
    #[serde(default)]
    pub(crate) ares_prism: crate::sim::world::AresPrismForwarding,
    /// An Ares chronoshifted building (BeingWarpedOut `+0x270` with BuildingExt; native notes: docs/zh-CN/game-entity-native-notes.md §ares_chronoshifting
    #[serde(default)]
    ares_chronoshifting: bool,
    /// The DropPod locomotor an Ares DropPod launch gives a Foot (TechnoExt::CreateWithDroppod; native notes: docs/zh-CN/game-entity-native-notes.md §ares_drop_pod
    #[serde(default)]
    ares_drop_pod: Option<crate::sim::superweapon::drop_pod::DropPodFlight>,
    /// Ares 3.0 TechnoExt `AltOccupation` (`+0x99`, set at `+0x9A`): whether a Unit's last raw; native notes: docs/zh-CN/game-entity-native-notes.md §ares_alt_occupation
    #[serde(default)]
    ares_alt_occupation: Option<bool>,
    /// Ares TechnoExt+1C PoweredUnitClass of a `PoweredBy=` type, owned by `sim::powered_by`; native notes: docs/zh-CN/game-entity-native-notes.md §powered_by
    #[serde(default)]
    pub(crate) powered_by: Option<crate::sim::powered_by::PoweredBySource>,
    /// Ares TechnoExt+18 JammerClass and BuildingExt+40 RegisteredJammers, owned by; native notes: docs/zh-CN/game-entity-native-notes.md §radar_jam
    #[serde(default)]
    pub(crate) radar_jam: crate::sim::radar_jammer::RadarJamState,
    /// Ares BuildingExt+4C SensorArrayActiveCounter, owned by `sim::sensor_lifecycle`; native notes: docs/zh-CN/game-entity-native-notes.md §sensor_array_counter
    #[serde(default)]
    pub(crate) sensor_array_counter: crate::sim::sensor_lifecycle::SensorArrayCounter,
    /// Ares BuildingExt DockReloadTimers, owned by `sim::docking::airfield_reload`; native notes: docs/zh-CN/game-entity-native-notes.md §ares_dock_reload_timers
    #[serde(default)]
    pub(crate) ares_dock_reload_timers: crate::sim::docking::airfield_reload::DockReloadTimers,
    /// A firestorm wall section's FirestormWallFrame (Building+0x61C), owned by; native notes: docs/zh-CN/game-entity-native-notes.md §ares_firestorm_wall
    #[serde(default)]
    pub(crate) ares_firestorm_wall: crate::sim::ares_firestorm::FirestormWallFrame,
    /// Ares TechnoExt+0x44 SonarTimer (constructor stopped): while it runs, CloakDisallowed; native notes: docs/zh-CN/game-entity-native-notes.md §sonar_timer
    #[serde(default)]
    pub(crate) sonar_timer: crate::sim::timer::CdTimer,
    #[serde(default)]
    pub(crate) vehicle_driver: crate::sim::vehicle_theft::VehicleDriverState,
    /// Ares TechnoExt+A8/AC, owned by sim::bounty; presentation only.
    #[serde(default)]
    pub(crate) bounty_display: crate::sim::bounty::BountyDisplayState,
    /// Ares TechnoExt+50 DisableWeaponTimer (allocator 10042CA0: StartTime -1, TimeLeft 0); native notes: docs/zh-CN/game-entity-native-notes.md §ares_disable_weapons
    #[serde(default)]
    pub(crate) ares_disable_weapons: crate::sim::timer::CdTimer,
    /// Ares TechnoExt+0x5C SelfHealingCombatTimer (StartTime -1, TimeLeft 0); native notes: docs/zh-CN/game-entity-native-notes.md §ares_self_heal_combat
    #[serde(default)]
    pub(crate) ares_self_heal_combat: crate::sim::timer::CdTimer,
    /// A building's DisplayProductionTo (`BuildingClass+0x210`), which only Ares writes: a; native notes: docs/zh-CN/game-entity-native-notes.md §display_production_to
    #[serde(default)]
    pub(crate) display_production_to: crate::sim::spy_infiltration::DisplayProductionTo,
    /// A building's Ares `OwnerBeforeRaid` (BuildingExt `+0x8`), a [`RaidState`] that; native notes: docs/zh-CN/game-entity-native-notes.md §ares_raid
    #[serde(default)]
    pub(crate) ares_raid: crate::sim::ares_garrison::RaidState,
    /// The Ares TechnoExt `PayloadCreated` (`+0x9E`), an [`InitialPayloadState`] that; native notes: docs/zh-CN/game-entity-native-notes.md §ares_initial_payload
    #[serde(default)]
    pub(crate) ares_initial_payload: crate::sim::ares_transports::InitialPayloadState,
    /// Ares BuildingExt CashUpgradeTimers (`+0x54`, `+0x60`, `+0x6C`): one per upgrade slot; native notes: docs/zh-CN/game-entity-native-notes.md §cash_upgrade_timers
    #[serde(default)]
    pub(crate) cash_upgrade_timers: [crate::sim::timer::CdTimer; 3],
    /// The type's Ares `FactoryPlant.Multiplier` when it is not 1.0, retained beside the; native notes: docs/zh-CN/game-entity-native-notes.md §factory_plant_multiplier
    #[serde(default)]
    pub(crate) factory_plant_multiplier: Option<crate::util::native_x87::NativeF64Bits>,
}

impl crate::util::sparse::SparseDefault for AresPart {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<AresPart> = std::sync::LazyLock::new(AresPart::default);
        &DEFAULT
    }
}

mod behind_indicator;
mod construction_stage;
mod gunner;
mod simple_deploy;
mod voxel_recoil;

#[cfg(test)]
#[test]
fn a_stock_game_rejects_saved_delivery_base_override_and_keeps_base_space() {
    let mut entity = GameEntity::test_default_of_category(
        1,
        "YARD",
        "Americans",
        20,
        20,
        EntityCategory::Structure,
    );
    assert!(entity.validate_ares_compatibility(false).is_ok());
    assert!(entity.unit_delivery_provides_base_space());
    entity.unit_delivery_no_base = true;
    assert_eq!(
        entity.validate_ares_compatibility(false),
        Err("delivery base overrides require a game Ares plays in")
    );
}

impl GameEntity {
    /// Stamp the module bits from the object's declaration (§2.5.5).
    ///
    /// `object` is the type this entity carries now: construction passes it, and a
    /// type conversion passes the destination, because that is when the declared
    /// set changes.
    pub(crate) fn sync_module_bits(
        &mut self,
        object: Option<&crate::rules::object_type::ObjectType>,
        catalog: &external_modules::ModuleCatalog,
    ) {
        let bits = external_modules::declared_bits(object, self, catalog);
        // §2.5.5 gate at the only write point: a bit must name a row of this
        // match's table. The frame-end check closes the other direction (row
        // without its bit).
        let mut hosted = bits;
        hosted.mask_to_registry(catalog.registry());
        debug_assert_eq!(
            hosted,
            bits,
            "entity {} was stamped with a module bit this match does not host",
            self.stable_id()
        );
        self.modules = bits;
    }

    /// Record that `module`'s row is installed (`true`) or gone (`false`) (§2.5.5).
    ///
    /// [`Self::sync_module_bits`] writes the whole mask from the declaration at a
    /// stamp; every installer that runs after a stamp names its bit through here,
    /// so a runtime bit write has one path. The bit must still name a row of this
    /// match's table, and the stamp plus the frame-end gate refuse one that does not.
    pub(crate) fn note_module(
        &mut self,
        module: crate::sim::entity_layout::BuiltinModule,
        installed: bool,
    ) {
        if installed {
            self.modules.insert(module.index());
        } else {
            self.modules.remove(module.index());
        }
    }

    /// Install the constructor/unlimbo cloak row and record its module bit.
    ///
    /// A grant is an installation: [`Self::modules`] bits mean
    /// declared-or-installed, and the frame-end gate (§2.5.5) refuses a row whose
    /// bit is missing. The construction stamp runs before Unlimbo installs this
    /// row, so the row's installer is the one that names the bit.
    pub(crate) fn install_cloak(&mut self, current_frame: i32, fully_cloaked: bool) {
        crate::sim::cloak_disguise::CloakRuntime::install(
            &mut self.cloak,
            current_frame,
            fully_cloaked,
        );
        self.note_module(crate::sim::entity_layout::BuiltinModule::Cloak, true);
    }

    /// The cloak AI's install for a row gained after construction (rank, crate or
    /// Ares attached effect), recorded in [`Self::modules`] like [`Self::install_cloak`].
    pub(crate) fn install_cloak_if_absent(&mut self, current_frame: i32) {
        crate::sim::cloak_disguise::CloakRuntime::install_if_absent(&mut self.cloak, current_frame);
        self.note_module(crate::sim::entity_layout::BuiltinModule::Cloak, true);
    }

    /// Read-only Phobos shield state for presentation; native notes: docs/zh-CN/game-entity-native-notes.md §shield
    #[cfg(feature = "phobos")]
    pub fn shield(&self) -> Option<&crate::sim::shield::ShieldState> {
        self.seldom.shield.as_ref()
    }

    /// Infantry+6D9: building survivor identity, not Type.Nominal; native notes: docs/zh-CN/game-entity-native-notes.md §is_nominal_survivor
    pub fn is_nominal_survivor(&self) -> bool {
        self.seldom.nominal_survivor
    }

    /// The two building crew producers' stores443127 and44A747.
    pub(crate) fn mark_nominal_survivor(&mut self) {
        debug_assert_eq!(self.category, EntityCategory::Infantry);
        self.seldom.nominal_survivor = true;
    }

    /// Whether an Ares ChronoWarp holds this building warped out; native notes: docs/zh-CN/game-entity-native-notes.md §ares_chronoshifting_1
    pub(crate) fn ares_chronoshifting(&self) -> bool {
        self.seldom.ares.ares_chronoshifting
    }

    /// The ChronoWarp's Building arm (Ares 3.0 `1006F4D0`) warps it out.
    pub(crate) fn begin_ares_chronoshift(&mut self) {
        self.seldom.ares.ares_chronoshifting = true;
    }

    /// ChronoWarpStateMachine::Update (Ares 3.0 `10070230`) puts it back.
    pub(crate) fn end_ares_chronoshift(&mut self) {
        self.seldom.ares.ares_chronoshifting = false;
    }

    /// The DropPod locomotor carrying this Foot, if any.
    pub(crate) fn ares_drop_pod(&self) -> Option<crate::sim::superweapon::drop_pod::DropPodFlight> {
        self.seldom.ares.ares_drop_pod
    }

    /// LocomotionClass::ChangeLocomotorTo(DropPod) (`10044083..100440FA`): a fresh DropPod; native notes: docs/zh-CN/game-entity-native-notes.md §begin_ares_drop_pod
    pub(crate) fn begin_ares_drop_pod(&mut self) {
        self.seldom.ares.ares_drop_pod = Some(Default::default());
    }

    /// The DropPod locomotor's own fields, for its Move_To.
    pub(crate) fn ares_drop_pod_mut(
        &mut self,
    ) -> Option<&mut crate::sim::superweapon::drop_pod::DropPodFlight> {
        self.seldom.ares.ares_drop_pod.as_mut()
    }

    /// The landed pod's End_Piggyback (`0x004B5CEE`): the Foot's own locomotor is current; native notes: docs/zh-CN/game-entity-native-notes.md §end_ares_drop_pod
    pub(crate) fn end_ares_drop_pod(&mut self) {
        self.seldom.ares.ares_drop_pod = None;
    }

    /// The plane this Unit's last raw mark chose (TechnoExt `AltOccupation`), `true` for the; native notes: docs/zh-CN/game-entity-native-notes.md §ares_alt_occupation_1
    pub(crate) fn ares_alt_occupation(&self) -> Option<bool> {
        self.seldom.ares.ares_alt_occupation
    }

    /// A raw mark (vt+0xF0) records the plane it chose.
    pub(crate) fn mark_ares_alt_occupation(&mut self, on_deck: bool) {
        self.seldom.ares.ares_alt_occupation = Some(on_deck);
    }

    /// The unmark reads the recorded plane and forgets it.
    pub(crate) fn take_ares_alt_occupation(&mut self) -> Option<bool> {
        self.seldom.ares.ares_alt_occupation.take()
    }

    /// Ares PlaceUnits' (10075A60) `Deliver.BaseNormal=no` mark; native notes: docs/zh-CN/game-entity-native-notes.md §set_unit_delivery_base_normal
    pub(crate) fn set_unit_delivery_base_normal(&mut self, base_normal: bool) {
        self.unit_delivery_no_base = self.category() == EntityCategory::Structure && !base_normal;
    }

    pub(crate) fn ares_super_weapon(&self) -> Option<crate::sim::hunter_seeker::AttachedSuper> {
        self.ares_super_weapon
    }

    /// Install the attached-super row and record its module bit (§2.5.5).
    ///
    /// Like the cloak row, this row lands after the construction stamp, so its
    /// installer names the bit.
    pub(crate) fn set_ares_super_weapon(
        &mut self,
        origin: crate::sim::hunter_seeker::AttachedSuper,
    ) {
        self.ares_super_weapon = Some(origin);
        self.note_module(crate::sim::entity_layout::BuiltinModule::AresSuper, true);
    }

    pub(crate) fn ares_super_target(&self) -> Option<(u16, u16)> {
        self.ares_super_target
    }

    /// SW_EMPulse::Activate's two stores (10071245..1007126C).
    pub(crate) fn attach_ares_super_target(
        &mut self,
        origin: crate::sim::hunter_seeker::AttachedSuper,
        target: Option<(u16, u16)>,
    ) {
        self.ares_super_weapon = Some(origin);
        self.ares_super_target = target;
        self.note_module(crate::sim::entity_layout::BuiltinModule::AresSuper, true);
    }

    /// Saved extension effects must be admitted by the game that resumes them: a game Ares; native notes: docs/zh-CN/game-entity-native-notes.md §validate_ares_compatibility
    pub(crate) fn validate_ares_compatibility(&self, ares: bool) -> Result<(), &'static str> {
        if !ares && self.unit_delivery_no_base {
            return Err("delivery base overrides require a game Ares plays in");
        }
        if !ares && (self.ares_super_weapon.is_some() || self.ares_super_target.is_some()) {
            return Err("attached superweapons require a game Ares plays in");
        }
        Ok(())
    }

    pub(crate) fn unit_delivery_provides_base_space(&self) -> bool {
        !self.unit_delivery_no_base
    }

    /// Infantry519524/51958A and Unit73CEF3 subtract Foot+6B4 in DrawIt.
    pub fn ion_blast_lift_pixels(&self) -> i8 {
        self.ion_blast_lift
    }

    /// IonBlast (`0x0053CF7F`) stores the ripple's signed pixel lift.
    pub(crate) fn lift_by_ion_blast(&mut self, pixels: i8) {
        self.ion_blast_lift = pixels;
    }

    /// FootAI (`0x004DAECA`) clears the transient draw lift.
    pub(crate) fn clear_ion_blast_lift(&mut self) {
        self.ion_blast_lift = 0;
    }

    /// Retained scoring and house-count inputs for this actor's type.
    pub(in crate::sim) fn tracking_facts(&self) -> &crate::sim::house_tracking::TrackingFacts {
        &self.seldom.tracking_facts
    }

    /// The lifecycle and scoring paths read these inputs without a RuleSet; native notes: docs/zh-CN/game-entity-native-notes.md §stamp_scoring_flags
    pub(in crate::sim) fn stamp_scoring_flags(
        &mut self,
        _: crate::sim::world::TypeProjectionWrite,
        object: Option<&crate::rules::object_type::ObjectType>,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        self.seldom.tracking_facts =
            crate::sim::house_tracking::TrackingFacts::of(self.category(), object, rules);
        if let Some(multiplier) =
            crate::sim::house_tracking::retained_plant_multiplier(self.category(), object, rules)
        {
            self.seldom.ares.factory_plant_multiplier = Some(multiplier);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::sim) fn tracking_facts_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::house_tracking::TrackingFacts {
        &mut self.seldom.tracking_facts
    }

    /// The infantry house-total latches (`Techno+0x438/+0x439`); native notes: docs/zh-CN/game-entity-native-notes.md §house_tracking_latches_1
    pub(crate) fn house_tracking_latches(
        &self,
    ) -> crate::sim::house_tracking::InfantryTrackingLatches {
        self.seldom.house_tracking_latches
    }

    pub(super) fn house_tracking_latches_mut(
        &mut self,
        _: crate::sim::house_tracking::TrackingWrite,
    ) -> &mut crate::sim::house_tracking::InfantryTrackingLatches {
        &mut self.seldom.house_tracking_latches
    }

    /// The shared signed Techno ammo, including negative/unlimited counts.
    pub fn ammo(&self) -> Option<&TechnoAmmo> {
        self.seldom.ammo.as_ref()
    }

    /// Mutations remain on the shared ammo owner, rather than a caller's copy.
    pub(crate) fn ammo_mut(&mut self) -> Option<&mut TechnoAmmo> {
        self.seldom.ammo.as_mut()
    }

    /// Building442C81, Unit735592, Infantry517D69 and Aircraft414033 writes.
    pub(crate) fn initialize_ammo_from_type(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
    ) {
        self.seldom.ammo = Some(TechnoAmmo::from_type(object));
    }

    /// The authoritative Techno reload clock, preserved verbatim in saves.
    pub fn ammo_reload_timer(&self) -> crate::sim::timer::CdTimer {
        self.seldom.ammo_reload_timer
    }

    /// Ares BuildingClass_FireLaser (10016490) starts this clock (YRpp's `ReloadTimer`; native notes: docs/zh-CN/game-entity-native-notes.md §start_prism_support_downtime
    pub(crate) fn start_prism_support_downtime(&mut self, now: i32, duration: i32) {
        self.seldom.ammo_reload_timer.start(now, duration);
    }

    /// Techno ReceiveDamage701ADB..701B62, after the early immunity gates and before the; native notes: docs/zh-CN/game-entity-native-notes.md §reduce_ammo_for_damage
    pub(crate) fn reduce_ammo_for_damage(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
        damage: i32,
        now: i32,
    ) {
        if !object.damage_reduces_readiness {
            return;
        }
        if let Some(ammo) = self.ammo_mut() {
            ammo.reduce_readiness(
                damage,
                object.strength,
                object.ammo,
                object.readiness_reduction_multiplier,
            );
            self.start_reloading_ammo(object, now);
        }
    }

    /// TechnoClass::StartReloading6FB080: current type/count, signed raw frames and wrapping; native notes: docs/zh-CN/game-entity-native-notes.md §start_reloading_ammo
    pub(crate) fn start_reloading_ammo(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
    ) {
        let Some(ammo) = self.ammo() else {
            return;
        };
        let current = ammo.current();
        if current >= object.ammo {
            return;
        }
        let duration = if current == 0 && object.empty_reload != -1 {
            object.empty_reload
        } else {
            let quotient = if object.pip_wrap() == 0 {
                1
            } else {
                // IDIV's signed quotient, truncated toward zero. Native
                // faults on the one overflowing pair (Ammo=-2147483648 with
                // PipWrap=-1); outside data never stops the game, so that
                // pair wraps to i32::MIN instead.
                current.wrapping_div(object.pip_wrap())
            };
            object.reload.wrapping_add(
                object
                    .reload_increment
                    .wrapping_mul(quotient)
                    .wrapping_mul(quotient),
            )
        };
        self.seldom.ammo_reload_timer.start(now, duration);
    }

    /// UnitClass::Reload736CA0, reached at UnitAI736689 only; native notes: docs/zh-CN/game-entity-native-notes.md §reload_unit_ammo
    pub(crate) fn reload_unit_ammo(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
        ares: bool,
    ) -> Result<(), String> {
        if !object.mobile_fire {
            let moving = crate::sim::movement::motion_query::is_moving(self).ok_or_else(|| {
                "Unit Reload736CA0 requires ILocomotion+10 (E_POINTER)".to_owned()
            })?;
            let remaining = self.seldom.ammo_reload_timer.remaining(now);
            if moving && remaining > 0 {
                self.seldom
                    .ammo_reload_timer
                    .start(now, remaining.wrapping_add(1));
            }
        }
        self.reload_techno_ammo(object, now, ares);
        Ok(())
    }

    /// Whether [`Self::reload_unit_ammo`] can change anything at `now`, or answers its; native notes: docs/zh-CN/game-entity-native-notes.md §reload_unit_ammo_writes
    pub(crate) fn reload_unit_ammo_writes(
        &self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
    ) -> bool {
        (!object.mobile_fire
            && crate::sim::movement::motion_query::is_moving(self)
                .is_none_or(|moving| moving && self.seldom.ammo_reload_timer.remaining(now) > 0))
            || self.techno_ammo_reloads(object, now)
    }

    /// Whether [`Self::reload_techno_ammo`] reloads a round at `now`.
    fn techno_ammo_reloads(
        &self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
    ) -> bool {
        object.ammo != -1
            && self.ammo().is_some_and(|ammo| ammo.current() < object.ammo)
            && self.seldom.ammo_reload_timer.remaining(now) == 0
    }

    /// gamemd.exe TechnoClass::Reload0x006FB010, shared by Unit's override and Ares; native notes: docs/zh-CN/game-entity-native-notes.md §reload_techno_ammo
    pub(crate) fn reload_techno_ammo(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
        ares: bool,
    ) {
        if self.techno_ammo_reloads(object, now) {
            let ammo = self.ammo_mut().unwrap();
            if ares {
                ammo.reload_rounds(
                    object.techno_combat().ammo().reload_amount(ammo.current()),
                    object.ammo,
                );
            } else {
                ammo.reload_round();
            }
            // Foot/Unit Mark(2)4D3780 returns immediately, before any
            // callback or spatial write. No redraw event is synthesized.
            self.start_reloading_ammo(object, now);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_ammo_for_test(&mut self, ammo: Option<TechnoAmmo>) {
        self.seldom.ammo = ammo;
    }

    /// Techno+0x284, the Chronosphere warp-in's frames.
    pub(crate) fn chrono_warp_delay(&self) -> i32 {
        self.seldom.chrono_warp_delay.get()
    }

    /// A fixture's delay.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_chrono_warp_delay(&mut self, frames: i32) {
        self.seldom.chrono_warp_delay.store(frames);
    }
}

impl GameEntity {
    /// Native703860 base decision through the shared cloak owner; native notes: docs/zh-CN/game-entity-native-notes.md §visual_character
    pub fn visual_character(
        &self,
        cloaking_stages: i32,
        invisible: bool,
        owned_by_current_house: bool,
        query: crate::sim::cloak_disguise::VisualCharacterQuery,
    ) -> u8 {
        // FootClass::VisualCharacter (`0x004DA4E0`) takes a nonzero answer of
        // the locomotor's first: Tunnel's (`0x007291D0`) is Ripple (4), or
        // Hidden (5) for a forced query, while it travels underground.
        if self
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.tunnel_runtime())
            .is_some_and(crate::sim::movement::tunnel_movement::TunnelRuntime::underground)
        {
            return 4 + u8::from(query.forced());
        }
        let stage = self.building_cloak_stage();
        if stage != 0 {
            return crate::sim::cloak_disguise::building_stage_visual_character(
                stage,
                owned_by_current_house,
                true,
                query,
            );
        }
        let (state, progress) = self
            .cloak
            .as_ref()
            .map_or((0, 0), |c| (c.state(), c.depth() as i32));
        crate::sim::cloak_disguise::visual_character(
            state,
            progress,
            cloaking_stages,
            invisible,
            self.category == EntityCategory::Structure,
            owned_by_current_house,
            true,
            query,
        )
    }

    /// A Building's fade stage, `BuildingClass+0x6ED` (0 opaque, 15 faded out); native notes: docs/zh-CN/game-entity-native-notes.md §building_cloak_stage
    pub fn building_cloak_stage(&self) -> u8 {
        self.cloak
            .as_deref()
            .map_or(0, crate::sim::cloak_disguise::CloakRuntime::building_stage)
    }

    pub(crate) fn door_phase(&self) -> crate::sim::door::DoorPhase {
        self.door.phase()
    }

    pub(crate) fn door_draw_progress(&self, frame: u32) -> f64 {
        self.door.draw_progress(frame)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn door_timer_fields(&self) -> (i32, i32, i32) {
        self.door.timer_fields()
    }

    pub(crate) fn open_door(&mut self, ticks: u32, frame: u32) {
        self.door.open(ticks, frame);
    }

    pub(crate) fn close_door(&mut self, ticks: u32, frame: u32) {
        self.door.close(ticks, frame);
    }

    pub(crate) fn reverse_door(&mut self, frame: u32) {
        self.door.reverse(frame);
    }

    pub(crate) fn advance_door(&mut self, frame: u32) {
        self.door.advance(frame);
    }

    /// Whether the door stands open or closed: [`Self::door_advances`] is false at every frame; native notes: docs/zh-CN/game-entity-native-notes.md §door_rests
    pub(crate) fn door_rests(&self) -> bool {
        self.door.rests()
    }

    /// Whether [`Self::advance_door`] changes the door at `frame`.
    pub(crate) fn door_advances(&self, frame: u32) -> bool {
        self.door.advances(frame)
    }

    pub(crate) fn hash_door_state(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.door.hash(hasher);
    }

    /// Building4525F0: MissionClass owns Open24, DoorClass owns stable-open.
    pub(crate) fn is_open_gate(&self) -> bool {
        self.mission.effective().known() == Some(crate::sim::mission::MissionType::Open)
            && self.door_phase() == crate::sim::door::DoorPhase::OpenStable
    }

    /// The pending entry (`Unit+0x500`); native notes: docs/zh-CN/game-entity-native-notes.md §pending_entry_1
    pub const fn pending_entry(&self) -> Option<u64> {
        self.pending_entry.get()
    }

    /// A fixture's pending entry.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_pending_entry(&mut self, target: Option<u64>) {
        match target {
            Some(building) => self.pending_entry.install(building),
            None => self.pending_entry.clear(),
        }
    }

    /// Techno `+0x508`; native notes: docs/zh-CN/game-entity-native-notes.md §cached_spatial_threat_1
    pub(crate) fn cached_spatial_threat(&self) -> Option<i32> {
        self.cached_spatial_threat.get()
    }
    pub fn native_stage(&self) -> &crate::sim::stage::StageClass {
        &self.stage
    }

    /// Read native Doing and shared +F8 for SHP drawing, including actions absent from the; native notes: docs/zh-CN/game-entity-native-notes.md §infantry_sprite_pose
    pub fn infantry_sprite_pose(&self) -> Option<(i32, i32)> {
        if !crate::sim::movement::infantry_action::doing_owns_sequence(self) {
            return None;
        }
        Some((self.mission_leaf.as_infantry()?.doing(), self.stage.value()))
    }

    /// Advance the common clock at this class's native scheduling point.
    pub(crate) fn tick_native_stage(&mut self, now: i32) -> bool {
        self.stage.advance(now)
    }

    /// Start a class action/control without altering independent FC/110 state.
    pub(crate) fn restart_native_stage(&mut self, value: i32, now: i32, rate: i32) {
        self.stage.restart(value, now, rate);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_native_stage_value(&mut self, value: i32) {
        self.stage.set_value(value);
    }

    #[cfg(not(any(test, feature = "test-support")))]
    pub(crate) fn set_native_stage_value(&mut self, value: i32) {
        self.stage.set_value(value);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn install_native_stage_fixture(&mut self, stage: crate::sim::stage::StageClass) {
        self.stage = stage;
    }

    pub fn building_upgrades(&self) -> &crate::sim::building_upgrades::BuildingUpgrades {
        &self.building.building_upgrades
    }

    pub(crate) fn advance_building_upgrade_level(
        &mut self,
        capacity: i32,
        wall_tower: bool,
    ) -> bool {
        self.building
            .building_upgrades
            .power_up(capacity, wall_tower)
    }

    pub(crate) fn commit_building_upgrade_type(&mut self, type_id: InternedId) {
        self.building.building_upgrades.commit_type(type_id);
    }

    pub(crate) fn remove_building_upgrade_level(&mut self, removed_turret: bool) -> Option<usize> {
        self.building.building_upgrades.power_down(removed_turret)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_building_upgrades_for_test(
        &mut self,
        count: i8,
        types: [Option<InternedId>; 3],
    ) {
        self.building.building_upgrades =
            crate::sim::building_upgrades::BuildingUpgrades::fixture(count, types);
    }

    /// Invalidate the one live Foot path head; native notes: docs/zh-CN/game-entity-native-notes.md §clear_live_path_head
    pub(crate) fn clear_live_path_head(&mut self) {
        self.navigation.path_replay_mut().clear_live_head();
    }

    /// The stored playfield membership (`TechnoClass+0x3D5`).
    pub fn in_playfield(&self) -> bool {
        self.in_playfield.get()
    }

    /// A fixture's playfield membership.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_in_playfield(&mut self, in_playfield: bool) {
        self.in_playfield.store(in_playfield);
    }

    /// `Object+0x8C`, OnBridge; see the field.
    pub fn on_bridge(&self) -> bool {
        self.on_bridge.get()
    }

    /// A fixture's OnBridge.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_on_bridge(&mut self, on_bridge: bool) {
        self.on_bridge.store(on_bridge);
    }

    /// The spot an infantryman holds in its cell; see the field; native notes: docs/zh-CN/game-entity-native-notes.md §sub_cell_1
    pub(crate) fn sub_cell(&self) -> Option<u8> {
        self.seldom.sub_cell.get()
    }

    /// A fixture's spot: held, or released for `None`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_sub_cell(&mut self, sub_cell: Option<u8>) {
        match sub_cell {
            Some(spot) => self.seldom.sub_cell.hold(spot),
            None => self.seldom.sub_cell.release(),
        }
    }

    /// `Foot+0x6B6`, the occupation enable; see the field.
    pub fn foot_occupation_enabled(&self) -> bool {
        self.foot_occupation_enabled.get()
    }

    /// A fixture's occupation enable.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_foot_occupation_enabled(&mut self, enabled: bool) {
        if enabled {
            self.foot_occupation_enabled.resume();
        } else {
            self.foot_occupation_enabled.suspend();
        }
    }

    /// `TechnoClass::ArchiveTarget` (`Techno+0x218`): the base-defence responder's post, a; native notes: docs/zh-CN/game-entity-native-notes.md §archive_target
    pub fn archive_target(&self) -> Option<crate::sim::combat::TargetKind> {
        self.seldom.base_defense_response.archive_target()
    }

    /// `TechnoClass::Set_ArchiveTarget @ 0x0070C610`, a plain store.
    pub fn set_archive_target(&mut self, target: Option<crate::sim::combat::TargetKind>) {
        self.seldom.base_defense_response.set_archive_target(target);
    }

    /// Techno `+0x4F8`; native notes: docs/zh-CN/game-entity-native-notes.md §deploy_voice_suppressed
    pub fn deploy_voice_suppressed(&self) -> bool {
        self.seldom.suppress_deploy_voice.get()
    }

    /// Factory rally cell (ArchiveTarget); native notes: docs/zh-CN/game-entity-native-notes.md §rally_cell
    pub fn rally_cell(&self) -> Option<(u16, u16)> {
        match self.archive_target() {
            Some(crate::sim::combat::TargetKind::Cell(rx, ry)) => Some((rx, ry)),
            _ => None,
        }
    }

    /// Techno `+0x3D4`; native notes: docs/zh-CN/game-entity-native-notes.md §is_mission_only
    pub fn is_mission_only(&self) -> bool {
        self.seldom.mission_only.get()
    }

    /// Foot `+0x424` IsOnCarryall: a Carryall carries this object (`sim::aircraft::carryall`); native notes: docs/zh-CN/game-entity-native-notes.md §is_on_carryall
    pub fn is_on_carryall(&self) -> bool {
        self.seldom.on_carryall.get()
    }

    /// AircraftUnlimbo4143A8..4143F2, only after Foot placement succeeds; native notes: docs/zh-CN/game-entity-native-notes.md §retain_aircraft_unlimbo_control
    pub(crate) fn retain_aircraft_unlimbo_control(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        type_id: &str,
    ) {
        if self.category != EntityCategory::Aircraft {
            return;
        }
        let Some(object) =
            rules.object_in_category(crate::rules::object_type::ObjectCategory::Aircraft, type_id)
        else {
            return;
        };
        let camera =
            crate::sim::combat::combat_weapon::primary_for_tier(object, self.veterancy.rank())
                .and_then(|id| rules.weapon(id))
                .is_some_and(|weapon| weapon.camera);
        if !object.selectable || !object.landable || camera {
            self.seldom.mission_only.mark();
        }
    }

    /// The rest of AircraftClass::Unlimbo's tail, after the retained +3D4; native notes: docs/zh-CN/game-entity-native-notes.md §finish_aircraft_unlimbo
    pub(crate) fn finish_aircraft_unlimbo(&mut self, height: i32, flight_level: i32, now: i32) {
        self.stage.restart(0, now, 1);
        let fraction = if height == flight_level {
            crate::util::fixed_math::SIM_ONE
        } else {
            crate::util::fixed_math::SIM_ZERO
        };
        self.foot_speed.set_speed_fraction(fraction);
    }

    /// Immutable storage key. Construction and snapshot decoding establish it.
    pub fn stable_id(&self) -> u64 {
        self.stable_id
    }

    /// Indexed ownership; native notes: docs/zh-CN/game-entity-native-notes.md §owner_1
    pub fn owner(&self) -> InternedId {
        self.owner
    }

    /// Constructor House identity, preserved across ownership transfers and load.
    pub(crate) fn initial_owner(&self) -> InternedId {
        self.seldom.initial_owner
    }

    pub(crate) fn original_factory_country(&self) -> Option<crate::rules::ruleset::CountryIdx> {
        self.seldom.ares.original_factory_country
    }

    pub(crate) fn ares_wave_weapon_slot(&self) -> u8 {
        self.seldom.ares.ares_wave_weapon_slot
    }

    /// CreateWave 10055160's write, by the wave's own creator only.
    pub(crate) fn record_ares_wave_weapon_slot(&mut self, slot: u8) {
        self.seldom.ares.ares_wave_weapon_slot = slot;
    }

    /// InitManagers1004A776 and the conversion10045B54 use the same retained identity; native notes: docs/zh-CN/game-entity-native-notes.md §initialize_factory_country
    pub(crate) fn initialize_factory_country(
        &mut self,
        country: Option<crate::rules::ruleset::CountryIdx>,
    ) {
        self.seldom.ares.original_factory_country = country;
    }

    pub(crate) fn building_loss_index(&self) -> i32 {
        self.building.building_loss_index
    }

    /// Building InitManagers' retained Country index (442C5C).
    pub(crate) fn initialize_building_loss_index(&mut self, country_index: i32) {
        self.building.building_loss_index = country_index;
    }

    /// Building ReceiveDamage's nonnull source House index (44298B).
    pub(crate) fn record_building_damage_house_index(&mut self, house_index: i32) {
        self.building.building_loss_index = house_index;
    }

    /// The sale's accounting gate precedes its live destruction callbacks.
    pub(crate) fn suppress_building_sale_loss(&mut self) {
        self.building.building_loss_index = -1;
    }

    /// Indexed type identity, established by construction/decoding and changed only by the; native notes: docs/zh-CN/game-entity-native-notes.md §type_ref
    pub fn type_ref(&self) -> InternedId {
        self.type_ref
    }

    pub(crate) fn secret_lab_fallback(
        &self,
    ) -> Option<(crate::rules::object_type::ObjectCategory, InternedId)> {
        self.building.secret_lab_fallback
    }

    pub(in crate::sim) fn assign_secret_lab_fallback(
        &mut self,
        production: (crate::rules::object_type::ObjectCategory, InternedId),
    ) {
        self.building.secret_lab_fallback = Some(production);
    }

    pub(crate) fn ares_secret_lab_placed(&self) -> bool {
        self.seldom.ares.ares_secret_lab_placed
    }

    /// UpdateSecretLab's roll (10013700) sets BuildingExt+0x50.
    pub(in crate::sim) fn mark_ares_secret_lab_placed(&mut self) {
        self.seldom.ares.ares_secret_lab_placed = true;
    }

    /// One rules-to-model binding for construction and live type changes.
    pub(crate) fn object_uses_voxel(
        type_id: &str,
        object: &crate::rules::object_type::ObjectType,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        rules
            .art()
            .resolve_metadata_entry(type_id, &object.image)
            .map(|entry| entry.voxel)
            .unwrap_or(matches!(
                object.category,
                crate::rules::object_type::ObjectCategory::Vehicle
                    | crate::rules::object_type::ObjectCategory::Aircraft
            ))
    }

    /// This object's carrier, cargo hold and the building's separate garrison.
    pub fn passenger_role(&self) -> &PassengerRole {
        &self.passenger_role
    }

    /// Install a complete constructor or saved role supplied by a fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_passenger_role_for_test(&mut self, role: PassengerRole) {
        self.passenger_role = role;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn passenger_role_mut_for_test(&mut self) -> &mut PassengerRole {
        &mut self.passenger_role
    }

    /// The role's own operations (`sim::passenger`) keep its invariants; native notes: docs/zh-CN/game-entity-native-notes.md §passenger_role_mut
    pub(crate) fn passenger_role_mut(&mut self) -> &mut PassengerRole {
        &mut self.passenger_role
    }

    /// A VXL/HVA model (true) or an SHP sprite.
    pub const fn is_voxel(&self) -> bool {
        self.is_voxel
    }

    /// Install a fixture's model kind.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_voxel_for_test(&mut self, is_voxel: bool) {
        self.is_voxel = is_voxel;
    }

    /// The concrete class, fixed at construction.
    pub const fn category(&self) -> EntityCategory {
        self.category
    }

    /// AbstractClass+10, the native UniqueID.
    pub(crate) fn native_unique_id(&self) -> i32 {
        self.seldom.native_unique_id
    }

    /// The TechnoClass constructor's retained Scenario word (`+0x3C8`).
    pub fn techno_ctor_random_word(&self) -> u16 {
        self.seldom.techno_ctor_random_word
    }

    /// The native signed Techno+214 value, shared by Recruit6EAA90 and TeamAssign731060; native notes: docs/zh-CN/game-entity-native-notes.md §object_group_1
    pub fn object_group(&self) -> i32 {
        self.seldom.object_group
    }

    /// The group the local player's keys see: +214, or the network game slot a key wrote since; native notes: docs/zh-CN/game-entity-native-notes.md §control_group
    pub fn control_group(&self) -> i32 {
        match self.seldom.local_control_group {
            Some(group) => group,
            None => self.seldom.object_group,
        }
    }

    /// Callers own admission/order; native notes: docs/zh-CN/game-entity-native-notes.md §assign_object_group
    pub(crate) fn assign_object_group(&mut self, group: i32) {
        self.seldom.object_group = group;
        self.seldom.local_control_group = None;
    }

    /// A network game's TeamAssign731060 store (`local_control_group`).
    pub(crate) fn assign_local_control_group(&mut self, group: i32) {
        self.seldom.local_control_group = Some(group);
    }

    /// Techno+214 as Deploy7397CC and Mission_Selling44A052 copy it to the new object; native notes: docs/zh-CN/game-entity-native-notes.md §object_group_copy
    pub(crate) fn object_group_copy(&self) -> ObjectGroupCopy {
        ObjectGroupCopy {
            object_group: self.seldom.object_group,
            local_control_group: self.seldom.local_control_group,
        }
    }

    pub(crate) fn assign_object_group_copy(&mut self, copy: ObjectGroupCopy) {
        self.seldom.object_group = copy.object_group;
        self.seldom.local_control_group = copy.local_control_group;
    }

    /// UnitClass+6C8, the next Unit in the authored FOLLOWS chain.
    pub(crate) fn unit_follower(&self) -> Option<u64> {
        self.seldom.unit_follower
    }

    /// UnitClass+6D0; this is saved state, not a derived incoming-link count.
    pub(crate) fn is_unit_follower(&self) -> bool {
        self.seldom.is_unit_follower
    }

    /// The map/owner/expiry callers own admission and ordering; native notes: docs/zh-CN/game-entity-native-notes.md §set_unit_follower
    pub(crate) fn set_unit_follower(&mut self, follower: Option<u64>) {
        assert_eq!(self.category, EntityCategory::Unit);
        self.seldom.unit_follower = follower;
    }

    pub(crate) fn set_is_unit_follower(&mut self, is_follower: bool) {
        assert_eq!(self.category, EntityCategory::Unit);
        self.seldom.is_unit_follower = is_follower;
    }

    pub(crate) fn production_start_price(&self) -> i32 {
        self.seldom.production_start_price
    }

    /// Factory StartProduction4C9DED writes this once on a newly created product; native notes: docs/zh-CN/game-entity-native-notes.md §record_production_start_price
    pub(crate) fn record_production_start_price(&mut self, price: i32) {
        self.seldom.production_start_price = price;
    }
}

/// Fixture setup for the identity a constructor or decoder establishes.
#[cfg(any(test, feature = "test-support"))]
impl GameEntity {
    pub fn set_object_group_for_test(&mut self, group: i32) {
        self.assign_object_group(group);
    }

    pub fn set_stable_id_for_test(&mut self, stable_id: u64) {
        self.stable_id = stable_id;
    }

    /// Supply the building crew producer's retained marker in a UI fixture.
    pub fn mark_nominal_survivor_for_test(&mut self) {
        self.mark_nominal_survivor();
    }

    pub(crate) fn set_native_unique_id_for_test(&mut self, native_unique_id: i32) {
        self.seldom.native_unique_id = native_unique_id;
    }

    pub(crate) fn set_techno_ctor_random_word_for_test(&mut self, word: u16) {
        self.seldom.techno_ctor_random_word = word;
    }

    /// Before insertion only: supply the constructor and current House together; native notes: docs/zh-CN/game-entity-native-notes.md §set_owner_for_test
    pub fn set_owner_for_test(&mut self, owner: InternedId) {
        self.owner = owner;
        self.seldom.initial_owner = owner;
    }

    pub fn set_type_ref_for_test(&mut self, type_ref: InternedId) {
        self.type_ref = type_ref;
    }

    /// Changes only the class tag; native notes: docs/zh-CN/game-entity-native-notes.md §set_category_for_test
    pub fn set_category_for_test(&mut self, category: EntityCategory) {
        self.category = category;
    }
}

impl GameEntity {
    /// Foot `+0x688`; native notes: docs/zh-CN/game-entity-native-notes.md §foot_retarget_after_stop_1
    pub fn foot_retarget_after_stop(&self) -> bool {
        self.seldom.foot_retarget_after_stop.get()
    }

    /// The body heading at `frame`: `FacingClass::Current @ 0x004C93D0` on `+0x388`; native notes: docs/zh-CN/game-entity-native-notes.md §body_facing_current
    pub fn body_facing_current(&self, frame: u32) -> u16 {
        self.body_facing.current(frame)
    }

    /// The body heading at `frame` as Ares reads it: its own copy of Current (Ares.dll; native notes: docs/zh-CN/game-entity-native-notes.md §body_facing_current_ares
    pub fn body_facing_current_ares(&self, frame: u32) -> u16 {
        self.body_facing.current_ares(frame)
    }

    /// The body heading's high byte at `frame`, the 8-bit direction a reader that drops the; native notes: docs/zh-CN/game-entity-native-notes.md §body_facing_byte
    pub fn body_facing_byte(&self, frame: u32) -> u8 {
        (self.body_facing.current(frame) >> 8) as u8
    }

    /// The body heading at `frame` as a rounded DirType byte, `((raw >> 7) + 1) >> 1`: the; native notes: docs/zh-CN/game-entity-native-notes.md §body_facing_dir
    pub(crate) fn body_facing_dir(&self, frame: u32) -> u8 {
        crate::util::direction_tables::round_facing16_to_8(self.body_facing.current(frame))
    }

    /// The barrel elevation (`+0x370`); native notes: docs/zh-CN/game-entity-native-notes.md §barrel_elevation_1
    pub fn barrel_elevation(&self) -> &crate::sim::movement::FacingClass {
        &self.seldom.barrel_elevation
    }

    /// `FacingClass::Set_Desired @ 0x004C9220` on the barrel (`+0x370`), as an EMP cannon's; native notes: docs/zh-CN/game-entity-native-notes.md §set_barrel_elevation
    pub(crate) fn set_barrel_elevation(&mut self, desired: u16, frame: u32) {
        self.seldom.barrel_elevation.set(desired, frame);
    }

    /// Install a fixture's barrel elevation.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_barrel_elevation_for_test(&mut self, facing: crate::sim::movement::FacingClass) {
        self.seldom.barrel_elevation = facing;
    }

    /// Whether the barrel elevation still holds its constructor value, which an object that; native notes: docs/zh-CN/game-entity-native-notes.md §barrel_elevation_is_constructed
    pub(crate) fn barrel_elevation_is_constructed(&self) -> bool {
        self.seldom.barrel_elevation
            == crate::sim::movement::FacingClass::new(0, BARREL_ELEVATION_ROT)
    }

    /// `TechnoClass::Unlimbo`'s barrel writes, right after its body snap (`0x006F6DAA`): the; native notes: docs/zh-CN/game-entity-native-notes.md §unlimbo_barrel_elevation
    pub(crate) fn unlimbo_barrel_elevation(&mut self, fire_angle: i32, frame: u32) {
        self.seldom.barrel_elevation.snap(BARREL_LEVEL, frame);
        self.seldom
            .barrel_elevation
            .set(unlimbo_barrel_target(fire_angle), frame);
    }

    /// vt+0x148 `Flash(frames)` for a building or aircraft, whose IsDisguisedTo (vt+0xC8; native notes: docs/zh-CN/game-entity-native-notes.md §flash_base
    pub(crate) fn flash_base(&mut self, frames: i32) {
        if !self
            .seldom
            .disguise
            .as_ref()
            .is_some_and(|disguise| disguise.is_disguised())
        {
            self.flashing.start(frames);
        }
    }

    /// The class constructor's one rate write on `+0x388` (`Set_ROT @ 0x004C9680`): the; native notes: docs/zh-CN/game-entity-native-notes.md §set_body_facing_rot
    pub(crate) fn set_body_facing_rot(&mut self, type_rot: i32) {
        self.body_facing
            .set_rot(if self.category == EntityCategory::Infantry {
                127
            } else {
                type_rot
            });
    }

    /// Spawn owns Aircraft initialization; native notes: docs/zh-CN/game-entity-native-notes.md §ensure_fly_secondary_facing
    pub fn ensure_fly_secondary_facing(&mut self) {
        let initial = self.body_facing.destination();
        let body = &self.body_facing;
        self.barrel_facing
            .get_or_insert_with(|| crate::sim::movement::FacingClass::with_rate_of(initial, body));
    }

    pub(crate) fn set_owner_from_store(
        &mut self,
        owner: InternedId,
        _: crate::sim::entity_store::OwnerChangeAuthority,
    ) {
        self.owner = owner;
    }

    /// The Harvest FSM cursor of record, decoded from `MissionCom::handler_state`; native notes: docs/zh-CN/game-entity-native-notes.md §miner_state
    pub fn miner_state(&self) -> Option<crate::sim::miner::MinerState> {
        self.miner.as_ref().map(|_| {
            crate::sim::miner::MinerState::from_cursor(self.mission.handler_state())
                .unwrap_or(crate::sim::miner::MinerState::SearchOre)
        })
    }

    /// The type's `Harvester=` (`+0xE0E`): a War or Chrono Miner, which runs the harvest and; native notes: docs/zh-CN/game-entity-native-notes.md §is_harvester
    pub fn is_harvester(&self) -> bool {
        self.miner.as_ref().is_some_and(|miner| {
            matches!(
                miner.kind(),
                crate::sim::miner::MinerKind::War | crate::sim::miner::MinerKind::Chrono
            )
        })
    }

    /// The native Techno+3D0 useless latch read by Repair depots.
    pub(crate) fn is_useless(&self) -> bool {
        self.seldom.useless
    }

    /// Whether `house` spied this building's production (Ares DisplayProductionTo; native notes: docs/zh-CN/game-entity-native-notes.md §shows_production_to
    pub fn shows_production_to(&self, house: InternedId) -> bool {
        self.seldom.ares.display_production_to.contains(house)
    }

    /// Ares TechnoExt+9C. Gameplay and drawing read the same driver state.
    pub fn driver_killed(&self) -> bool {
        self.seldom.ares.vehicle_driver.killed()
    }

    /// `Mission_Harvest`'s two writes to Techno+3D0 (`0x0073E8FA`, `0x0073E925`); native notes: docs/zh-CN/game-entity-native-notes.md §set_useless
    pub(crate) fn set_useless(&mut self, useless: bool) {
        self.seldom.useless = useless;
    }

    /// The committed mission read at TechnoAI6FA697, before its class's subsequent; native notes: docs/zh-CN/game-entity-native-notes.md §passive_acquire_mission
    pub fn passive_acquire_mission(&self) -> MissionType {
        self.mission.current().known().unwrap_or(MissionType::None)
    }

    /// Construct after the owning world funnel has resolved the explicit; native notes: docs/zh-CN/game-entity-native-notes.md §new_at_frame_from_constructor_word
    pub(in crate::sim) fn new_at_frame_from_constructor_word(
        stable_id: u64,
        native_unique_id: i32,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
        construction_frame: u32,
        techno_ctor_random_word: u16,
    ) -> Self {
        // Infantry spawn at sub-cell 2 (top of diamond) instead of cell center
        // so they don't overlap with other units at the same position.
        let (init_sub_x, init_sub_y) = if category == EntityCategory::Infantry {
            crate::util::lepton::subcell_lepton_offset(Some(2))
        } else {
            (
                crate::util::lepton::CELL_CENTER_LEPTON,
                crate::util::lepton::CELL_CENTER_LEPTON,
            )
        };
        Self {
            stable_id,
            emp: Default::default(),
            stage: crate::sim::stage::StageClass::constructed(construction_frame as i32),
            position: Position::new(rx, ry, z, None, init_sub_x, init_sub_y),
            // The Unlimbo direction; the class constructor supplies the rate.
            body_facing: crate::sim::movement::FacingClass::new(u16::from(facing) << 8, 0),
            // Unlimbo's type-derived initialization arms the turret loop latch.
            turret_rotate_latch: Default::default(),
            body_frame_counter: Default::default(),
            unit_firing_counter: Default::default(),
            unit_death_counter: Default::default(),
            owner,
            health,
            estimated_health: crate::sim::estimated_health::EstimatedHealth::from_raw(
                health.current(),
            ),
            type_ref,
            category,
            veterancy: crate::sim::combat::veterancy::Veterancy::new(veterancy),
            flashing: Default::default(),
            is_voxel,
            deactivated: Default::default(),
            lifecycle: ObjectLifecycle::default(),
            modules: crate::sim::entity_layout::ModuleBits::default(),
            in_playfield: Default::default(),
            foot_air: foot_air::FootAirState::new(stable_id),
            locomotor: None,
            navigation: NavigationState::at_frame(construction_frame),
            foot_speed: crate::sim::components::FootSpeedState::default(),
            flight_attitude: Default::default(),
            ion_blast_lift: 0,
            foot_occupation_enabled: crate::sim::movement::foot_mark::OccupationEnable::constructed(
            ),
            lift: Default::default(),
            attack_target: TarCom::default(),
            barrel_facing: None,
            turret_rotation_latch: Default::default(),
            last_fire_frame: Default::default(),
            gattling: Default::default(),
            voxel_recoil: None,
            building: {
                let mut building = Sparse::<BuildingPart>::default();
                if category == EntityCategory::Structure {
                    building.building_body = Some(Default::default());
                }
                building
            },
            building_art: Default::default(),
            unit_delivery_no_base: false,
            ares_super_weapon: None,
            ares_super_target: None,
            damage_fires: Default::default(),
            on_bridge: Default::default(),
            animation: None,
            miner: None,
            slave_manager: None,
            cloak: None,
            stealth_ability: StealthAbility::default(),
            low_bridge_tube_state: None,
            capture_manager: None,
            spawn_manager: None,
            fall: ObjectFallState::default(),
            invulnerability: None,
            airstrike_tint: Default::default(),
            temporal: Default::default(),
            bomb: None,
            berserk: Default::default(),
            pending_entry: Default::default(),
            mover_facts: Default::default(),
            death: crate::sim::world::TerminalLifetime::default(),
            move_sound: crate::sim::world::MoveSoundState::default(),
            crash: crate::sim::world::CrashLatch::default(),
            sinking: crate::sim::world::SinkingState::default(),
            passenger_role: PassengerRole::default(),
            bunker: Default::default(),
            door: crate::sim::door::DoorClass::at_frame(construction_frame),
            behind_anim: None,
            infantry: if category == EntityCategory::Infantry {
                Some(crate::sim::infantry::InfantryRuntime::new())
            } else {
                None
            },
            rocking: None,
            mission: MissionCom::at_frame(construction_frame),
            passive_scan: crate::sim::world::PassiveScan::new(construction_frame),
            mission_leaf: MissionLeafState::constructed(category, construction_frame as i32),
            produce_cash: crate::sim::credit_income::ProduceCash::new(construction_frame),
            drain: Default::default(),
            parasite: crate::sim::combat::parasite::FootParasite::new(construction_frame),
            cached_spatial_threat: Default::default(),
            turret_anim_frame: Default::default(),
            seldom: Box::new(Seldom {
                tracking_facts: Default::default(),
                house_tracking_latches: Default::default(),
                #[cfg(feature = "phobos")]
                phobos_placement: Default::default(),
                #[cfg(feature = "phobos")]
                wh_anim_remaining_creation_interval: Default::default(),
                #[cfg(feature = "debug-tools")]
                debug_log: None,
                native_unique_id,
                useless: false,
                production_start_price: 0,
                ares: Sparse::default(),
                #[cfg(feature = "phobos")]
                phobos_attach_effects: Default::default(),
                #[cfg(feature = "phobos")]
                phobos_stat_multipliers: Default::default(),
                techno_ctor_random_word,
                object_group: -1,
                local_control_group: None,
                discovery: Default::default(),
                suppress_deploy_voice: Default::default(),
                barrel_elevation: crate::sim::movement::FacingClass::new(0, BARREL_ELEVATION_ROT),
                unit_follower: None,
                is_unit_follower: false,
                initial_owner: owner,
                type_facts: crate::sim::world::TypeFacts::new(category),
                crate_multipliers: Default::default(),
                sight: crate::sim::vision::SightFacts::new(vision_range),
                sight_refresh_timers: crate::sim::vision::SightRefreshTimers::at_construction(
                    construction_frame,
                ),
                selection: Default::default(),
                in_logic_vector: Default::default(),
                mission_only: Default::default(),
                on_carryall: Default::default(),
                removal_facts: Default::default(),
                kill_record: Default::default(),
                distributed_fire: Default::default(),
                patrol_post: Default::default(),
                drop_credit: Default::default(),
                setter_force_reassign: Default::default(),
                chrono_warp_delay: Default::default(),
                turret_selection: gunner::TurretSelection::constructed(),
                radio_contacts: Contacts::default(),
                tether: crate::sim::radio::Tether::default(),
                ai_sell_repair: Default::default(),
                // `TechnoClass` constructor `0x006F2E81..0x006F2E8C`: started
                // at the construction frame with no duration.
                rearm_timer: crate::sim::combat::rof::RearmTimer::new(construction_frame as i32),
                radar_combat_flash: crate::sim::timer::CdTimer::started(
                    construction_frame as i32,
                    0,
                ),
                weapon_burst: Default::default(),
                tesla_charger: Default::default(),
                runtime_bridge_transition: Default::default(),
                slave: Default::default(),
                mega_mission: Default::default(),
                disguise: Some(DisguiseRuntime::new(construction_frame)),
                spawn_owner_id: Default::default(),
                airstrike: Default::default(),
                mind_control: Default::default(),
                building_entry: Default::default(),
                ammo: None,
                ammo_reload_timer: crate::sim::timer::CdTimer::started(
                    construction_frame as i32,
                    0,
                ),
                // Infantry get sub-cell 2 (first distinct position) at spawn so
                // they don't all pile up at cell center when multiple are created.
                sub_cell: crate::sim::movement::foot_mark::InfantrySpot::new(
                    if category == EntityCategory::Infantry {
                        Some(2)
                    } else {
                        None
                    },
                ),
                crushable_facts: Default::default(),
                native_crush_immunity: Default::default(),
                display_type_override: Default::default(),
                capture_infantry_type_index: crate::sim::world::CapturedInfantryType::constructed(),
                idle_wander: Default::default(),
                nominal_survivor: false,
                deploy_attachment: Default::default(),
                mcv_deploy_pending: Default::default(),
                foot_retarget_after_stop: Default::default(),
                suspended_attack_target: Default::default(),
                base_defense_response: BaseDefenseResponseState::default(),
                spark_particle_system: Default::default(),
                fire_particle_system: Default::default(),
                railgun_particle_system: Default::default(),
                damage_smoke_system_id: Default::default(),
                transport_unload_keep_count: Default::default(),
                #[cfg(feature = "phobos")]
                shield: None,
            }),
        }
    }

    /// Explicit zero-word constructor for tests that exercise construction frame anchoring; native notes: docs/zh-CN/game-entity-native-notes.md §new_at_frame_for_test
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_at_frame_for_test(
        stable_id: u64,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
        construction_frame: u32,
    ) -> Self {
        Self::new_at_frame_from_constructor_word(
            stable_id,
            0,
            rx,
            ry,
            z,
            facing,
            owner,
            health,
            type_ref,
            category,
            veterancy,
            vision_range,
            is_voxel,
            construction_frame,
            0,
        )
    }

    /// Explicit frame-zero constructor for tests that do not exercise construction-time; native notes: docs/zh-CN/game-entity-native-notes.md §new_at_frame_zero_for_test
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_at_frame_zero_for_test(
        stable_id: u64,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
    ) -> Self {
        Self::new_at_frame_for_test(
            stable_id,
            rx,
            ry,
            z,
            facing,
            owner,
            health,
            type_ref,
            category,
            veterancy,
            vision_range,
            is_voxel,
            0,
        )
    }

    /// ObjectClass `+0x8D` IsFallingDown; native notes: docs/zh-CN/game-entity-native-notes.md §is_falling_down
    pub fn is_falling_down(&self) -> bool {
        self.fall.falling()
    }

    pub(crate) fn was_dropped_as_bomb(&self) -> bool {
        self.fall.dropped_as_bomb()
    }

    pub(crate) fn fall_rate(&self) -> i32 {
        self.fall.rate()
    }

    /// Object+84: the retained attached-Anim flag consumed by ObjectAI5F3FB2.
    pub(crate) fn is_parachuted(&self) -> bool {
        self.fall.parachuted()
    }

    pub(crate) fn set_attached_anim_flag(&mut self, attached: bool) {
        self.fall.set_attached_anim_flag(attached);
    }

    /// Object+88, the held canopy identity published by Paradrop5F5AF1; native notes: docs/zh-CN/game-entity-native-notes.md §parachute_animation
    pub fn parachute_animation(&self) -> Option<u64> {
        self.fall.parachute_animation()
    }

    /// Paradrop5F5AF1 publishes the new canopy at Object+88, through; native notes: docs/zh-CN/game-entity-native-notes.md §hold_parachute_animation
    pub(in crate::sim) fn hold_parachute_animation(
        &mut self,
        animation: u64,
        _: crate::sim::entity_store::AnimHolderAuthority,
    ) {
        self.fall.set_parachute_animation(Some(animation));
    }

    /// Paradrop without a constructed canopy leaves Object+88 empty.
    pub(crate) fn clear_parachute_animation(&mut self) {
        self.fall.set_parachute_animation(None);
    }

    pub(crate) fn parachute_animation_expired(&mut self, animation: u64) {
        self.fall.parachute_animation_expired(animation);
    }

    /// The Anims held in the fields `Simulation::notify_anim_pointer_expired` clears when an; native notes: docs/zh-CN/game-entity-native-notes.md §held_anims
    pub(crate) fn held_anims(&self) -> impl Iterator<Item = u64> + '_ {
        [
            self.parachute_animation(),
            self.emp_sparkle(),
            self.parasite.class().and_then(|class| class.grapple_anim()),
        ]
        .into_iter()
        .flatten()
        .chain(self.attached_effect_anims())
    }

    /// Retail gamemd.exe TechnoClass::Detach710410, then ObjectClass::DetachParachute5F6DA0:; native notes: docs/zh-CN/game-entity-native-notes.md §attached_anim_expired
    pub(crate) fn attached_anim_expired(&mut self, animation: u64) {
        self.expire_behind_anim(animation);
        self.drain.expire_anim(animation);
        self.seldom.mind_control.anim_pointer_expired(animation);
        self.expire_deploy_anim(animation);
        self.parachute_animation_expired(animation);
    }

    /// Paradrop5F5965 raises +8D; native notes: docs/zh-CN/game-entity-native-notes.md §begin_parachute_fall
    pub(crate) fn begin_parachute_fall(&mut self, z: i32) {
        self.position.put_z(z);
        self.fall.begin_fall();
    }

    /// DropAsBomb5F416A/71 writes neither Location nor FallRate nor +84.
    pub(crate) fn begin_bomb_fall(&mut self) {
        self.fall.begin_bomb();
    }

    /// An `IsBomb` Foot's paradrop lands as a bomb (Ares 3.0 10047C60, hook 0x5F5ADD); native notes: docs/zh-CN/game-entity-native-notes.md §mark_parachuted_bomb
    pub(crate) fn mark_parachuted_bomb(&mut self) {
        self.fall.mark_bomb();
    }

    /// CanMakeStuffUp drops a high paradropped infantryman as a bomb with FallRate 0 (Ares 3.0; native notes: docs/zh-CN/game-entity-native-notes.md §drop_parachute_as_bomb
    pub(crate) fn drop_parachute_as_bomb(&mut self) {
        self.fall.drop_parachute_as_bomb();
    }

    pub(crate) fn finish_fall(&mut self) {
        self.fall.finish();
    }

    /// FootClass::AI's +8D/+8E edge; true as a DropAsBomb fall starts.
    pub(crate) fn observe_falling_edge(&mut self) -> bool {
        self.fall.observe_falling_edge()
    }

    /// Whether [`Self::observe_falling_edge`] changes the edge byte.
    pub(crate) fn falling_edge_pending(&self) -> bool {
        self.fall.falling_edge_pending()
    }

    /// ObjectAI5F3FBC..3FFA updates even the grounding frame's rate; native notes: docs/zh-CN/game-entity-native-notes.md §advance_fall_rate
    pub(crate) fn advance_fall_rate(
        &mut self,
        parachute_cap: i32,
        free_fall_cap: i32,
        object: Option<&crate::rules::object_type::ObjectType>,
        ares: bool,
        ares_form: bool,
    ) {
        if ares && let Some(object) = object {
            self.fall.advance_techno_rate(
                object.techno_combat().fall_rate(),
                [parachute_cap, free_fall_cap],
            );
            return;
        }
        self.fall
            .advance_rate(parachute_cap, free_fall_cap, ares_form);
    }

    /// Put a fixture into a fall where it is, with a FallRate of 0.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_falling_down_for_test(&mut self, falling: bool) {
        self.fall.set_falling_for_test(falling);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_fall_rate_for_test(&mut self, rate: i32) {
        self.fall.set_rate_for_test(rate);
    }

    /// Mark a live RadioClass-style contact with another entity; native notes: docs/zh-CN/game-entity-native-notes.md §mark_live_contact_with
    #[cfg(test)]
    pub fn mark_live_contact_with(&mut self, other_stable_id: u64) {
        self.seldom.radio_contacts.insert(other_stable_id);
    }

    /// Whether this entity has a live RadioClass-style contact with another entity; native notes: docs/zh-CN/game-entity-native-notes.md §has_live_contact_with
    pub fn has_live_contact_with(&self, other_stable_id: u64) -> bool {
        self.seldom.radio_contacts.contains(other_stable_id)
    }

    /// Clear a live RadioClass-style contact with another entity (BREAK: nulls the slot in; native notes: docs/zh-CN/game-entity-native-notes.md §clear_live_contact_with
    pub fn clear_live_contact_with(&mut self, other_stable_id: u64) {
        self.seldom.radio_contacts.remove(other_stable_id);
    }

    /// Runtime movement/path layer with Ground as the fallback; native notes: docs/zh-CN/game-entity-native-notes.md §movement_layer_or_ground
    pub fn movement_layer_or_ground(&self) -> crate::sim::movement::locomotor::MovementLayer {
        self.locomotor.as_ref().map_or(
            crate::sim::movement::locomotor::MovementLayer::Ground,
            |l| l.layer(),
        )
    }

    /// Create a minimal entity for testing. Fills sensible defaults for most fields.
    #[cfg(any(test, feature = "test-support"))]
    /// Create a minimal test entity with the given owner and type_ref strings; native notes: docs/zh-CN/game-entity-native-notes.md §test_default
    pub fn test_default(stable_id: u64, type_ref: &str, owner: &str, rx: u16, ry: u16) -> Self {
        Self::test_default_of_category(stable_id, type_ref, owner, rx, ry, EntityCategory::Unit)
    }

    /// Construct the requested class before its private class state is installed; native notes: docs/zh-CN/game-entity-native-notes.md §test_default_of_category
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_default_of_category(
        stable_id: u64,
        type_ref: &str,
        owner: &str,
        rx: u16,
        ry: u16,
        category: EntityCategory,
    ) -> Self {
        Self::new_at_frame_zero_for_test(
            stable_id,
            rx,
            ry,
            0, // z = ground level
            0, // facing = north
            crate::sim::intern::test_intern(owner),
            Health::new(100),
            crate::sim::intern::test_intern(type_ref),
            category,
            0, // veterancy = rookie
            5, // vision_range = 5 cells
            true,
        )
    }

    /// Whether this entity is alive (health > 0); native notes: docs/zh-CN/game-entity-native-notes.md §is_alive
    pub fn is_alive(&self) -> bool {
        self.health.current() > 0
    }

    /// The particle systems GetROF and FireAt test (`+0x304`, `+0x308`, `+0x314`) as they are; native notes: docs/zh-CN/game-entity-native-notes.md §live_particles
    pub(crate) fn live_particles(&self) -> crate::sim::combat::rof::LiveParticles {
        crate::sim::combat::rof::LiveParticles {
            spark: self.seldom.spark_particle_system.system().is_some(),
            fire: self.seldom.fire_particle_system.system().is_some(),
            railgun: self.seldom.railgun_particle_system.system().is_some(),
        }
    }

    /// Release the Fire system link: Foot `Set_Destination_Internal` with a destination; native notes: docs/zh-CN/game-entity-native-notes.md §release_fire_particle_system
    pub(crate) fn release_fire_particle_system(&mut self) {
        self.seldom.fire_particle_system.forget();
    }

    /// Wave (0x75F3F3) and area damage (0x4899F1) both require a live, cell-marked object; native notes: docs/zh-CN/game-entity-native-notes.md §is_live_on_map
    pub(crate) fn is_live_on_map(&self) -> bool {
        self.lifecycle.object_alive()
            && self.lifecycle.cell_marked()
            && !self.lifecycle.in_limbo()
            && self.is_alive()
    }

    /// The railgun line's cell walk skips objects in their death sequence.
    pub(crate) fn reachable_in_cell_list(&self) -> bool {
        self.is_alive()
            && !self.death.is_dying()
            && !self.lifecycle.in_limbo()
            && self.lifecycle.object_alive()
    }

    /// Give a woken object the `owed` visits the live pass counted instead of running; native notes: docs/zh-CN/game-entity-native-notes.md §settle_sleep
    pub(crate) fn settle_sleep(&mut self, owed: u32) {
        self.mission.add_owed_ai_visits(owed);
    }

    /// Whether ObjectClass native-alive state is set; native notes: docs/zh-CN/game-entity-native-notes.md §is_object_alive
    pub fn is_object_alive(&self) -> bool {
        self.lifecycle.object_alive()
    }

    /// `ObjectClass+0x81`, InLimbo: off the map, as an object still in its factory or a; native notes: docs/zh-CN/game-entity-native-notes.md §in_limbo
    pub fn in_limbo(&self) -> bool {
        self.lifecycle.in_limbo()
    }

    /// IsAlive (`Object+0x90`) without the `TerminalLifetime` dying mark; native notes: docs/zh-CN/game-entity-native-notes.md §is_active
    pub fn is_active(&self) -> bool {
        self.lifecycle.object_alive() && !self.death.is_dying()
    }

    /// ObjectClass IsAlive (`+0x90`) as the per-object AI and a Unit's fire update read it; native notes: docs/zh-CN/game-entity-native-notes.md §is_ai_alive
    pub fn is_ai_alive(&self) -> bool {
        self.is_active() && (self.health.current() > 0 || self.crash.is_crashing())
    }

    /// `MissionClass::AI @ 0x005B3060`'s gate before the mission handler, the same for every; native notes: docs/zh-CN/game-entity-native-notes.md §mission_handler_due
    pub(crate) fn mission_handler_due(&self, now: u32) -> bool {
        self.is_active() && self.mission.dispatch_timer().due(now) && self.health.current() > 0
    }

    /// Infantry522510's Doing27..30 deployment predicate; native notes: docs/zh-CN/game-entity-native-notes.md §is_deployed
    pub fn is_deployed(&self) -> bool {
        if self.category == EntityCategory::Infantry {
            self.infantry_deploy_doing()
        } else {
            self.mission_leaf.as_unit().is_some_and(|leaf| {
                leaf.deployed() != 0
                    || leaf.deploy_begin_active() != 0
                    || leaf.deploy_reverse_active() != 0
            })
        }
    }

    /// Native deployed state; native notes: docs/zh-CN/game-entity-native-notes.md §is_fully_deployed
    pub fn is_fully_deployed(&self) -> bool {
        if self.category == EntityCategory::Infantry {
            self.mission_leaf
                .as_infantry()
                .is_some_and(|leaf| (28..=30).contains(&leaf.doing()))
        } else {
            self.mission_leaf
                .as_unit()
                .is_some_and(|leaf| leaf.deployed() != 0)
        }
    }

    /// Infantry522510's deployment family, used by its weapon/mission and destination consumers; native notes: docs/zh-CN/game-entity-native-notes.md §infantry_deploy_doing
    pub fn infantry_deploy_doing(&self) -> bool {
        self.category == EntityCategory::Infantry
            && self
                .mission_leaf
                .as_infantry()
                .is_some_and(|leaf| (27..=30).contains(&leaf.doing()))
    }

    /// Techno `+0x2A4`; native notes: docs/zh-CN/game-entity-native-notes.md §native_crush_immunity_1
    pub(crate) fn native_crush_immunity(&self) -> u8 {
        self.seldom.native_crush_immunity.get()
    }

    /// A fixture infantryman's raw crush-immunity byte.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_infantry_deploy_crush_immunity(&mut self, raw: u8) {
        assert_eq!(self.category, EntityCategory::Infantry);
        self.seldom.native_crush_immunity = crate::sim::deploy::CrushImmunity::from_raw(raw);
    }

    /// Native Get_Mission(vt184) reads current, otherwise queued; native notes: docs/zh-CN/game-entity-native-notes.md §constructing_or_selling
    pub(crate) fn constructing_or_selling(&self) -> bool {
        matches!(
            self.mission.effective().known(),
            Some(MissionType::Construction | MissionType::Selling)
        )
    }

    /// Native Building+534 is0, independent of mission status and ready byte.
    pub fn in_construction_bstate(&self) -> bool {
        self.building
            .building_body
            .as_ref()
            .is_some_and(|body| body.state() == 0)
    }

    /// Whether [`Self::sample_building_health_for_power`] changes the sample.
    pub(crate) fn building_health_sample_changes(&self) -> bool {
        self.category == EntityCategory::Structure
            && self
                .building
                .building_power_health_sample
                .differs(self.health.current())
    }

    /// Building440042..440074: compare actual health, publish the new sample and tell the host; native notes: docs/zh-CN/game-entity-native-notes.md §sample_building_health_for_power
    pub fn sample_building_health_for_power(&mut self) -> bool {
        self.category == EntityCategory::Structure
            && self
                .building
                .building_power_health_sample
                .sample(self.health.current())
    }

    /// A Building's reset at a successful ordinary Unlimbo (`0x00440D2D`).
    pub(crate) fn reset_building_health_sample_at_unlimbo(&mut self) {
        if self.category == EntityCategory::Structure {
            self.building.building_power_health_sample.reset();
        }
    }

    pub fn building_power_health_sample(&self) -> Option<i32> {
        (self.category == EntityCategory::Structure)
            .then_some(self.building.building_power_health_sample.get())
    }

    pub(crate) fn hash_building_health_sample(&self, hasher: &mut impl std::hash::Hasher) {
        if let Some(sample) = self.building_power_health_sample() {
            use std::hash::Hash;
            sample.hash(hasher);
        }
    }

    /// VERA-only: folds Techno `+0x338`, the captor's InfantryType index, into the state hash; native notes: docs/zh-CN/game-entity-native-notes.md §hash_capture_infantry_type
    pub(crate) fn hash_capture_infantry_type(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.seldom.capture_infantry_type_index.get().hash(hasher);
        if self.seldom.ares.vehicle_driver != Default::default() {
            b"ares-vehicle-driver-v1".hash(hasher);
            self.seldom.ares.vehicle_driver.hash(hasher);
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    /// Ares ReloadAmount/EmptyReloadAmount (Ares.dll 10047A70, hook 0x6FB05B): Reload adds; native notes: docs/zh-CN/game-entity-native-notes.md §ares_reload_adds_the_type_amounts
    #[test]
    fn ares_reload_adds_the_type_amounts() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=MTNK\n1=DRAIN\n[MTNK]\nAmmo=5\nReload=10\nReloadAmount=2\n\
             EmptyReloadAmount=4\n[DRAIN]\nAmmo=5\nReload=10\nReloadAmount=-3\n",
            ))
            .unwrap();
        let reload = |name: &str, from: i32| {
            let object = rules.object(name).unwrap();
            let mut entity = GameEntity::test_default(1, name, "Americans", 10, 20);
            let mut ammo = TechnoAmmo::new(5);
            ammo.set_current_for_test(from);
            entity.install_ammo_for_test(Some(ammo));
            entity.reload_techno_ammo(object, 0, rules.ares());
            entity.ammo().unwrap().current()
        };
        assert_eq!(
            (reload("MTNK", 0), reload("MTNK", 1), reload("MTNK", 4)),
            (4, 3, 5)
        );
        assert_eq!((reload("DRAIN", 4), reload("DRAIN", 2)), (1, 0));
    }

    /// StartReloading6FB080's `Reload + ReloadIncrement * q * q` with `q` the ammo count over; native notes: docs/zh-CN/game-entity-native-notes.md §reload_duration_divides_by_pip_wrap_without_overflow
    #[test]
    fn reload_duration_divides_by_pip_wrap_without_overflow() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=ODD\n1=WRAP\n\
                 [ODD]\nAmmo=5\nReload=10\nReloadIncrement=1\nPipWrap=-1\n\
                 [WRAP]\nAmmo=9\nReload=10\nReloadIncrement=1\nPipWrap=2\n",
            ))
            .unwrap();
        let duration = |name: &str, current: i32| {
            let mut entity = GameEntity::test_default(1, name, "Americans", 10, 20);
            let mut ammo = TechnoAmmo::new(5);
            ammo.set_current_for_test(current);
            entity.install_ammo_for_test(Some(ammo));
            entity.start_reloading_ammo(rules.object(name).unwrap(), 0);
            entity.seldom.ammo_reload_timer.remaining(0)
        };
        // i32::MIN wraps; MIN * MIN wraps to 0, so the clock runs Reload.
        assert_eq!(duration("ODD", i32::MIN), 10);
        // -7 / 2 truncates toward zero to -3: 10 + 9.
        assert_eq!(duration("WRAP", -7), 19);
    }

    fn native_cloak_fixture() -> &'static serde_json::Value {
        crate::test_fixture::json("tools/procedural_drawing_oracle/translucent_blitter_a.json")
    }

    #[test]
    fn visual_character_matches_original_executed_transition_controls() {
        let native = native_cloak_fixture();
        let rows = native["cloak_transition"].as_array().unwrap();
        assert_eq!(rows.len(), 256);
        let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 10, 20);
        for row in rows {
            let mut cloak = CloakRuntime::new(0);
            cloak.set_state_for_test(row["state"].as_i64().unwrap() as i32);
            cloak.set_depth_for_test(row["depth"].as_i64().unwrap() as u32);
            entity.cloak = Some(Box::new(cloak));
            let owned = row["owned"].as_bool().unwrap();
            let query = if row["force"].as_bool().unwrap() {
                crate::sim::cloak_disguise::VisualCharacterQuery::sensor(false, false, false)
            } else {
                crate::sim::cloak_disguise::VisualCharacterQuery::screen(
                    true, false, false, false, false, false,
                )
            };
            assert_eq!(
                entity.visual_character(row["stage"].as_i64().unwrap() as i32, false, owned, query),
                row["character"].as_u64().unwrap() as u8,
                "native control {row}"
            );
        }
    }

    #[test]
    fn live_contacts_are_per_entity_and_idempotent() {
        let mut contacted = GameEntity::test_default(1, "MTNK", "Americans", 30, 40);
        let unrelated = GameEntity::test_default(2, "MTNK", "Americans", 31, 40);

        contacted.mark_live_contact_with(100);
        contacted.mark_live_contact_with(100);

        assert_eq!(contacted.seldom.radio_contacts.len(), 1); // idempotent — one slot used
        assert!(contacted.has_live_contact_with(100));
        assert!(!unrelated.has_live_contact_with(100));

        contacted.clear_live_contact_with(100);
        assert!(!contacted.has_live_contact_with(100));
    }

    /// The Behind Anim row lands and leaves after the construction stamp, so its
    /// owner keeps the module bit with the row (§2.5.5; UpdateBehindIndicator
    /// 0x0070F257 installs, TechnoClass::Detach 0x00710410 removes).
    #[test]
    fn the_behind_anim_keeps_its_module_bit_with_its_row() {
        use crate::sim::entity_layout::BuiltinModule;
        let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 10, 20);
        assert!(!entity.modules.contains(BuiltinModule::BehindAnim.index()));
        entity.retain_behind_anim(7);
        assert_eq!(entity.behind_anim(), Some(7));
        assert!(entity.modules.contains(BuiltinModule::BehindAnim.index()));
        entity.expire_behind_anim(9);
        assert_eq!(entity.behind_anim(), Some(7));
        assert!(entity.modules.contains(BuiltinModule::BehindAnim.index()));
        entity.expire_behind_anim(7);
        assert_eq!(entity.behind_anim(), None);
        assert!(!entity.modules.contains(BuiltinModule::BehindAnim.index()));
        entity.retain_behind_anim(11);
        assert_eq!(entity.take_behind_anim(), Some(11));
        assert!(!entity.modules.contains(BuiltinModule::BehindAnim.index()));
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod lifecycle_tests {
    use super::*;

    #[test]
    fn lifecycle_authority_state_axes_are_independent() {
        let mut e = GameEntity::test_default(1, "E1", "Americans", 3, 3);
        assert_eq!(e.lifecycle, ObjectLifecycle::default());
        assert!(!e.seldom.in_logic_vector.is_member());
        assert!(!e.seldom.removal_facts.dirty_rect_eligible());
        assert!(!e.seldom.kill_record.is_recorded());

        // Exercise every combination without deriving one fact from another.
        for bits in 0u8..64 {
            e.lifecycle.set_object_alive_for_test(bits & 0b00_0001 != 0);
            e.lifecycle.set_in_limbo_for_test(bits & 0b00_0010 != 0);
            e.lifecycle.set_cell_marked_for_test(bits & 0b00_0100 != 0);
            e.seldom.in_logic_vector.set_for_test(bits & 0b00_1000 != 0);
            e.death.set_dying_for_test(bits & 0b01_0000 != 0);
            e.health
                .set_for_test(if bits & 0b10_0000 != 0 { 1 } else { 0 });

            assert_eq!(e.is_object_alive(), bits & 0b00_0001 != 0);
            assert_eq!(e.lifecycle.in_limbo(), bits & 0b00_0010 != 0);
            assert_eq!(e.lifecycle.cell_marked(), bits & 0b00_0100 != 0);
            assert_eq!(e.seldom.in_logic_vector.is_member(), bits & 0b00_1000 != 0);
            assert_eq!(e.death.is_dying(), bits & 0b01_0000 != 0);
            assert_eq!(e.is_alive(), bits & 0b10_0000 != 0);
            assert_eq!(
                e.is_active(),
                e.lifecycle.object_alive() && !e.death.is_dying(),
            );
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod mission_shadow_tests {
    use super::*;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    #[test]
    fn mission_round_trips_through_serde() {
        // Slice 6 un-skips the field so the queued/suspended interrupt stack +
        // timer survive a save/load. (current/substate are also reconciled from
        // the legacy machines on load; the rest persists as serialized.)
        let mut e = GameEntity::test_default(1, "E1", "Americans", 3, 3);
        e.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Attack),
            suspended: MissionId::NONE,
            queued: MissionId::from_known(MissionType::Guard),
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 99,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
        let json = serde_json::to_string(&e).expect("serialize entity");
        assert!(
            json.contains("mission"),
            "mission must round-trip — present in serialized form"
        );
        let restored: GameEntity = serde_json::from_str(&json).expect("deserialize entity");
        assert_eq!(
            restored.mission.current(),
            MissionId::from_known(MissionType::Attack)
        );
        assert_eq!(
            restored.mission.queued(),
            MissionId::from_known(MissionType::Guard)
        );
        assert_eq!(restored.mission.ai_counter(), 99);
    }
}

#[cfg(feature = "phobos")]
impl GameEntity {
    /// Phobos AttachEffect instances, in attach order; native notes: docs/zh-CN/game-entity-native-notes.md §phobos_attach_effects
    pub fn phobos_attach_effects(&self) -> &crate::sim::attach_effect::AttachEffectList {
        &self.seldom.phobos_attach_effects
    }

    pub(crate) fn phobos_attach_effects_mut(
        &mut self,
    ) -> &mut crate::sim::attach_effect::AttachEffectList {
        &mut self.seldom.phobos_attach_effects
    }

    /// The stat fold `sim::attach_effect` recomputes from the instance list every AI frame; native notes: docs/zh-CN/game-entity-native-notes.md §phobos_stat_multipliers
    pub(crate) fn phobos_stat_multipliers(
        &self,
    ) -> &crate::sim::attach_effect::PhobosStatMultipliers {
        &self.seldom.phobos_stat_multipliers
    }

    /// `TechnoExt::RecalculateStatMultipliers` (Body.Update.cpp:1124): refolds the stat cache; native notes: docs/zh-CN/game-entity-native-notes.md §recalculate_phobos_stat_multipliers
    pub(crate) fn recalculate_phobos_stat_multipliers(
        &mut self,
        effects: &[crate::rules::attach_effect::AttachEffectType],
    ) {
        self.seldom.phobos_stat_multipliers =
            self.seldom.phobos_attach_effects.stat_multipliers(effects);
    }

    /// A live effect drives future frames, so it joins the state hash; native notes: docs/zh-CN/game-entity-native-notes.md §hash_phobos_attach_effects
    pub(crate) fn hash_phobos_attach_effects<H: std::hash::Hasher>(&self, hasher: &mut H) {
        use std::hash::Hash;
        if !self.seldom.phobos_attach_effects.is_empty() {
            b"phobos-attach-effects-v1".hash(hasher);
            self.seldom.phobos_attach_effects.hash(hasher);
        }
    }
}

/// The derived AttachEffect stat factors, identity when the feature is off so shared code; native notes: docs/zh-CN/game-entity-native-notes.md §impl
impl GameEntity {
    /// The cached AttachEffect speed factor; identity without the feature.
    pub(crate) fn phobos_speed_multiplier(&self) -> f64 {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.speed
        }
        #[cfg(not(feature = "phobos"))]
        {
            1.0
        }
    }

    /// The cached AttachEffect armor factor for the unrestricted effects.
    pub(crate) fn phobos_armor_multiplier(&self) -> f64 {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.armor
        }
        #[cfg(not(feature = "phobos"))]
        {
            1.0
        }
    }

    /// The cached AttachEffect ROF factor; identity without the feature.
    pub(crate) fn phobos_rof_multiplier(&self) -> f64 {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.rof
        }
        #[cfg(not(feature = "phobos"))]
        {
            1.0
        }
    }

    /// `Cloakable` from the active AttachEffects; false without the feature.
    pub(crate) fn phobos_cloakable(&self) -> bool {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.cloakable
        }
        #[cfg(not(feature = "phobos"))]
        {
            false
        }
    }

    /// `ForceDecloak` from the active AttachEffects; false without the feature.
    pub(crate) fn phobos_force_decloak(&self) -> bool {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.force_decloak
        }
        #[cfg(not(feature = "phobos"))]
        {
            false
        }
    }

    /// `Unkillable` from the active AttachEffects; false without the feature.
    pub(crate) fn phobos_unkillable(&self) -> bool {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.unkillable
        }
        #[cfg(not(feature = "phobos"))]
        {
            false
        }
    }
}
