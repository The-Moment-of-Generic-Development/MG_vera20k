---
layout: default
title: GameEntity 原版对照笔记
lang: zh-CN
---

# GameEntity 原版对照笔记

> 代码里的字段/方法只保留**一行**说明；多行原版地址、事件、读写路径记在本文。  
> 源文件：`src/sim/game_entity.rs`。若与代码冲突，以代码为准。

约定：代码注释形如 `…; native notes: docs/zh-CN/game-entity-native-notes.md §锚点`。

---

## const

代码符号：`const`

```text
The barrel elevation's rate: the TechnoClass constructor passes 3
(`PUSH 3` at `0x006F2EDE`) to `FacingClass(int) @ 0x004C91E0`.
```

## unlimbo_barrel_target

代码符号：`unlimbo_barrel_target`

```text
The elevation Unlimbo turns a barrel toward: level minus the low byte of
`FireAngle=` shifted up a byte (`MOV CH, byte [Type+0x3D0]` at
`0x006F6DD9`, `SUB` at `0x006F6DDF`), kept to a word.
```

## generatedtechnoinit

代码符号：`GeneratedTechnoInit`

```text
Constructor state captured while a generated-map Techno still owns the
launch-time Scenario cursor. Projection validates all identity fields
before installing the already-consumed word.
```

## technoconstructorinit

代码符号：`TechnoConstructorInit`

```text
The two evidence-backed ways a live Techno obtains its persistent
constructor word. Only `FreshScenario` is allowed to advance Scenario RNG.
```

## objectgroupcopy

代码符号：`ObjectGroupCopy`

```text
One object's +214 and network-game local group slot, read together when a
conversion copies them to its new object.
```

## gameentity

代码符号：`GameEntity`

```text
Every game object (unit, infantry, building, aircraft) is one `GameEntity`.
Core fields are always present; optional subsystems use `Option<T>`. A
mechanism's own state is a record its module defines and alone writes
(for example `building_art`, `veterancy`); other code reads it through
getters and changes it through that module's functions.

Every object's turn walks this record, so it holds only what a turn reads
each step. State read less often is the [`Seldom`] part, stored apart and
reached as `entity.seldom.field`. State that few objects hold sits behind
a pointer: a [`Sparse`] for a Building's own state ([`BuildingPart`]), its
art and its damage fires, a `Box` for a manager only some types
construct. A new field goes in this record only if an object's own turn
reads or writes it each step; otherwise in `Seldom`. A `BuildingClass` field goes in `BuildingPart`.
```

## stable_id

代码符号：`stable_id`

```text
Deterministic stable ID — primary key, used for cross-entity references,
replay logs, state hashing, and networking. Never reused.
```

## emp

代码符号：`emp`

```text
Techno+504 and Ares held sparkle. One private counter owner; stock
constructor remains zero and only the Ares EMP producer writes it.
```

## stage

代码符号：`stage`

```text
One native Techno stage clock. Class receivers mutate through this
owner; animation, miner and buildup components carry no competing copy.
```

## body_facing

代码符号：`body_facing`

```text
The body heading, `TechnoClass+0x388` (PrimaryFacing), and its only
copy: every class has one (the TechnoClass constructor builds it at
`0x006F2EEB`), a building included — its `+0x388` is what its turret
or its body aims. 16-bit DirStruct, 0 = north on screen, 0x4000 = east.

Readers sample `current(frame)` (`FacingClass::Current @ 0x004C93D0`),
writers turn it (`Set @ 0x004C9220`) or snap it (`Set_Current @
0x004C9300`). Its rate is written once, by the class constructor
([`Self::set_body_facing_rot`]). The image's only other `+0x39C` write
is AircraftClass::AI's Carryall copy (`0x00415146..0x00415184`, the
carrier's `+0x3A0` over its cargo's `+0x388` and `+0x3A0`), gated on
AircraftType `+0xDFC` (`Carryall=`, read at `0x0041CCA2`). Retail sets
that key only on `[HIND]`, a VehicleType, so the copy is dormant and not
ported.
```

## body_frame_counter

代码符号：`body_frame_counter`

```text
The body-animation counter (`FootClass+0x538`), a
[`BodyFrameCounter`] that `sim::animation` owns.

[`BodyFrameCounter`]: crate::sim::animation::BodyFrameCounter
```

## unit_firing_counter

代码符号：`unit_firing_counter`

```text
UnitClass+6C0, owned by sim::animation. FireAt seeds it even when
LimboLaunch has removed this Unit from Logic; Unlimbo preserves it.
```

## unit_death_counter

代码符号：`unit_death_counter`

```text
UnitClass+6D8, owned by sim::animation: the art `DeathFrames=` count
a lethal hit starts and Unit AI ends.
```

## owner

代码符号：`owner`

```text
The owning house (`TechnoClass+0x21C`), interned.
`TechnoClass::ChangeOwner @ 0x007014A0` moves it; here only the store's
owner-change path does ([`Self::set_owner_from_store`]).
```

## health

代码符号：`health`

```text
The object's health (`ObjectClass+0x6C`), a [`Health`] that
`combat::object_health` owns.
```

## estimated_health

代码符号：`estimated_health`

```text
Object+70: signed damage reservations/recovery, not an actual-HP cache.
Native constructors and map admission seed this from admitted health.
```

## category

代码符号：`category`

```text
The concrete class (`AbstractClass::What_Am_I`): Unit, Infantry,
Aircraft or Structure. Fixed at construction.
```

## veterancy

代码符号：`veterancy`

```text
The object's veterancy: the running accumulator every rank is sampled
from, and the rank last announced. `combat::veterancy` owns it.
```

## flashing

代码符号：`flashing`

```text
The flash countdown (`TechnoClass+0xF0`) the elite promotion, vt+0x148
Flash and team script action 50 seed. `sim::flashing` owns
it.
```

## is_voxel

代码符号：`is_voxel`

```text
Whether this actor uses a VXL/HVA model. Construction and live type
changes resolve it from the type's effective art ([`Self::is_voxel`]).
```

## deactivated

代码符号：`deactivated`

```text
Offline for want of a powering building (`TechnoClass+0x1C8`), a
[`Deactivation`] that `sim::powered_unit` owns.

[`Deactivation`]: crate::sim::powered_unit::Deactivation
```

## lifecycle

代码符号：`lifecycle`

```text
Independent, serialized ObjectClass lifecycle facts, an
[`ObjectLifecycle`] that `world::lifecycle` owns.
```

## in_playfield

代码符号：`in_playfield`

```text
The playfield membership (`TechnoClass+0x3D5`), a
[`PlayfieldMembership`] that `world::playfield_membership` owns.

[`PlayfieldMembership`]: crate::sim::world::PlayfieldMembership
```

## foot_air

代码符号：`foot_air`

```text
Foot's independent tracker Cell, slot-notification Cell and retained
airborne-vector membership. Only the shared Foot air owner writes them.
```

## locomotor

代码符号：`locomotor`

```text
Locomotor state — present on moving types, on every Infantry, and on
zero-speed Drive/Ship Units and Aircraft whose native class-local
payload still exists.
```

## navigation

代码符号：`navigation`

```text
FootClass-style owner navigation destination state.

Native `NavCom` is distinct from the active execution path, so this can
remain visible after a DriveTrack segment has cleared.
```

## flight_attitude

代码符号：`flight_attitude`

```text
Techno+2E8, ctor6F2E00 zero, saved70C354. Fly approach writes it;
landing and Aircraft unload consume it. Independent of body rocking
and of the active/suspended locomotor. Deterministic fixed radians.
```

## ion_blast_lift

代码符号：`ion_blast_lift`

```text
Foot+6B4, ctor4D343E zero; IonBlast53CF7F writes a signed pixel
lift. FootAI4DAECA clears it; Foot save4DBD7C retains it.
```

## foot_occupation_enabled

代码符号：`foot_occupation_enabled`

```text
The Foot occupation enable (`Foot+0x6B6`), an [`OccupationEnable`]
that `movement::foot_mark` owns. Unit's constructor (`0x007353CE`)
runs the Foot one that sets it.

[`OccupationEnable`]: crate::sim::movement::foot_mark::OccupationEnable
```

## lift

代码符号：`lift`

```text
The Magnetron lift's latches and links (Foot `+0x6AD`/`+0x6AE`,
Techno `+0x2AC`/`+0x2B0`), a [`LocomotorLift`] that `locomotor_lift`
owns.

[`LocomotorLift`]: crate::sim::locomotor_lift::LocomotorLift
```

## attack_target

代码符号：`attack_target`

```text
The object's target (`TechnoClass+0x2B4`), a [`TarCom`] that the class
target setter (`mission::concrete_effects`) writes.
```

## barrel_facing

代码符号：`barrel_facing`

```text
The turret heading, `TechnoClass+0x3A0` (SecondaryFacing), a
[`FacingClass`] that moves only through its own methods. VERA keeps
one for a `Turret=yes` unit and every aircraft: construction installs
it (`world_spawn::construction`) and a Fly order installs it on an
aircraft built without one ([`Self::ensure_fly_secondary_facing`]).
A building aims its [`Self::body_facing`] instead.

[`FacingClass`]: crate::sim::movement::FacingClass
```

## turret_rotation_latch

代码符号：`turret_rotation_latch`

```text
The turret rotation latch (`UnitClass+0x6AF`), a
[`TurretRotationLatch`] that `world::unit_post` owns.

[`TurretRotationLatch`]: crate::sim::world::unit_post::TurretRotationLatch
```

## last_fire_frame

代码符号：`last_fire_frame`

```text
The frame of the object's own last shot (`TechnoClass+0x120`), a
[`LastFireFrame`] that FireAt (`combat::world_fire`) writes.

[`LastFireFrame`]: crate::sim::combat::world_fire::LastFireFrame
```

## turret_rotate_latch

代码符号：`turret_rotate_latch`

```text
The turret rotation-sound latch (`TechnoClass+0x49C`), a
[`TurretRotateLatch`] that `world::turret_rotate_sound` owns.

[`TurretRotateLatch`]: crate::sim::world::TurretRotateLatch
```

## gattling

代码符号：`gattling`

```text
Gattling stage, value and report latch (`TechnoClass+0x140`,
`+0x144`, `+0x4B8`), owned by `combat::gattling`.
```

## building

代码符号：`building`

```text
The state only a Building has, a [`BuildingPart`] kept out of line
and only once written: by a Building, or by an Ares spotlight carrier.
```

## building_art

代码符号：`building_art`

```text
The Building's animation art: its AnimClass slots, their replay
marks, the damaged-art flag, its StorageClass art, the Stuff flag and
the Grand_Opening guard. `sim::building_art` owns it. Out of line,
and kept only once written, which only a Building does.
```

## ares_super_weapon

代码符号：`ares_super_weapon`

```text
Ares TechnoExt::SuperWeapon (+0xA0), the Super attached to this
Techno: SW_HunterSeeker::Activate's launch source on its seeker and
SW_EMPulse::Activate's firing Super on each cannon. The entity owns
its lifetime and save state.
```

## ares_super_target

代码符号：`ares_super_target`

```text
Ares TechnoExt::SuperTarget (+0xA4): the cell SW_EMPulse::Activate
(10071200) aims its cannon at, `TryGetCellAt`'s null for a cell off
the grid. Only written with [`Self::ares_super_weapon`].
```

## damage_fires

代码符号：`damage_fires`

```text
The damage-fire transition cache and its eight AnimClass slots
(`BuildingClass+0x5E8`, `+0x5C8..+0x5E4`), a [`DamageFires`] that
`sim::anim_class` owns. Out of line, and kept only once written,
which only a Building does.

[`DamageFires`]: crate::sim::anim_class::DamageFires
```

## on_bridge

代码符号：`on_bridge`

```text
ObjectClass::OnBridge (`Object+0x8C`), an [`OnBridge`] that
`movement::movement_bridge` owns.

[`OnBridge`]: crate::sim::movement::movement_bridge::OnBridge
```

## miner

代码符号：`miner`

```text
The harvester's hold, unload and harvest latches, a [`Miner`] that
`sim::miner` owns; construction installs it for a harvester type.
```

## cloak

代码符号：`cloak`

```text
The cloak state, progress and timers, a [`CloakRuntime`] that
`sim::cloak_disguise` owns; the cloak AI installs it for a cloakable
object.
```

## low_bridge_tube_state

代码符号：`low_bridge_tube_state`

```text
Foot's retained map tunnel byte, cursor and target. DrawIt and radio
test presence. [`Self::active_tube`] applies the signed movement gate.
`movement::tube_movement` owns the payload.
```

## capture_manager

代码符号：`capture_manager`

```text
Controller-owned reversible mind-control manager (`TechnoClass+0x2BC`),
owned by `capture_manager`. Capacity and ordered victim links are
authoritative runtime state; they cannot be reconstructed from the
victims' back-links.
```

## spawn_manager

代码符号：`spawn_manager`

```text
Spawn-manager pool carried by a `Spawns=` parent (V3 Launcher,
Dreadnought, Boomer, Aircraft Carrier, Destroyer). Mirrors the native
`TechnoClass+0x2D0` manager pointer: present iff `Spawns=` resolved.
```

## invulnerability

代码符号：`invulnerability`

```text
The IronCurtain or ForceShield state: the curtain's timer and its tint
stage. `None` until the first curtain; `Some` after it, nullifying all
damage (except healing) while the timer runs ([`is_invulnerable`]).
Applied by superweapon launch handlers; `superweapon::invulnerability`
owns it.

[`is_invulnerable`]: crate::sim::superweapon::invulnerability::is_invulnerable
```

## temporal

代码符号：`temporal`

```text
TemporalClass state (`TechnoClass+0x274` TemporalImUsing and `+0x278`
TemporalTargetingMe), written only by `temporal`.
```

## bomb

代码符号：`bomb`

```text
The Crazy Ivan bomb it carries (`ObjectClass+0x38` and its
`BombClass`), written only by `bomb`.
```

## berserk

代码符号：`berserk`

```text
Psychedelic/chaos runtime, separate from reversible mind control: a
[`BerserkState`] that `combat::receiver_health` owns.

[`BerserkState`]: crate::sim::combat::BerserkState
```

## pending_entry

代码符号：`pending_entry`

```text
The pending entry (`Unit+0x500`), a [`PendingEntry`] that
`docking::building_dock` owns.

[`PendingEntry`]: crate::sim::docking::building_dock::PendingEntry
```

## mover_facts

代码符号：`mover_facts`

```text
`OmniCrusher=`, `Crusher=`, `Accelerates=`, `OmniCrushResistant=` and
`ImmuneToRadiation=`, a [`MoverFacts`] that construction stamps.

[`MoverFacts`]: crate::sim::world::MoverFacts
```

## death

代码符号：`death`

```text
The dying mark, a [`TerminalLifetime`] that `world::lifecycle` owns.
Products derived from the entities (the movement pass's blocker plane
and block sets) follow it through the store's touch log, like any
other field.

[`TerminalLifetime`]: crate::sim::world::TerminalLifetime
```

## move_sound

代码符号：`move_sound`

```text
Foot+53C/+540 latch and countdown. The shared Foot sound owner alone
writes these; the process-local audio handle is not simulation state.
```

## crash

代码符号：`crash`

```text
The crash latch (`FootClass+0x425`/`+0x426`), a [`CrashLatch`] that
`world::crash` owns.
```

## sinking

代码符号：`sinking`

```text
Techno+3CD/+3CE retained sinking lifetime and prior Foot AI sound edge.
`world::sinking` owns mutations; this is independent of crash +425/+426.
```

## passenger_role

代码符号：`passenger_role`

```text
The passenger relation and cargo hold (`TechnoClass+0x114` CargoClass,
`+0x11C` Transporter, `+0x82` InOpenToppedTransport), a
[`PassengerRole`] that `sim::passenger` owns.
```

## bunker

代码符号：`bunker`

```text
Both ends of the tank-bunker reciprocal link, a [`BunkerLinks`] that
`docking::bunker_link` owns.

[`BunkerLinks`]: crate::sim::docking::bunker_link::BunkerLinks
```

## door

代码符号：`door`

```text
Shared Techno+350 door. Gate/factory/Unit consumers mutate it only
through this entity's DoorClass operations.
```

## behind_anim

代码符号：`behind_anim`

```text
The Behind indicator Anim (`TechnoClass+0x12C`) that
`game_entity::behind_indicator` owns.
```

## rocking

代码符号：`rocking`

```text
Optional body-rocking state only. Drive/Ship slope transitions belong
to their typed locomotor payloads. This defaults to `None` and becomes
present only when an explicit body-rocking producer activates it.
```

## mission

代码符号：`mission`

```text
Exact native-width Mission state, owned by `sim::mission`: all writes
pass through a named legacy compatibility adapter or the dormant
exact-authority surface.
```

## passive_scan

代码符号：`passive_scan`

```text
The passive target scan's timer, last frame and acquisition mark
(`TechnoClass+0x180`/`+0x188`, `+0x4FC`, `+0x50C`), a [`PassiveScan`]
that `techno_ai::target_scan` owns.

[`PassiveScan`]: crate::sim::world::PassiveScan
```

## parasite

代码符号：`parasite`

```text
The parasite fields: the ParasiteClass a dog or drone owns, the eater
attached to a victim, paralysis ([`parasite`](crate::sim::combat::parasite)).
```

## turret_anim_frame

代码符号：`turret_anim_frame`

```text
The voxel turret's animation counter (`TechnoClass+0x148`), a
[`TurretAnimCounter`] that `combat::gattling` owns.

[`TurretAnimCounter`]: crate::sim::combat::gattling::TurretAnimCounter
```

## cached_spatial_threat

代码符号：`cached_spatial_threat`

```text
Techno `+0x508`, a [`SpatialThreat`] that `sim::house_threat` owns.

[`SpatialThreat`]: crate::sim::house_threat::SpatialThreat
```

## buildingpart

代码符号：`BuildingPart`

```text
The `BuildingClass` state. A [`Sparse`] in [`GameEntity::building`] holds
it, so a unit's record carries one empty pointer and a Building reaches its
own state through that pointer. An unwritten part reads as its default,
which is what a unit holds; the one exception is the light an Ares
spotlight carrier keeps in `building_light`. Each field keeps its owning
module and visibility. Write a field only when its value changes, so a
unit's part stays unwritten.
```

## secret_lab_fallback

代码符号：`secret_lab_fallback`

```text
Building+6F4, constructor43B9B5 null; startup68C1B5 assigns a type
pointer and Load453FB0 swizzles it. Stock capture never rerolls the
reward; Ares's Place roll also writes it (`sim::secret_lab`).
```

## building_upgrades

代码符号：`building_upgrades`

```text
Building-owned upgrade count and installed type identities. Original
4409E2 consumes the temporary Building and retains only its type here.
```

## repairing

代码符号：`repairing`

```text
A building's repair byte (`BuildingClass+0x6E8`), a [`RepairByte`]
that `production::production_repair` owns.

[`RepairByte`]: crate::sim::production::RepairByte
```

## pending_building_fire

代码符号：`pending_building_fire`

```text
A building's delayed fire: a delayed shot, or a Prism support beam. A
[`BuildingDelayedFire`] that `techno_ai::building_missions` owns.

[`BuildingDelayedFire`]: crate::sim::world::BuildingDelayedFire
```

## prism_support_count

代码符号：`prism_support_count`

```text
The Prism master's recruited supporters (`BuildingClass+0x664`), a
[`PrismSupport`] that `techno_ai::building_missions` owns.

[`PrismSupport`]: crate::sim::world::PrismSupport
```

## building_body

代码符号：`building_body`

```text
Sole native Building+534/+538 body state; construction/sale use the
existing private StageClass and MissionLeaf ready byte.
```

## building_power_health_sample

代码符号：`building_power_health_sample`

```text
Building `+0x544`, a [`PowerHealthSample`] that `sim::power_system`
owns; a Building's alone is live.

[`PowerHealthSample`]: crate::sim::power_system::PowerHealthSample
```

## ai_placement_timer

代码符号：`ai_placement_timer`

```text
The wait before the building's computer factory tries its finished
object again, an [`AiPlacementTimer`] that `production::factory_ai`
owns.

[`AiPlacementTimer`]: crate::sim::production::AiPlacementTimer
```

## tesla_charge

代码符号：`tesla_charge`

```text
Building+66C charger pointers and +661 weapon latch, owned by
`sim::tesla_charging` independently of House power accounting.
```

## building_last_operational

代码符号：`building_last_operational`

```text
The last operational sample (`BuildingClass+0x6C8`), a
[`LastOperational`] that `world::gap_generator` owns.

[`LastOperational`]: crate::sim::world::LastOperational
```

## building_loss_index

代码符号：`building_loss_index`

```text
Building+53C, a signed index: constructor43B783 starts at zero,
InitManagers442C5C installs the owner's Country index, and damage44298B
records an attacker's House index. Sale44A1EF writes -1 before its
live callbacks; RecordKill70304D/7033C3 then suppress BuildingsLost.
```

## building_powered_center

代码符号：`building_powered_center`

```text
A `PowersUnit=` building's share in its house's powered centers
(`BuildingClass+0x662`), a [`PoweredCenter`] that `sim::powered_unit`
owns.

[`PoweredCenter`]: crate::sim::powered_unit::PoweredCenter
```

## building_has_engineer

代码符号：`building_has_engineer`

```text
HasEngineer (`BuildingClass+0x6CC`), a [`HasEngineer`] that
`sim::building_art` owns.

[`HasEngineer`]: crate::sim::building_art::HasEngineer
```

## building_light

代码符号：`building_light`

```text
The `HasSpotlight=` fact and the owned BuildingLight, a
[`BuildingLight`] that `world::lifecycle` owns.

[`BuildingLight`]: crate::sim::world::BuildingLight
```

## natural_particle_system

代码符号：`natural_particle_system`

```text
The `NaturalParticleSystem=` link (`TechnoClass+0x30C`, written only
by BuildingClass code): Unlimbo and the cloak's fade-in build it
([`Simulation::construct_natural_particle_system`]), the fade-out
deletes it, and a yellow hit slows it.

[`Simulation::construct_natural_particle_system`]: crate::sim::world::Simulation::construct_natural_particle_system
```

## destroy_smoke_particle_system

代码符号：`destroy_smoke_particle_system`

```text
The destroy-smoke link (`TechnoClass+0x320`) DestructionEffects
fills once (`0x00441EF6`); nothing else reads it.
```

## pending_c4_detonation

代码符号：`pending_c4_detonation`

```text
Shared Building C4/PostMortem detonation latch: the marker `+0x6DF`
with its C4Timer (`+0x528`) and C4AppliedBy (`+0x540`). The C4 plant
(`sim::c4_plant`) owns one producer; qualifying delayed-death receiver
results own the other. The Building LogicVector visit consumes expiry
synchronously (`Simulation::tick_pending_building_detonation`) and
keeps the marker, except a bridge repair hut's, which clears it.
IronCurtain/ForceShield entry cancels it. A [`C4Detonation`] that
`sim::c4_plant` owns.

[`C4Detonation`]: crate::sim::c4_plant::C4Detonation
```

## has_been_captured

代码符号：`has_been_captured`

```text
A building's HasBeenCaptured byte (`BuildingClass+0x6E3`), a
[`HasBeenCaptured`] that `crew_survival` owns.

[`HasBeenCaptured`]: crate::sim::crew_survival::HasBeenCaptured
```

## no_survivor

代码符号：`no_survivor`

```text
A building's NoSurvivor byte (`BuildingClass+0x6E0`), a
[`NoSurvivor`] that `crew_survival` owns.

[`NoSurvivor`]: crate::sim::crew_survival::NoSurvivor
```

## building_gate

代码符号：`building_gate`

```text
Runtime state for `Gate=yes` building passability.

Native gate passability4525F0 accepts only mission `0x18` plus stable-open helper
state. Opening and closing gates are still blockers for the same check.
```

## bunker_runtime

代码符号：`bunker_runtime`

```text
Tank-bunker install state machine. `Some` on `Bunker=yes` buildings from
spawn (state `Idle` when empty); its presence marks the entity as a tank
bunker. Drives entry admission → install.
```

## seldom

代码符号：`Seldom`

```text
The part of an object's record its own turn does not read each step:
state read on orders, on events, by other objects or when drawing. It is
stored apart from [`GameEntity`], so a turn's walk of the main part stays
small. Code reaches a field here through the named part, as
`entity.seldom.field`.
```

## native_unique_id

代码符号：`native_unique_id`

```text
AbstractClass+10, assigned by the concrete constructor after the base
Techno Scenario word (Unit735454 / Building43BA15). May wrap or duplicate;
stable handles remain the reference and storage authority.
```

## useless

代码符号：`useless`

```text
Techno+3D0: TechnoClass::Constructor `0x006F2B40` clears it at
`0x006F2F3D`; UnitClass::Mission_Harvest `0x0073E5E0` sets/clears it at
`0x0073E8FA`/`0x0073E925`, and the repair depot reads it at
`0x0044C4BC`. This belongs to common Techno state, not the optional
`Miner`, because owner changes retain it and the depot consumes it.
```

## production_start_price

代码符号：`production_start_price`

```text
Techno+300: constructor6F2EA4 initializes zero. Factory StartProduction
4C9DED retains its owner's Cost_Of quote; Grand_Opening446AF2 consumes
it independently of remaining debt and later House discounts (gamemd).
```

## techno_ctor_random_word

代码符号：`techno_ctor_random_word`

```text
Low word of the one raw Scenario RNG draw performed by the active-retail
`TechnoClass` constructor (`0x006F3254`, stored at native `+0x3C8`).
Later report-selection consumers read this persistent value; placement
failure never refunds the draw.
```

## object_group

代码符号：`object_group`

```text
gamemd.exe TechnoClass::Constructor @0x006F2B40 stores -1 at6F2D0F.
One signed +214 owner for scenario recruitment and, outside network
games, local control groups (`local_control_group` holds a network
game's). Team removal, Limbo and ChangeOwner preserve it; raw Save70C250 and
Load70BF50 retain it with the rest of the concrete object body.
```

## local_control_group

代码符号：`local_control_group`

```text
VERA network adaptation: a network game's group key (TeamAssign731060)
writes the local player's slot here, not +214. Natively that store is
local to one client, so +214 would split Recruit6EAA90,
WakeupGroup6E03B0 and the state hash between peers. Every +214 write
replaces it. Not saved: a network match refuses saved-game loads.
```

## discovery

代码符号：`discovery`

```text
The client-relative discovery bytes (`+0x41A..+0x41C`), a
[`TechnoDiscoveryHistory`] that `world::lifecycle` owns.

[`TechnoDiscoveryHistory`]: crate::sim::world::TechnoDiscoveryHistory
```

## barrel_elevation

代码符号：`barrel_elevation`

```text
The barrel elevation, `TechnoClass+0x370`, the first of the three
FacingClasses (the body is `+0x388`, the turret `+0x3A0`,
[`Self::barrel_facing`]). The TechnoClass constructor builds it at 0
turning at rate 3 (`0x006F2EDE..0x006F2EE6`, `0x004C91E0`), and
[`Self::unlimbo_barrel_elevation`] levels and aims it. `UnitClass::DrawVoxelBody`
pitches the barrel voxel by it (`0x0073BB77..0x0073BBAC`); nothing in
a unit's simulation reads it.

Mission_Missile's EMP cannon `Set`s (`0x0044CE1D`, `0x0044CEE2`,
`0x0044CF7A`) and their reader are [`Self::set_barrel_elevation`]'s.
The other building writers (the constructor's `Set`s at `0x0043BA5E`
and `0x0043BACB`, Sell's `Set_Current` at `0x0044A08C`, an MCV
deploy's `Set_Current` at `0x00739827`) are not ported.
```

## unit_follower

代码符号：`unit_follower`

```text
UnitClass+6C8. The constructor clears this next-Unit reference at
7353EC; the map reader74368C, ChangeOwner7463A0 and Find_Path4D3920
share it with the accelerating Drive/Ship speed hand-off (4B1218 /
6A08E0) and IsTrain Stop_Moving (4AFE4D / 69F55D).
```

## is_unit_follower

代码符号：`is_unit_follower`

```text
UnitClass+6D0, constructed false at7353F8. This retained byte is
independent of incoming links: PointerExpired7446E0 clears only the
reference, and ChangeOwner7463A0 writes the byte separately (gamemd).
```

## initial_owner

代码符号：`initial_owner`

```text
The Techno constructor's House argument, retained at +0x14C
(`0x006F322B..0x006F3241`). ChangeOwner never replaces it; Building's
capture-sale tail compares it with the current owner (4492EF).
Houses remain registered for the scenario's lifetime.
```

## type_facts

代码符号：`type_facts`

```text
Facts the object's type fixes (its foundation and a building's base
and cell-list inputs), a [`TypeFacts`] that construction stamps.

[`TypeFacts`]: crate::sim::world::TypeFacts
```

## crate_multipliers

代码符号：`crate_multipliers`

```text
The armor and firepower crate multipliers (`Techno+0x158`, `+0x160`),
a [`CrateMultipliers`] that the crate arms own.

[`CrateMultipliers`]: crate::sim::crates::CrateMultipliers
```

## tracking_facts

代码符号：`tracking_facts`

```text
The type facts the house counts and the score test (`DontScore=` and
the rest), a [`TrackingFacts`](crate::sim::house_tracking::TrackingFacts)
that construction stamps.
```

## house_tracking_latches

代码符号：`house_tracking_latches`

```text
Native infantry total-count latches (`Techno+0x438/+0x439`), owned by
`sim::house_tracking`. The constructor starts both clear; Add_Tracking
sets the once-counted latch when it adds House+0x2F4.
```

## wh_anim_remaining_creation_interval

代码符号：`wh_anim_remaining_creation_interval`

```text
Phobos `TechnoExt::WHAnimRemainingCreationInterval`: shared by every
interval-bearing warhead this Techno fires.
```

## sight

代码符号：`sight`

```text
The raw signed type `Sight=`, a [`SightFacts`] that
`sim::vision` owns.

[`SightFacts`]: crate::sim::vision::SightFacts
```

## sight_refresh_timers

代码符号：`sight_refresh_timers`

```text
Foot65C/664 high-flying sight refresh timer, virtualized per viewer.
Independent of the retained sight-admission latch and stored footprint.
```

## selection

代码符号：`selection`

```text
IsSelected (`ObjectClass+0x83`), a [`Selection`] that the Select and
Deselect owners (`world::world_commands`) write.

[`Selection`]: crate::sim::world::Selection
```

## in_logic_vector

代码符号：`in_logic_vector`

```text
IsInLogic (`ObjectClass+0x98`), a [`LogicMembership`] that
`world::logic_vector` owns. Not saved: a load rebuilds it from the saved
vector order.

[`LogicMembership`]: crate::sim::world::LogicMembership
```

## mission_only

代码符号：`mission_only`

```text
Techno `+0x3D4`, a [`MissionOnly`] that `sim::aircraft` owns.

[`MissionOnly`]: crate::sim::aircraft::MissionOnly
```

## on_carryall

代码符号：`on_carryall`

```text
Foot `+0x424` IsOnCarryall, an [`OnCarryall`] that
`sim::aircraft::carryall` owns.

[`OnCarryall`]: crate::sim::aircraft::carryall::OnCarryall
```

## removal_facts

代码符号：`removal_facts`

```text
The type facts the removal paths read (Limbo's dirty-rect branch and
`Occupier=`), a [`RemovalFacts`] that `world::lifecycle` owns.

[`RemovalFacts`]: crate::sim::world::RemovalFacts
```

## kill_record

代码符号：`kill_record`

```text
The kill credit and the closed-record guard, a [`KillRecord`] that
`combat::record_kill` owns.

[`KillRecord`]: crate::sim::combat::KillRecord
```

## distributed_fire

代码符号：`distributed_fire`

```text
Techno's runtime accepted candidate/score pairs and fired history.
The private owner writes them; normal native-like Load clears them.
```

## drop_credit

代码符号：`drop_credit`

```text
The drop's and the Chrono Warp's kill credit (Techno `+0x427`,
`+0x428`, `+0x42C`), a [`DropCredit`] that `locomotor_lift` owns.

[`DropCredit`]: crate::sim::locomotor_lift::DropCredit
```

## setter_force_reassign

代码符号：`setter_force_reassign`

```text
Techno+0x1F8, a [`SetterForceReassign`] that `movement::track_path`
owns.

[`SetterForceReassign`]: crate::sim::movement::SetterForceReassign
```

## chrono_warp_delay

代码符号：`chrono_warp_delay`

```text
Techno+0x284, a [`ChronoWarpDelay`] that `movement::teleport_movement`
owns.

[`ChronoWarpDelay`]: crate::sim::movement::teleport_movement::ChronoWarpDelay
```

## turret_selection

代码符号：`turret_selection`

```text
The current weapon and turret (`TechnoClass+0x138`, `+0x124`) and the
charge turret's saved rearm (`+0x2F8`), a [`TurretSelection`] that
`game_entity::gunner` owns.

[`TurretSelection`]: gunner::TurretSelection
```

## radio_contacts

代码符号：`radio_contacts`

```text
RadioClass-style live contacts for this entity, stored as stable IDs.
Used by runtime building-entry/pathing exceptions such as contacted
war factory exits and refinery dock entry. Kept per mover; a building
being contacted does not globally relax passability for unrelated units.
`sim::radio` owns the slots (`RadioClass+0xE4`/`+0xE8`).
```

## tether

代码符号：`tether`

```text
The tether latch (`TechnoClass+0x418`), a [`Tether`] that `sim::radio`
owns.

[`Tether`]: crate::sim::radio::Tether
```

## ai_sell_repair

代码符号：`ai_sell_repair`

```text
The computer's sale and repair inputs (`TechnoClass+0x3D1`,
`BuildingClass+0x6DC`, `+0x6CB`), an [`AiSellRepair`] that
`production::production_repair` owns.

[`AiSellRepair`]: crate::sim::production::AiSellRepair
```

## suppress_deploy_voice

代码符号：`suppress_deploy_voice`

```text
Techno `+0x4F8`, a [`DeployVoiceSuppression`] that
`world::selection_voice` owns.

[`DeployVoiceSuppression`]: crate::sim::world::DeployVoiceSuppression
```

## rearm_timer

代码符号：`rearm_timer`

```text
The rearm countdown (`TechnoClass+0x2EC`), a [`RearmTimer`] whose
writers `combat::rof` documents.

[`RearmTimer`]: crate::sim::combat::rof::RearmTimer
```

## radar_combat_flash

代码符号：`radar_combat_flash`

```text
The radar combat flash countdown (`TechnoClass+0x174`). The
constructor starts it at the current frame with no duration
(`0x006F2C1C..0x006F2C28`); ReceiveDamage restarts it with
`[General] RadarCombatFlashTime=` (`0x00701FA6..0x00701FC8`). Only the
radar reads it, so the world hash leaves it out.
```

## weapon_burst

代码符号：`weapon_burst`

```text
Techno+3B8 burst and +43C radial launch indices, owned by
`combat::burst`. Only the burst index resets on a null target.
```

## slave

代码符号：`slave`

```text
The slave side of `SlaveManagerClass`: the master whose manager holds
this slave (`TechnoClass+0x2DC`), and the Storage (`+0x33C`) of any
object without a `miner`, written only by `sim::slave_manager`.
```

## mega_mission

代码符号：`mega_mission`

```text
The Foot's MegaMission order, the attack-move (`FootClass +0x5C4..+0x5D1`),
owned by `sim::mission::mega_mission`.
```

## disguise

代码符号：`disguise`

```text
Core disguise identity, timestamp, and reveal tuple, owned by
`cloak_disguise`.
```

## spawn_owner_id

代码符号：`spawn_owner_id`

```text
A spawned child's SpawnOwner (`TechnoClass+0x2D4`), a [`SpawnOwner`]
that `spawn_manager` owns.

[`SpawnOwner`]: crate::sim::spawn_manager::SpawnOwner
```

## airstrike

代码符号：`airstrike`

```text
Techno+294 owned manager or borrowed plane/building link; Airstrike
owns both the relationship and its cancellation/removal lifecycle.
```

## mind_control

代码符号：`mind_control`

```text
The victim side of mind control (`TechnoClass+0x2C0` MindControlledBy,
`+0x2C8` the ring anim), written only by `capture_manager`.
```

## building_entry

代码符号：`building_entry`

```text
Foot `+0x68F..+0x691`, cleared by the Foot constructor
(`0x004D33D2..0x004D33DE`) and written only by `sim::building_entry`.
```

## ammo

代码符号：`ammo`

```text
Shared signed Techno+0x2FC, with aircraft release/dock state where
applicable. The `ammo` owner exposes the count's native mutations.
```

## ammo_reload_timer

代码符号：`ammo_reload_timer`

```text
Techno+1FC/+204, constructed running at (binary frame,0) by
TechnoClass6F2CE7..6F2CF3. Independent of the weapon rearm clock.
```

## sub_cell

代码符号：`sub_cell`

```text
The spot an infantryman holds in its cell, an [`InfantrySpot`] cache
that `movement::foot_mark` owns.

[`InfantrySpot`]: crate::sim::movement::foot_mark::InfantrySpot
```

## crushable_facts

代码符号：`crushable_facts`

```text
`Crushable=` and `DeployedCrushable=`, a [`CrushableFacts`] that
construction stamps.

[`CrushableFacts`]: crate::sim::world::CrushableFacts
```

## native_crush_immunity

代码符号：`native_crush_immunity`

```text
Techno `+0x2A4`, a [`CrushImmunity`] that `sim::deploy` owns.

[`CrushImmunity`]: crate::sim::deploy::CrushImmunity
```

## display_type_override

代码符号：`display_type_override`

```text
The image a harvester shows while it unloads, an [`UnloadImage`] that
`miner::refinery_dock` owns.

[`UnloadImage`]: crate::sim::miner::UnloadImage
```

## capture_infantry_type_index

代码符号：`capture_infantry_type_index`

```text
Techno `+0x338`, a [`CapturedInfantryType`] that `world::world_orders`
owns.

[`CapturedInfantryType`]: crate::sim::world::CapturedInfantryType
```

## idle_wander

代码符号：`idle_wander`

```text
A Unit's `IdleWanderDirection` (`+0x6D4`), an [`IdleWander`] that
`sim::visceroid` owns.

[`IdleWander`]: crate::sim::visceroid::IdleWander
```

## nominal_survivor

代码符号：`nominal_survivor`

```text
Infantry+6D9, initialized clear at517A98. Building crew producers
mark it before death Unlimbo443127 or after sale Unlimbo44A747;
placement, ownership transfer and removal never clear it.
```

## deploy_attachment

代码符号：`deploy_attachment`

```text
The deploy animation (`TechnoClass+0x130`) and Jumpjet landing request
(`+0x134`), a [`DeployAttachment`] that `game_entity::simple_deploy`
owns.

[`DeployAttachment`]: simple_deploy::DeployAttachment
```

## mcv_deploy_pending

代码符号：`mcv_deploy_pending`

```text
Unit+0x68C: runtime Deploy continuation, not the type's DeployToFire;
a [`DeployContinuation`] that `mcv_deploy` owns.

[`DeployContinuation`]: crate::sim::mcv_deploy::DeployContinuation
```

## foot_retarget_after_stop

代码符号：`foot_retarget_after_stop`

```text
Foot `+0x688`, a [`RetargetAfterStop`] that `combat::greatest_threat`
owns.

[`RetargetAfterStop`]: crate::sim::combat::greatest_threat::RetargetAfterStop
```

## suspended_attack_target

代码符号：`suspended_attack_target`

```text
SuspendedTarCom (`TechnoClass+0x2B8`), a [`SuspendedTarget`] that
`mission::authority` owns.

[`SuspendedTarget`]: crate::sim::mission::authority::SuspendedTarget
```

## base_defense_response

代码符号：`base_defense_response`

```text
Active House/base-defence recruitment, archive and attacker-cooldown
bytes. Snapshot migration defaults reproduce Techno construction.
```

## spark_particle_system

代码符号：`spark_particle_system`

```text
The actual Spark system link (`TechnoClass+0x308`), shared by
FireAt and Cyborg AI; particles::spawn owns its mutations.
```

## fire_particle_system

代码符号：`fire_particle_system`

```text
The Fire system link (`TechnoClass+0x304`) FireAt's
`UseFireParticles` arm creates (`0x006FF1A7`). It is released by
[`Self::release_fire_particle_system`].
```

## railgun_particle_system

代码符号：`railgun_particle_system`

```text
The Railgun system link (`TechnoClass+0x314`) FireAt's `IsRailgun`
arm creates; it gates the next railgun shot until the system expires.
```

## damage_smoke_system_id

代码符号：`damage_smoke_system_id`

```text
The damage-Smoke system handle (`TechnoClass+0x310`), a
[`DamageSmoke`] that `particles::spawn` owns.

[`DamageSmoke`]: crate::sim::particles::spawn::DamageSmoke
```

## transport_unload_keep_count

代码符号：`transport_unload_keep_count`

```text
The passengers a transport's Unload keeps aboard (`UnitClass+0x6E4`),
an [`UnloadKeep`] that `transport_unload` owns.

[`UnloadKeep`]: crate::sim::transport_unload::UnloadKeep
```

## ares

代码符号：`ares`

```text
The Ares 3.0 TechnoExt and BuildingExt state, an [`AresPart`] kept out
of line and only once Ares code writes it.
```

## arespart

代码符号：`AresPart`

```text
The Ares 3.0 extension state of an object (its TechnoExt and BuildingExt
fields). A [`Sparse`] in [`Seldom::ares`] holds it, and only code that
runs while Ares plays ([`RuleSet::ares`]) writes it, so a stock game's
objects read the shared default and store nothing. Each field keeps its
owning module and visibility.

[`RuleSet::ares`]: crate::rules::ruleset::RuleSet::ares
```

## attached_firepower

代码符号：`attached_firepower`

```text
Ares100460A0's derived `Techno+0x160` and `+0x158`, while the
attachments make them differ from the permanent crate baselines
(Ext+80 and Ext+88, [`CrateMultipliers`]); `None` reads the baseline.
Owned by attach_effect.

[`CrateMultipliers`]: crate::sim::crates::CrateMultipliers
```

## attached_speed

代码符号：`attached_speed`

```text
Ares100460A0's derived Foot `+0x580`, likewise against the Ext+90
baseline; set together with `FootSpeedState`'s `attached` byte.
```

## attached_cloak

代码符号：`attached_cloak`

```text
Ares RecalculateStats1004617D/1004613B ORs descriptor+38 into the
raw cloak capability, leaving the permanent crate Ext+98 alone
([`StealthAbility`](crate::sim::cloak_disguise::StealthAbility)).
```

## ares_secret_lab_placed

代码符号：`ares_secret_lab_placed`

```text
Ares BuildingExt+0x50 `SecretLab_Placed` (constructor false): the
lab's UpdateSecretLab (10013700) has rolled its boon
(`sim::secret_lab`).
```

## original_factory_country

代码符号：`original_factory_country`

```text
Ares3.0 TechnoExt+40, initialized by1004A776..1004A791 and
transferred by10045B54. Capture preserves this Country identity.
```

## ares_wave_weapon_slot

代码符号：`ares_wave_weapon_slot`

```text
Ares3.0 TechnoExt+8 `idxSlot_Wave`: the weapon index (a BYTE) of the
last wave this object fired. CreateWave 10055160 writes it before the
WaveClass constructor; WaveClass_Update_Beam 10057290 reads it for the
owner's range test and GetFLH.
```

## ares_prism

代码符号：`ares_prism`

```text
A building's Ares Prism network (BuildingExt `+0x10`), an
[`AresPrismForwarding`] that `techno_ai::building_missions` owns.

[`AresPrismForwarding`]: crate::sim::world::AresPrismForwarding
```

## ares_chronoshifting

代码符号：`ares_chronoshifting`

```text
An Ares chronoshifted building (BeingWarpedOut `+0x270` with
BuildingExt `AboutToChronoshift`), from the ChronoWarp's arm until
ChronoWarpStateMachine puts it back (`superweapon::chronosphere`).
```

## ares_drop_pod

代码符号：`ares_drop_pod`

```text
The DropPod locomotor an Ares DropPod launch gives a Foot
(TechnoExt::CreateWithDroppod `10044030`), piggybacking the Foot's
own locomotor until it lands (`superweapon::drop_pod`).
```

## ares_alt_occupation

代码符号：`ares_alt_occupation`

```text
Ares 3.0 TechnoExt `AltOccupation` (`+0x99`, set at `+0x9A`): whether
a Unit's last raw mark (vt+0xF0) chose the deck plane, which its next
unmark also clears. Only `Simulation::track_raw_mark_at` writes it.
```

## powered_by

代码符号：`powered_by`

```text
Ares TechnoExt+1C PoweredUnitClass of a `PoweredBy=` type, owned by
`sim::powered_by`.
```

## radar_jam

代码符号：`radar_jam`

```text
Ares TechnoExt+18 JammerClass and BuildingExt+40 RegisteredJammers,
owned by `sim::radar_jammer`.
```

## sensor_array_counter

代码符号：`sensor_array_counter`

```text
Ares BuildingExt+4C SensorArrayActiveCounter, owned by
`sim::sensor_lifecycle`.
```

## ares_dock_reload_timers

代码符号：`ares_dock_reload_timers`

```text
Ares BuildingExt DockReloadTimers, owned by
`sim::docking::airfield_reload`.
```

## ares_firestorm_wall

代码符号：`ares_firestorm_wall`

```text
A firestorm wall section's FirestormWallFrame (Building+0x61C),
owned by `sim::ares_firestorm`.
```

## sonar_timer

代码符号：`sonar_timer`

```text
Ares TechnoExt+0x44 SonarTimer (constructor stopped): while it runs,
CloakDisallowed (10043A40) keeps the object from cloaking.
SW_SonarPulse::Activate100753A0 and the warhead `Sonar.Duration`
aftermath (1004AB50, `vehicle_theft::driver_kill`) extend it.
```

## ares_disable_weapons

代码符号：`ares_disable_weapons`

```text
Ares TechnoExt+50 DisableWeaponTimer (allocator 10042CA0: StartTime
-1, TimeLeft 0). The ReceiveDamage aftermath starts it with
`DisableWeapons.Duration` (`vehicle_theft::driver_kill`); GetFireError
answers Rearm while it runs (`combat::fire_error_world`).
```

## ares_self_heal_combat

代码符号：`ares_self_heal_combat`

```text
Ares TechnoExt+0x5C SelfHealingCombatTimer (StartTime -1, TimeLeft
0). The ReceiveDamage aftermath starts it with the type's
`SelfHealing.CombatDelay` (`vehicle_theft::driver_kill`); while it
runs, GetSelfHealAmount (10044E80, `combat::veterancy`) heals nothing.
```

## display_production_to

代码符号：`display_production_to`

```text
A building's DisplayProductionTo (`BuildingClass+0x210`), which only
Ares writes: a [`DisplayProductionTo`] that `sim::spy_infiltration`
owns.

[`DisplayProductionTo`]: crate::sim::spy_infiltration::DisplayProductionTo
```

## ares_raid

代码符号：`ares_raid`

```text
A building's Ares `OwnerBeforeRaid` (BuildingExt `+0x8`), a
[`RaidState`] that `sim::ares_garrison` owns.

[`RaidState`]: crate::sim::ares_garrison::RaidState
```

## ares_initial_payload

代码符号：`ares_initial_payload`

```text
The Ares TechnoExt `PayloadCreated` (`+0x9E`), an
[`InitialPayloadState`] that `sim::ares_transports` owns.

[`InitialPayloadState`]: crate::sim::ares_transports::InitialPayloadState
```

## cash_upgrade_timers

代码符号：`cash_upgrade_timers`

```text
Ares BuildingExt CashUpgradeTimers (`+0x54`, `+0x60`, `+0x6C`): one
per upgrade slot, at TimerStruct's default (no anchor, nothing left)
until Ares' ProduceCash hooks start them (`sim::credit_income`).
Hashed while started.
```

## factory_plant_multiplier

代码符号：`factory_plant_multiplier`

```text
The type's Ares `FactoryPlant.Multiplier` when it is not 1.0, retained
beside the object's tracking facts, whose `Cost_Of` reads it
(`sim::house_tracking::retained_plant_multiplier`). Hashed while set.
```

## shield

代码符号：`shield`

```text
Read-only Phobos shield state for presentation. Construction and the
shield owner retain simulation-side mutation authority.
```

## is_nominal_survivor

代码符号：`is_nominal_survivor`

```text
Infantry+6D9: building survivor identity, not Type.Nominal.
Added_To_Game502C3C skips its active counter; UI-name51F2C0 uses
TXT_TECHNICIAN. The flag persists across placement and capture.
```

## ares_chronoshifting_1

代码符号：`ares_chronoshifting`

```text
Whether an Ares ChronoWarp holds this building warped out. Only Ares
code writes it, so in a game Ares doesn't play in it stays false.
```

## begin_ares_drop_pod

代码符号：`begin_ares_drop_pod`

```text
LocomotionClass::ChangeLocomotorTo(DropPod) (`10044083..100440FA`):
a fresh DropPod locomotor piggybacks the Foot's own.
```

## end_ares_drop_pod

代码符号：`end_ares_drop_pod`

```text
The landed pod's End_Piggyback (`0x004B5CEE`): the Foot's own
locomotor is current again.
```

## ares_alt_occupation_1

代码符号：`ares_alt_occupation`

```text
The plane this Unit's last raw mark chose (TechnoExt `AltOccupation`),
`true` for the deck, while that mark stands.
```

## set_unit_delivery_base_normal

代码符号：`set_unit_delivery_base_normal`

```text
Ares PlaceUnits' (10075A60) `Deliver.BaseNormal=no` mark. Only Ares
code calls it, so in a game Ares doesn't play in every building keeps
its base space.
```

## validate_ares_compatibility

代码符号：`validate_ares_compatibility`

```text
Saved extension effects must be admitted by the game that resumes
them: a game Ares plays in (`ares`, [`RuleSet::ares`]).
Keep the raw delivery override private to its entity owner.

[`RuleSet::ares`]: crate::rules::ruleset::RuleSet::ares
```

## stamp_scoring_flags

代码符号：`stamp_scoring_flags`

```text
The lifecycle and scoring paths read these inputs without a RuleSet.
Construction and live type stores bind them as part of the type projection.
```

## house_tracking_latches_1

代码符号：`house_tracking_latches`

```text
The infantry house-total latches (`Techno+0x438/+0x439`). Only
`sim::house_tracking` can change them; the mutable borrow exists so
that owner can reach the latches stored on the object.
```

## start_prism_support_downtime

代码符号：`start_prism_support_downtime`

```text
Ares BuildingClass_FireLaser (10016490) starts this clock (YRpp's
`ReloadTimer`, Techno+1FC) with a Prism support beam's downtime.
```

## reduce_ammo_for_damage

代码符号：`reduce_ammo_for_damage`

```text
Techno ReceiveDamage701ADB..701B62, after the early immunity gates
and before the bunker/warhead gates. StartReloading is unconditional
after the count write; its own full-count check decides the timer.
```

## start_reloading_ammo

代码符号：`start_reloading_ammo`

```text
TechnoClass::StartReloading6FB080: current type/count, signed raw
frames and wrapping integer products; a full count leaves the clock.
```

## reload_unit_ammo

代码符号：`reload_unit_ammo`

```text
UnitClass::Reload736CA0, reached at UnitAI736689 only. MobileFire=no
uses ILocomotion+10; a moving positive clock is re-anchored, not paused.
The inherited Techno Reload6FB010 then adds at most one round, or
Ares' amount when Ares plays (`ares`, see [`Self::reload_techno_ammo`]).
```

## reload_unit_ammo_writes

代码符号：`reload_unit_ammo_writes`

```text
Whether [`Self::reload_unit_ammo`] can change anything at `now`, or
answers its missing-locomotor error: a moving Unit without
`MobileFire=` re-anchors a running clock, and a round can reload.
```

## reload_techno_ammo

代码符号：`reload_techno_ammo`

```text
gamemd.exe TechnoClass::Reload0x006FB010, shared by Unit's override
and Ares InfantryClass_Update_Reload10047980 (gamemd51BCB2). When
Ares plays (`ares`, [`RuleSet::ares`]), its ReloadAmount (10047A70,
hook 0x6FB05B) sets the rounds in place of one.

[`RuleSet::ares`]: crate::rules::ruleset::RuleSet::ares
```

## visual_character

代码符号：`visual_character`

```text
Native703860 base decision through the shared cloak owner. Accepted
Technos have one real owner; retained +41A belongs to discovery, not cloak.
`owned_by_current_house` is that +41A as the caller reads it: drawing
the actual byte, shared decisions
[`Simulation::shared_owned_by_current_house`](crate::sim::world::Simulation::shared_owned_by_current_house).
A Building with a nonzero fade stage (`+0x6ED`) answers through its
own override (`BuildingClass::GetVisualState @ 0x004544A0`).
```

## building_cloak_stage

代码符号：`building_cloak_stage`

```text
A Building's fade stage, `BuildingClass+0x6ED` (0 opaque, 15 faded
out); 0 for every other object.
```

## door_rests

代码符号：`door_rests`

```text
Whether the door stands open or closed: [`Self::door_advances`] is
false at every frame.
```

## pending_entry_1

代码符号：`pending_entry`

```text
The pending entry (`Unit+0x500`); see [`PendingEntry`].

[`PendingEntry`]: crate::sim::docking::building_dock::PendingEntry
```

## cached_spatial_threat_1

代码符号：`cached_spatial_threat`

```text
Techno `+0x508`; see [`SpatialThreat`].

[`SpatialThreat`]: crate::sim::house_threat::SpatialThreat
```

## infantry_sprite_pose

代码符号：`infantry_sprite_pose`

```text
Read native Doing and shared +F8 for SHP drawing, including actions
absent from the generic sequence vocabulary. Presentation never advances
this clock or owns a writable copy of its progress. Doing-1 is retained;
the frame-selector caller owns its native default-action selection.
Serves the Infantry draw-frame selector `0x00518D80`: Doing `+0x6C4`, and
the Stage value `+0xF8` it takes modulo the count (`0x00518E08..0x00518E21`).
```

## clear_live_path_head

代码符号：`clear_live_path_head`

```text
Invalidate the one live Foot path head. Native callers write
Foot+5E0=-1; retained suffix/reference words and the destination
remain intact.
```

## sub_cell_1

代码符号：`sub_cell`

```text
The spot an infantryman holds in its cell; see the field.
VERA-only: the `InfantrySpot` placement cache; natively the coordinate's
in-cell offset carries the spot (`0x00481180`).
```

## archive_target

代码符号：`archive_target`

```text
`TechnoClass::ArchiveTarget` (`Techno+0x218`): the base-defence
responder's post, a harvester's archived ore cell and a factory's
rally point share this one field, stored in
[`BaseDefenseResponseState`].
```

## deploy_voice_suppressed

代码符号：`deploy_voice_suppressed`

```text
Techno `+0x4F8`; see [`DeployVoiceSuppression`].

[`DeployVoiceSuppression`]: crate::sim::world::DeployVoiceSuppression
```

## is_mission_only

代码符号：`is_mission_only`

```text
Techno `+0x3D4`; see [`MissionOnly`].

[`MissionOnly`]: crate::sim::aircraft::MissionOnly
```

## is_on_carryall

代码符号：`is_on_carryall`

```text
Foot `+0x424` IsOnCarryall: a Carryall carries this object
(`sim::aircraft::carryall`).
```

## retain_aircraft_unlimbo_control

代码符号：`retain_aircraft_unlimbo_control`

```text
AircraftUnlimbo4143A8..4143F2, only after Foot placement succeeds.
GetWeapon(0) uses the same tier/slot authority as production combat.
```

## finish_aircraft_unlimbo

代码符号：`finish_aircraft_unlimbo`

```text
The rest of AircraftClass::Unlimbo's tail, after the retained +3D4
([`Self::retain_aircraft_unlimbo_control`]): the Stage restarts at 0
with rate 1 (`0x0041441C..0x00414444`), then SetSpeedFraction
(vt+0x544, Foot `0x004D3710`) takes 1.0 when GetHeight (vt+0x1C8) is
the type's FlightLevel (vt+0xBC), else 0 (`0x0041444E..0x0041448A`).
Native comparison: tools/spatial_oracle/aircraft_unlimbo_height.json.
```

## owner_1

代码符号：`owner`

```text
Indexed ownership. Live transfers go through Simulation's owner lifecycle
and EntityStore's index update; ordinary payload mutation cannot assign it.
```

## initialize_factory_country

代码符号：`initialize_factory_country`

```text
InitManagers1004A776 and the conversion10045B54 use the same retained
identity; ordinary ownership changes never call this writer.
```

## type_ref

代码符号：`type_ref`

```text
Indexed type identity, established by construction/decoding and changed
only by the same-object type-conversion owner.
```

## passenger_role_mut

代码符号：`passenger_role_mut`

```text
The role's own operations (`sim::passenger`) keep its invariants; the
paired garrison and cargo admissions live on that owner.
```

## object_group_1

代码符号：`object_group`

```text
The native signed Techno+214 value, shared by Recruit6EAA90 and
TeamAssign731060. It is independent of live Team membership.
```

## control_group

代码符号：`control_group`

```text
The group the local player's keys see: +214, or the network game slot
a key wrote since the last +214 write.
```

## assign_object_group

代码符号：`assign_object_group`

```text
Callers own admission/order; scenario readers and
TeamType::Get_Group6F1870 supply raw signed values. Replaces a network
game's local slot, as the native store overwrites the key's value.
```

## object_group_copy

代码符号：`object_group_copy`

```text
Techno+214 as Deploy7397CC and Mission_Selling44A052 copy it to the
new object, carrying a network game's local slot along.
```

## set_unit_follower

代码符号：`set_unit_follower`

```text
The map/owner/expiry callers own admission and ordering. In particular,
changing this reference does not change either Unit's follower byte.
```

## record_production_start_price

代码符号：`record_production_start_price`

```text
Factory StartProduction4C9DED writes this once on a newly created
product. Hold/resume, placement and owner changes retain it (gamemd).
```

## set_owner_for_test

代码符号：`set_owner_for_test`

```text
Before insertion only: supply the constructor and current House
together. A stored entity changes only its current owner through
[`EntityStore::change_owner`](crate::sim::entity_store::EntityStore::change_owner),
which keeps the store's owner column.
```

## set_category_for_test

代码符号：`set_category_for_test`

```text
Changes only the class tag. A fixture that needs another class's
private state (a Building's body, an Infantry's runtime) constructs it
with [`Self::test_default_of_category`] instead.
```

## foot_retarget_after_stop_1

代码符号：`foot_retarget_after_stop`

```text
Foot `+0x688`; see [`RetargetAfterStop`].

[`RetargetAfterStop`]: crate::sim::combat::greatest_threat::RetargetAfterStop
```

## body_facing_current

代码符号：`body_facing_current`

```text
The body heading at `frame`: `FacingClass::Current @ 0x004C93D0` on
`+0x388`.
```

## body_facing_current_ares

代码符号：`body_facing_current_ares`

```text
The body heading at `frame` as Ares reads it: its own copy of Current
(Ares.dll `0x10009CC0`) on `+0x388`.
```

## body_facing_byte

代码符号：`body_facing_byte`

```text
The body heading's high byte at `frame`, the 8-bit direction a reader
that drops the DirStruct's low byte sees.
```

## body_facing_dir

代码符号：`body_facing_dir`

```text
The body heading at `frame` as a rounded DirType byte,
`((raw >> 7) + 1) >> 1`: the conversion gamemd applies when it passes
`Current()` on as a direction argument (an Unlimbo's, a Do_Turn
comparison's), wrapping 0xFF80.. to 0.
`+0x388` (PrimaryFacing) through `FacingClass::Current @ 0x004C93D0`.
```

## barrel_elevation_1

代码符号：`barrel_elevation`

```text
The barrel elevation (`+0x370`); its readers sample `current(frame)`
(`FacingClass::Current @ 0x004C93D0`).
```

## set_barrel_elevation

代码符号：`set_barrel_elevation`

```text
`FacingClass::Set_Desired @ 0x004C9220` on the barrel (`+0x370`), as
an EMP cannon's Missile mission aims it.
```

## barrel_elevation_is_constructed

代码符号：`barrel_elevation_is_constructed`

```text
Whether the barrel elevation still holds its constructor value, which
an object that never unlimboed keeps.
```

## unlimbo_barrel_elevation

代码符号：`unlimbo_barrel_elevation`

```text
`TechnoClass::Unlimbo`'s barrel writes, right after its body snap
(`0x006F6DAA`): the elevation snaps level (`Set_Current(0x4000)` at
`0x006F6DC3`), then turns toward the type's `FireAngle=` (`Set` at
`0x006F6DF5`, [`unlimbo_barrel_target`]).
```

## flash_base

代码符号：`flash_base`

```text
vt+0x148 `Flash(frames)` for a building or aircraft, whose
IsDisguisedTo (vt+0xC8, `0x0041C020`) answers the object's own
disguise flag (`+0x1D8`) and GetDisguiseHouse (vt+0xD0, `0x0041BE70`)
none, whoever asks. `TechnoClass::Flash @ 0x006F9DD0` then starts the
flash countdown (`+0xF0`) unless that flag is up. A building's
`0x00456E00` adds the redraw flag (`+0x80`) and relights its slot
anims ([`crate::sim::world::ObjectSubstrate::flash_building`]). Foot
objects go through [`crate::sim::world::Simulation::flash_object`].
```

## set_body_facing_rot

代码符号：`set_body_facing_rot`

```text
The class constructor's one rate write on `+0x388` (`Set_ROT @
0x004C9680`): the constant 127 for infantry (`0x00517BC5`), `ROT=`
(`Type+0x71C`) for a unit (`0x00735579`), an aircraft (`0x00413FE7`)
and a building (`BuildingClass::Init` at `0x00442CA5`).
```

## ensure_fly_secondary_facing

代码符号：`ensure_fly_secondary_facing`

```text
Spawn owns Aircraft initialization. Legacy/headless movers may lack the
Secondary controller; initialize it once from the body's heading without
replacing an existing live turn. The body's rate stands in for `ROT=`:
the Aircraft constructor (`0x00413FD2..0x00414015`) gives both
controllers that one value.
```

## miner_state

代码符号：`miner_state`

```text
The Harvest FSM cursor of record, decoded from
`MissionCom::handler_state`. `None` when the entity has no Miner
component. An out-of-vocabulary cursor decodes as `SearchOre` (the
zeroed handler state every mission transition writes) — the only
writers are the FSM commit and the zeroing transitions, so anything
else is a logic error surfaced by the dispatch-time debug assert.
```

## is_harvester

代码符号：`is_harvester`

```text
The type's `Harvester=` (`+0xE0E`): a War or Chrono Miner, which runs
the harvest and refinery dock missions. The Slave Miner carries a Miner
component only as an order marker (`sim::slave_manager`), so it is not
one.
```

## shows_production_to

代码符号：`shows_production_to`

```text
Whether `house` spied this building's production (Ares
DisplayProductionTo, `sim::spy_infiltration`).
```

## set_useless

代码符号：`set_useless`

```text
`Mission_Harvest`'s two writes to Techno+3D0 (`0x0073E8FA`,
`0x0073E925`). Other systems only read this shared Techno state.
```

## passive_acquire_mission

代码符号：`passive_acquire_mission`

```text
The committed mission read at TechnoAI6FA697, before its class's
subsequent Ready/Commence checkpoint. Clearing a target or destination
does not change this selector; only the mission owner can commence a
queued Guard. Native FV bridge-collapse execution at Logic45 rejects
Attack here and consumes no scan draw (`fv_cell_attack` continuation).
```

## new_at_frame_from_constructor_word

代码符号：`new_at_frame_from_constructor_word`

```text
Construct after the owning world funnel has resolved the explicit
`TechnoConstructorInit` capability. Kept inside `sim` so ordinary app,
render, and diagnostic code cannot silently invent the native word.
```

## new_at_frame_for_test

代码符号：`new_at_frame_for_test`

```text
Explicit zero-word constructor for tests that exercise construction
frame anchoring without participating in gameplay RNG ownership.
```

## new_at_frame_zero_for_test

代码符号：`new_at_frame_zero_for_test`

```text
Explicit frame-zero constructor for tests that do not exercise
construction-time Mission timer anchoring.
```

## is_falling_down

代码符号：`is_falling_down`

```text
ObjectClass `+0x8D` IsFallingDown. `ObjectClass::Paradrop`
(`0x005F5940`) raises it at `0x005F5965`, and `ObjectClass::AI`
clears it when the fall grounds (`0x005F3F86`).
```

## parachute_animation

代码符号：`parachute_animation`

```text
Object+88, the held canopy identity published by Paradrop5F5AF1.
Presentation reads this identity with the object's other frame facts.
```

## hold_parachute_animation

代码符号：`hold_parachute_animation`

```text
Paradrop5F5AF1 publishes the new canopy at Object+88, through
[`EntityStore::hold_parachute_animation`](crate::sim::entity_store::EntityStore::hold_parachute_animation).
```

## held_anims

代码符号：`held_anims`

```text
The Anims held in the fields `Simulation::notify_anim_pointer_expired`
clears when an Anim expires: Object+88's parachute (the owner's
Detach710410 reaching5F6DA0), the Ares EMP sparkle, the Ares
attached-effect Anims (10058770) and its ParasiteClass's grapple Anim
(Anim4's holder announcement725A16..725A4C, PointerExpired
62A484..62A490). A field one of those callbacks compares must be
named here and registered by [`EntityStore`](crate::sim::entity_store::EntityStore).
```

## attached_anim_expired

代码符号：`attached_anim_expired`

```text
Retail gamemd.exe TechnoClass::Detach710410, then
ObjectClass::DetachParachute5F6DA0: owner+60 clears only matching
retained Anim identities, before the child's owner reference clears.
```

## begin_parachute_fall

代码符号：`begin_parachute_fall`

```text
Paradrop5F5965 raises +8D. SetOwnerObject424C30 owns +84; Paradrop
preserves the rate retained from any preceding fall.
```

## mark_parachuted_bomb

代码符号：`mark_parachuted_bomb`

```text
An `IsBomb` Foot's paradrop lands as a bomb (Ares 3.0 10047C60, hook
0x5F5ADD).
```

## drop_parachute_as_bomb

代码符号：`drop_parachute_as_bomb`

```text
CanMakeStuffUp drops a high paradropped infantryman as a bomb with
FallRate 0 (Ares 3.0 100680F0, hook 0x55AFB3).
```

## advance_fall_rate

代码符号：`advance_fall_rate`

```text
ObjectAI5F3FBC..3FFA updates even the grounding frame's rate. When
Ares plays (`ares`, [`RuleSet::ares`]) it steps a Techno by its type's
`FallRate.*` (10049BA0, hook 0x5F3FB2); any other object takes the
stock step or Ares' by `ares_form` ([`RuleSet::ares_form`]).

[`RuleSet::ares`]: crate::rules::ruleset::RuleSet::ares
[`RuleSet::ares_form`]: crate::rules::ruleset::RuleSet::ares_form
```

## mark_live_contact_with

代码符号：`mark_live_contact_with`

```text
Mark a live RadioClass-style contact with another entity.

First-null slot insert: idempotent, and full slots deny without evicting
(the receiver dock idiom). Slot order is hash-relevant and deterministic.
`RadioClass+0xE4`/`+0xE8`, the contact slots; see the field.
```

## has_live_contact_with

代码符号：`has_live_contact_with`

```text
Whether this entity has a live RadioClass-style contact with another entity.
`RadioClass+0xE4`/`+0xE8`, the contact slots; see the field.
```

## clear_live_contact_with

代码符号：`clear_live_contact_with`

```text
Clear a live RadioClass-style contact with another entity (BREAK: nulls
the slot in place, no compaction).
`RadioClass+0xE4`/`+0xE8`, the contact slots; see the field.
```

## movement_layer_or_ground

代码符号：`movement_layer_or_ground`

```text
Runtime movement/path layer with Ground as the fallback.

This is not the object-list selector, which is
`occupancy::cell_list_layer_for_entity`.
VERA-only: the layer cached on the locomotor, where gamemd asks the
locomotor's `In_Which_Layer`; placements store it with OnBridge.
```

## test_default

代码符号：`test_default`

```text
Create a minimal test entity with the given owner and type_ref strings.
Uses a shared test interner via `test_intern()` for consistent IDs.
```

## test_default_of_category

代码符号：`test_default_of_category`

```text
Construct the requested class before its private class state is installed.
Tests must not turn a Unit into a Building by changing only `category`.
```

## is_alive

代码符号：`is_alive`

```text
Whether this entity is alive (health > 0).
`Object+0x6C`, Health, above 0.
```

## live_particles

代码符号：`live_particles`

```text
The particle systems GetROF and FireAt test (`+0x304`, `+0x308`,
`+0x314`) as they are linked now.
```

## release_fire_particle_system

代码符号：`release_fire_particle_system`

```text
Release the Fire system link: Foot `Set_Destination_Internal` with a
destination (`0x004D954B`, `navcom::publish_nav_com`), `Assign_Target` to a target the object
cannot fire at (`0x006FCF61`) and the death arm of ReceiveDamage
(`0x00702216`) each call the system's vt+0xF8, which only sets its
done byte (`0x006301E0`), and clear `+0x304`. Only the system's own AI
reads that byte, so the system applies the release there
([`crate::sim::particles::ParticleSystem::apply_fire_link_release`]).
```

## is_live_on_map

代码符号：`is_live_on_map`

```text
Wave (0x75F3F3) and area damage (0x4899F1) both require a live,
cell-marked object outside limbo with positive health.
```

## settle_sleep

代码符号：`settle_sleep`

```text
Give a woken object the `owed` visits the live pass counted instead
of running (`EntityStore::wake_slot`): what an idle visit changes,
`TechnoClass::AI_Update`'s `+0xC4` increment (`0x006FA646`) once per
visit. A sleeping building's relight sample (`0x00450A47`) is current
(`BuildingArt::tint_sample_is_current`), which its visits keep as it is.
```

## is_object_alive

代码符号：`is_object_alive`

```text
Whether ObjectClass native-alive state is set. This is intentionally
independent from health and the Rust death-sequence state.
`Object+0x90`, IsAlive; see the field.
```

## in_limbo

代码符号：`in_limbo`

```text
`ObjectClass+0x81`, InLimbo: off the map, as an object still in its
factory or a transport, or a V3 rocket in its launcher.
```

## is_active

代码符号：`is_active`

```text
IsAlive (`Object+0x90`) without the `TerminalLifetime` dying mark.
VERA-only: the mark, which native lacks, adds the SHP death sequence
of a non-Infantry object; those records are its source of truth. An
infantry corpse answers true: it keeps IsAlive at Health 0 until its
death sequence UnInits it (`world::infantry_death`).
```

## is_ai_alive

代码符号：`is_ai_alive`

```text
ObjectClass IsAlive (`+0x90`) as the per-object AI and a Unit's fire
update read it. Native clears it when an ordinary death UnInits the
object inside ReceiveDamage; VERA defers that UnInit, so Health 0 counts
as dead here unless the object is crashing, and a wreck keeps IsAlive
until its impact. An infantry corpse on its death sequence answers
false here, though it keeps IsAlive and its visit.
```

## mission_handler_due

代码符号：`mission_handler_due`

```text
`MissionClass::AI @ 0x005B3060`'s gate before the mission handler, the
same for every class: IsAlive (`+0x90`, `0x005B306C`; while VERA defers
UnInit, [`Self::is_active`]), the dispatch timer run out (`+0xC8`,
`+0xD0`, `0x005B307A..0x005B30A1`) and Health above zero (`+0x6C`,
signed, `0x005B30A7`). A crashing wreck is alive at Health 0: its Techno
AI runs, but no handler does and its timer is not rewritten.
```

## is_deployed

代码符号：`is_deployed`

```text
Infantry522510's Doing27..30 deployment predicate. Undeploy31 already
accepts destinations; Units retain their distinct deployment controller.
```

## is_fully_deployed

代码符号：`is_fully_deployed`

```text
Native deployed state. Unit6E0 remains set during reverse animation;
consumers needing the transition exclusion also read unit_deploying().
```

## infantry_deploy_doing

代码符号：`infantry_deploy_doing`

```text
Infantry522510's deployment family, used by its weapon/mission and
destination consumers. Undeploy31 is outside this native predicate.
```

## native_crush_immunity_1

代码符号：`native_crush_immunity`

```text
Techno `+0x2A4`; see [`CrushImmunity`].

[`CrushImmunity`]: crate::sim::deploy::CrushImmunity
```

## constructing_or_selling

代码符号：`constructing_or_selling`

```text
Native Get_Mission(vt184) reads current, otherwise queued. The
Construction and Selling producers publish that same authority.
```

## sample_building_health_for_power

代码符号：`sample_building_health_for_power`

```text
Building440042..440074: compare actual health, publish the new sample
and tell the host to invalidate the owning House's derived state.
```

## hash_capture_infantry_type

代码符号：`hash_capture_infantry_type`

```text
VERA-only: folds Techno `+0x338`, the captor's InfantryType index, into
the state hash.
```

## ares_reload_adds_the_type_amounts

代码符号：`ares_reload_adds_the_type_amounts`

```text
Ares ReloadAmount/EmptyReloadAmount (Ares.dll 10047A70, hook
0x6FB05B): Reload adds `EmptyReloadAmount` to an empty count, else
`ReloadAmount`, capped by `Ammo=`; a negative amount stops at zero.
```

## reload_duration_divides_by_pip_wrap_without_overflow

代码符号：`reload_duration_divides_by_pip_wrap_without_overflow`

```text
StartReloading6FB080's `Reload + ReloadIncrement * q * q` with `q` the
ammo count over `PipWrap=`: the overflowing pair (`i32::MIN` over -1)
no longer panics, and an ordinary pair keeps IDIV's quotient.
```

## phobos_attach_effects

代码符号：`phobos_attach_effects`

```text
Phobos AttachEffect instances, in attach order. Presentation reads the
list for animation draw offsets and tint; only `sim::attach_effect`
writes it.
```

## phobos_stat_multipliers

代码符号：`phobos_stat_multipliers`

```text
The stat fold `sim::attach_effect` recomputes from the instance list
every AI frame.
```

## recalculate_phobos_stat_multipliers

代码符号：`recalculate_phobos_stat_multipliers`

```text
`TechnoExt::RecalculateStatMultipliers` (Body.Update.cpp:1124): refolds
the stat cache from this entity's own instance list, which each
`sim::attach_effect` pass calls once it puts the list back.
```

## hash_phobos_attach_effects

代码符号：`hash_phobos_attach_effects`

```text
A live effect drives future frames, so it joins the state hash; an
entity with none contributes nothing.
```

## impl

代码符号：`impl`

```text
The derived AttachEffect stat factors, identity when the feature is off so
shared code paths need no feature gates.
```

