---
layout: default
title: Plan — Entity / Constructor 重构
lang: zh-CN
---

# Plan：Entity 结构体与 Constructor 重构

> 状态：规划中（基于对 `Base-for-modders` / 当前 `sim` 代码的阅读与讨论）  
> 范围：先锁定 **问题清单** 与 **任务目标**；不在本文直接改代码。  
> 相关现状说明：[architecture.md](architecture.md)

若本文与代码冲突，以代码为准；本文记录的是**改造意图**，不是现行契约。

---

## 0. 一句话目标

把「原生 Techno 上帝对象 + 对象 Logic 大 switch + 模块 `Option<Box>` 挂实例上」的模型，逐步改成：

**实体只持身份与少量核心态；功能模块由 Manager / 组件表拥有；Init 按启用表装配；Tick 按系统表序更新。**

「堆很大能吃下」不是合理化现状的理由。

### 0.1 本工程等价性标准（改造约束）

> **不要求原版实现等价；只要求逻辑 / 语义等价。**

| | 本工程要 | 本工程不要 |
|--|----------|------------|
| 玩法结果 | 同输入下，胜负相关的规则语义一致（谁能打谁、伤害结算意图、任务能否完成等——具体清单随子系统评审冻结） | 与 gamemd **同一套算法步骤 / 同一遍历序 / 同一地址级路径** |
| 确定性 | **双端（或回放）跑同一套本引擎实现**时结果可复现；定点或规范算术优先 | 与零售二进制逐帧 `frame-hash` 对齐（除非某子系统显式保留 parity 门禁） |
| 结构 | 可用四叉树、表驱动、bitmap、薄 destroy 等更干净实现 | 因「原版是 cell-ring / Limbo 总闸」而禁止替换实现 |
| 测试 | 语义回归、场景断言、本引擎自洽 hash | 默认绑定 `spatial_oracle` 地址序 / 原生逐步对照（可选、按模块降级） |

**推论（已讨论过的例子）：**

- 索敌：可用确定性空间索引，只要「威胁规则 / 范围 / 敌我门闩」语义保留；不要求复现方环 + 每格只取 list 首个的实现细节。  
- 生命周期：可用 state + capability bitmap + `Module::on_uninit`；不要求保留 `InLimbo` 总闸与上帝 `uninit` 长函数形态。  
- 若某路径仍要对齐零售（联机旧回放、外部 parity CI），必须**显式标成 parity 子系统**，不得用它否决全局语义等价改造。

本条约束的是 **本 Plan 覆盖的改造工程**；上游 VERA 仓库若仍以零售 hash 为门禁，与本条冲突时以「本工程是否 fork/分轨」为准，改造前写明。

---

## 1. 已发现问题（现状审计）

### 1.1 Entity 数据模型

| # | 问题 | 证据 / 位置 |
|---|------|-------------|
| E1 | **不是 ECS，也不是干净 OOP**：统一胖 `GameEntity`，组件嵌在实体上 | `sim/game_entity.rs` |
| E2 | **树挂反了**：`spawn_manager` / `capture_manager` / `miner` / `cloak` 等状态挂在实例字段上，而不是 Manager 持 `id→State` | 字段如 `Option<Box<Miner>>`、`Option<Box<SpawnManagerState>>` |
| E3 | **`Option<Box<T>>` 既是启用标记又是模块本体**，没有独立启用 bitmap / 组件表 | 同上 |
| E4 | **布局臃肿**：热字段 + 大量 Default 占位 + `seldom: Box<Seldom>`；注释约 **2.2KB/实体** | `EntityStore` 注释；`new_at_frame_from_constructor_word` |
| E5 | **存储非对象池**：`Vec<Option<Box<GameEntity>>>`，实体本体堆上分散；`compact` 只挤 id 槽，不连续化实体内存 | `sim/entity_store.rs` |
| E6 | **生命周期「跟对象走」并不能证明嵌入式更优**：级联销毁 + PointerExpired 两种模型都要做；嵌入式仍有反向引用清理 | `expiry` / `PointerExpired` 路径遍布 sim |
| E7 | **所谓少一次 Manager 查表**：进实体已付 `stable_id→槽` 的 O(1)；再省的只是 Manager 侧一次 O(1)，不是数量级优势 | 讨论结论 |

### 1.2 生命周期模型（主体断裂 / 假生命周期）

> 讨论结论：这里的 `lifecycle` **不是**「对象从 new 到 release 的寿命管理」，而是原版 `IsAlive`/`InLimbo` + Limbo/Reveal/UnInit 事务的保真包装；对载员等语义，用 **state enum + capability bitmap + 退场副作用模块** 在 update 入口闸功能即可，不必全球总闸。

| # | 问题 | 证据 / 位置 |
|---|------|-------------|
| L1 | **名不副实**：模块叫 lifecycle，管的是应用层「在不在场 / 能否再上场」，真释放只在帧末 `pending_delete → remove` | `sim/world/lifecycle/*`；`master_frame` PendingDelete |
| L2 | **主体断裂**：单位在 Logic/任务路径里是**自己状态更新的主语**（mission switch → 读改实体字段），但进场/下场/销户 **不归这个主语管**，而由 `Simulation` 外部事务改标志、改 Logic/Display 名单 | Logic：`techno_ai` / `mission_handlers`；事务：`reveal` / `limbo` / `uninit` |
| L3 | **Limbo 总闸过重**：多种离场原因（未放置、载员、临时查工厂、Conceal…）压成一个 `in_limbo` bit + 成套副作用，而不是 `Carried`/`Hidden`/… 分态；业务状态与「世界参与」搅在一起 | `ObjectLifecycle`；`lifecycle/limbo.rs`；passenger 等仍叠在上面 |
| L4 | **隐形「逻辑 UAF」窗口**：`UnInit` 后 `object_alive=false` 入队，**对象仍在 `EntityStore`**，直到帧末才 `remove`；其间各处仍可用 `stable_id` 查到「半死」实体。另有 Limbo 后仍可能被非 Logic 路径摸到。这不是 C 式悬垂指针，但是 **生命周期与更新主语不一致造成的 use-after-logical-death** | `uninit` → `pending_delete` → `finalize`/`EntityStore::remove`；`PointerExpired` 广播补丁遍布 |
| L5 | **靠 Rust 挡炸、靠约定挡逻辑烂**：`Option<Box<GameEntity>>` / 借用规则挡住真内存 UAF；逻辑正确性依赖「先过 InLimbo/Alive 门闩」「帧末统一删」「PointerExpired 清引用」。换 C++ 裸指针同学模型，同类时序极易直接炸 | 存储形态 + expiry 路径密度 |
| L6 | **释放错位**：业务态 / 逻辑死 / 物理释放 三拍不对齐；旁路改字段或走错入口会「死了不删」或「删了语义未清」 | 见下「释放错位」 |
| L7 | **卸载上帝函数**：Techno 业务级联（捕获/磁暴/离队/载员…）全摊在 `uninit_with_context` 过程式长函数里，而不是按启用模块 `Module::on_uninit(id)` 遍历；「必须由 Sim UnInit 做」被过度解读成「必须写成一个厨房水槽」 | `lifecycle/uninit.rs` ≈ L63–110+；对照 Constructor 侧同样的 if 瀑布 |
| L8 | **生命周期最大问题：释放职责全堆进一个入口**（评估成立，见下） | `uninit_with_context` 全文 |

#### 生命周期最大问题（L8，评估结论：成立）

**命题：** 所有释放相关职责堆在 `uninit_with_context`（及同类入口）里——模块 release、单位存在态移除、级联删除/击杀、再加按 `ObjectKind` 的巨大分支——按理应拆成「薄世界入口 + 实体/模块自我释放」；现行形态是生命周期设计上最刺眼的一点。

**对照代码（评估依据）：** 同一函数内连续完成：

| 堆在一起的职责 | 现行做法（`uninit.rs`） |
|----------------|-------------------------|
| **按类型分流** | 先 `classify_object`；Terrain 转道；Anim/弹/Wave 等静默 return；再 `match kind`（Spotlight / Smudge / Particle / VoxelAnim / Entity）各走 finish/conceal/limbo |
| **模块 / 业务级联** | Entity 段手写：`free_all_captures`、`release_locomotor`、`leave_team`、`kill_passengers`、bomb_defuse、pre-hook…（不是按启用表调模块） |
| **级联击杀** | 如 `kill_passengers` 嵌在 UnInit 过程里 |
| **单位存在态移除** | Entity：`techno_limbo` + `object_alive=false` + `death.begin`；再统一 `pending_delete.queue` |
| **世界图清引用** | `notify_pointer_expired`（且部分 kind 分支里再调一次） |

→ **类型 dispatch + 模块卸肉 + 级联杀 + 参与态撕掉 + 排队销户** 全挤在一个 Sim 方法里。L7 说的是其中「模块级联」一截；L8 强调这是**整段释放管线的形态问题**，且是 lifecycle 改造应优先打的结。

**「应调用 entity 自我释放」——成立，但要收窄含义（§0.1 语义等价下）：**

```text
成立（本工程目标）：
  destroy(id)                         // 世界薄入口：唯一合法逻辑死
    → Entity::release / 按 bitmap 调 Module::on_uninit(id)   // 自我卸模块 + 业务级联
    → 世界固定阶段：PointerExpired / Participation / queue     // 仍归世界

不成立（勿误解）：
  GameEntity::drop / 无 Sim 的「自己把自己删掉」
  → 清不了别人引用、退不了名单、也没有 pending_delete
```

即：**自我释放 = 实体类型拥有「卸自己的模块与级联」**；不是绕过 Simulation 的裸析构。按类型的巨大 `switch` 应拆成各 `ObjectKind`/`Entity` 自己的 release 实现，而不是一个厨房水槽 `match`。

**记录结论：** L8 评估准确，标为 **lifecycle 最大结构问题**。改造优先级：先拆释放管线（薄 destroy + entity/module 自我释放 + 世界固定阶段），再谈 Limbo 总闸等（L3）是否保留。

#### 释放错位（L6 展开）

「死」在本模型里被拆成多拍，**任一拍被跳过或走错入口即错位**：

```text
业务态（health=0 / 死亡动画 / 本地「已死」）
    ≠ 逻辑死（uninit_with_context：PointerExpired + limbo + alive=false + pending_delete）
    ≠ 物理释放（帧末 process_pending_delete → finalize → store.remove）
```

| 错位形态 | 怎么发生 | 后果 |
|----------|----------|------|
| **只改业务态、不过 Sim** | 模块/未来扩展直接 `health=0`、自标死亡，不调 `uninit_with_context` | **不死透**：仍在 Logic/Display/Store；单位「以为死了」，世界当活人/尸体 |
| **逻辑死了、物理还在** | 正规 UnInit 后、PendingDelete 前 | 半死窗口；靠门闩与 PointerExpired 硬撑（L4） |
| **物理删了、引用未清** | 绕过 UnInit 直接 `store.remove` / 错入口 retire | `get`→`None`，别处仍持 id → 逻辑 UAF |
| **入口分流错位** | 统一 `uninit_with_context` 对 Terrain 转 `retire_non_entity_object`，Anim/弹/Wave 等则静默 return；正规树死亡另走 `terrain_lethal_uninit` | 同一「UnInit」名下多套释放语义；调错入口 = 没释放或少做副作用 |
| **种类本不该进这条** | Particle 仍在系统内、Anim… 进 UnInit 直接 return | 调用方以为销了，实际 noop |

权威实体路径（应对齐的「不错位」顺序）：

```text
uninit_with_context(Entity)
  →（脚部拆捕获/离队/杀载员…）
  → bomb_defuse + notify_pointer_expired
  → techno_limbo + alive=false + death.begin
  → pending_delete.queue
  →（帧末）process_pending_delete_with → finalize → remove
```

**记录结论：** 释放正确性不在单位主语上闭环；依赖「所有死亡必须过 Sim 约定入口」。旁路状态写入或错入口 = 释放错位；Rust 不保证发现这类 bug。

**断裂示意：**

```text
更新主语（单位自己）：  Logic 扫到我 → 我改 mission / 血量 / 模块字段
生命周期主语（世界）：  Simulation::limbo/reveal/uninit → 改名单与标志 → 帧末销户

两者不同步时：
  名单里还有 / Store 里还有 / alive 已假 / limbo 已真
  → 半活对象被摸到 = 逻辑 UAF；内存未必非法，语义已非法
  → 或业务已「死」、从未 UnInit = 释放错位（假死不删）
```

**与更干净模型的对照（意图，非现行）：**

```text
state enum + capability bitmap（update 最高优先级闸）
  → 进态时跑退场/入场模块（清 Mark、改索引、挂 container…）
  → 锁态；真死再走释放队列
单位主语与「参与哪些系统」同属一套状态，而不是旁路 lifecycle 事务
```

#### 级联卸载应模块化（L7 展开）

**现状问题：** 释放入口在 Sim 合理（要动世界图），但 **Entity 段把各业务拆卸手写进同一个 `uninit_with_context`**（free_all_captures → release_locomotor → leave_team → kill_passengers → …），与「模块挂在实体上 / 将来 bitmap 启用」不对称：Init 瀑布挂肉，Uninit 瀑布卸肉，两边都丑。

**目标形态（与 §2.1 表驱动对齐）：**

```text
World::destroy(id)                    // 薄入口：唯一合法「逻辑死」API
  → for bit in enabled_modules(id):
        Module::on_uninit(id, ctx)    // Capture/Passenger/Lift/Miner/…
  → 世界固定阶段：
        PointerExpired（全局听者）
        Participation 退场（Logic/Display/Mark…）
        alive=false + pending_delete
  → 帧末 physical remove
```

**边界（仍不宜假装是单位私有模块的）：**

- 扫**他人**引用的 PointerExpired  
- 名单 / 占格 / 延迟销户  

**记录结论：** 「Techno 不能自己 Drop」≠「所有级联必须写在一个 UnInit 长函数里」。bitmap 下由启用表遍历 `on_uninit` 做业务级联；Sim 只保留薄 destroy 管线 + 世界图阶段。现行全量摊入 `uninit_with_context` 是保真摊平，**改造时应拆，而不是继续加长。**

### 1.3 更新 / Tick 模型

| # | 问题 | 证据 / 位置 |
|---|------|-------------|
| U1 | **全量对象 Logic 扫描 O(n)**，主题更新散落在任务/类别大 `match` | `master_frame` LogicVector；`techno_ai/mission_handlers.rs` |
| U2 | **模块不拥有更新循环**：例如矿车是 `Mission::Harvest` → `mission_harvest` → `ge.miner.as_mut()`，不是 `MinerSystem` 扫矿车表 | `miner` + `mission_handlers` |
| U3 | **缓存不友好**：跳转 `Box<GameEntity>`（大体）再跳可选 `Box<模块>`；同质状态不连续 | 存储形态 + 全量扫 |
| U4 | 有 sleep/quiet/focus/旁路 `owner_of` 等补丁，**不是**对象池连续性或 SoA 级缓存优化 | `entity_store.rs` |

### 1.4 Constructor / Init

| # | 问题 | 证据 / 位置 |
|---|------|-------------|
| C1 | **初始化链过长、入口分散**，没有单一清晰的 `Entity::init` | 见下「现行链」 |
| C2 | **壳构造几乎全是 Default/None**：`new_at_frame_from_constructor_word` 只填身份/位姿/血量等，其余占位 | `game_entity.rs` ≈ L2342+ |
| C3 | **`install_techno_components` = 过程式 if 瀑布**：按 `category` / `ObjectType` 门闩往实体上填模块 | `world_spawn/construction.rs` ≈ L153–454 |
| C4 | **按需 `Box::new` 模块再绑字段**（Miner/Spawn/Capture…），再叠加 Init_Managers 造子单位 | `install_techno_components`；`commit_constructor_owned_techno_children` |
| C5 | 注释自称曾是 ECS component，目录头仍写 “ECS component”，**实现已不是** | 如 `miner/mod.rs` 头注释 |

#### 现行构造链（待拆）

```text
GameEntity::new_at_frame_from_constructor_word   // 壳 + Default
  → install_techno_components                    // if 瀑布挂模块
  → store_spawned_limbo / EntityStore::insert
  → commit_constructor_owned_techno_children     // Spawn/Slave Init_Managers
  → Unlimbo…
  → initialize_cloak_after_unlimbo 等后置安装
```

入口参考：`construct_resolved_runtime_techno`（`construction.rs`）、`construct_object_limbo_at_height`（`world_spawn.rs`）。

### 1.5 资源与工程态度（非功能，但是约束动机）

- 「现代堆吃得下」≠ 可以滥用内存与缓存。  
- 保真原版对象布局/AI 顺序是**历史选型原因**，不是「架构更优」的证明；**Limbo/lifecycle 收口也是保真选型，不是比 state+bitmap 更优**。  
- **等价性以 §0.1 为准**：逻辑/语义等价 + 本引擎确定性；**不是**原版实现等价。  
- 改造仍须显式处理：**本引擎确定性、存档布局、自洽 state_hash/锁步**；oracle/parity 仅在标明的子系统保留。  
- 「没炸」≠ 模型安全：Rust 挡的是内存 UAF；**逻辑 UAF / 半死对象窗口**仍要靠状态主语统一来消。

### 1.6 问题归类（核心 vs 伴生 vs 模块）

| 层级 | 条目 | 说明 |
|------|------|------|
| **核心 A** | Entity 挂反 / 无启用表（E1–E5） | 结构：状态所有权与装配方式 |
| **核心 B** | 释放上帝函数 + 主语断裂（L8、L2；L7 是 B 的拆法） | 结构：谁拥有生死与级联 |
| **伴生（割裂产物）** | L3 Limbo 总闸、L4 逻辑 UAF、L5 靠约定、L6 释放错位、遍地 alive/limbo 门闩 | **重写核心 A/B（统一主语 + 薄 destroy + 模块 on_uninit）后预期大部分消解或降级**；不必当独立重构主题逐条「修门闩」 |
| **管线结构** | U1–U4 Tick；C1–C5 Constructor | 与 A/B 同级的**接线架构**（下一任务探明对象）；不是 Miner 功能本身 |
| **Module 功能** | 矿车 FSM、捕获规则、cloak 计时… | 业务算法；改造时**换接线、保语义**，一般不重写玩法 |

### 1.7 现行结构与管线架构（探明）

> 状态：已探明草图（2026-11-26）；细节随改造加深。目标形态仍见 §2。

#### 总分层

```text
app / presentation          ← 快照、画；不写权威态
        ↑ 只读快照
SimRuntime.advance_frame
        → Simulation::advance_master_frame
              → LOGIC_STEPS[20] + late（含 PendingDelete）
                    → 读写 ObjectSubstrate / 各 Store / Houses / …
```

权威世界主体是 **`Simulation`**（`world/mod.rs`）。对象内存主仓在 **`substrate.entities: EntityStore`**；另有 terrain / anim / projectile / wave 等非 Entity 仓，经 `ObjectKind` 与 lifecycle 共用入口纠缠（L8）。

#### 结构 A — 实体长什么样

```text
EntityStore: Vec<Option<Box<GameEntity>>>   // id → 可选堆实体
GameEntity:
  核心杂糅字段（位姿、血、任务、lifecycle、death…）
  + Option<Box<Miner|Capture|Spawn|Cloak|Slave|Bomb|…>>   // 模块嵌在身上
  + seldom: Box<Seldom>                                   // 更冷的一坨
```

- **没有**独立启用 bitmap；`Some(Box)` = 又有状态又算启用。  
- 模块**不拥有**自己的更新名单；靠实体被 Logic 扫到再 `as_mut()`。

#### 管线 1 — 构造 / 装配（Constructor）

```text
construct_resolved_runtime_techno / construct_object_limbo_at_height
  → allocate_stable_id
  → GameEntity::new_at_frame_from_constructor_word     // 壳 + Default
  → install_techno_components                          // if 瀑布挂 Option<Box>
  →（可选）Ares academy / payload 标记
  → store_spawned_limbo / EntityStore::insert          // 默认 in_limbo
  → commit_constructor_owned_techno_children           // Spawn/Slave 子对象
  → try_reveal / unlimbo…                              // 进场事务
  → initialize_cloak_after_unlimbo 等后置
```

位置：`world_spawn/construction.rs`、`world_spawn.rs`、`lifecycle/reveal.rs`。

#### 管线 2 — 帧与对象 Tick（MasterFrame → Logic）

```text
advance_master_frame
  → LOGIC_STEPS（SessionCommands… Radiation
       → LogicVector
       → Wakes / Vision / … / Factories）
  → late region（… PendingDelete …）

LogicVector:
  advance_live_object_pass
    → 批路径 / 批扫描开头
    → try_for_each_live_object(id):
         visit_sleeper → advance_live_object_turn
           → focus(id)
           → object_ai_visit_one_with_effects     // 任务/类别大分发 → 偶发进 miner 等
           →（存活门闩）locomotor / 开火 / 声音 / …
         sleep/quiet 收尾
    → 批路径/扫描收尾
```

位置：`master_frame.rs`、`object_turn.rs`、`techno_ai/*`、`mission_handlers.rs`。  
特征：**按 Logic 名单扫对象**，不是按模块表扫；模块功能藏在 AI/mission 分支里。

#### 管线 3 — 生命周期 / 释放

```text
进场:  reveal / try_reveal_entity_with_context
        → Mark、Display、register_logic_object、清 in_limbo…

下场:  techno_limbo / object_conceal
        → 退名单、UnMark、in_limbo（alive 可仍真）

逻辑死: uninit_with_context          // L8 上帝入口
        → 类型 switch + 模块级联手写 + PointerExpired
        → limbo/conceal + alive=false + pending_delete

物理删: process_pending_delete*（帧末）
        → finalize → EntityStore::remove
```

位置：`lifecycle/{reveal,limbo,uninit,pointer_expiry,logic_objects,placement}.rs`。

#### 管线如何咬合（一张图）

```text
        构造管线 ──insert limbo──► Store
                                      │
                                 Reveal 管线
                                      │
                                      ▼
        MasterFrame ──LogicVector──► 对象 Turn（AI+移动+开火）
                                      │
                    ┌─ Limbo ◄────────┤（可逆离场）
                    │                 │
                    │            UnInit 管线（逻辑死）
                    │                 │
                    └──────────► PendingDelete ──► remove
```

#### 探明结论（给下一阶段用）

1. **要动的「结构」** = EntityStore + `GameEntity` 字段所有权 + 启用表示。  
2. **要动的「管线」** = 构造装配、Logic 对象 Turn 分发、lifecycle 三态（进/出/死）。  
3. **Module 功能**挂在管线 1 的 install 与管线 2 的 mission 分支上，不拥有独立管线。  
4. 伴生门闩/错位（§1.6）挂在管线 3 与 Turn 门闩上，随核心 A/B 重写预期收敛。

**下一任务（进行中）：** 在本图上细化「目标管线」对照（系统表序 Tick、ModuleInit、薄 destroy），并冻结核心态 vs 模块清单（§3 P0）。

---

## 2. 任务目标

### 2.1 Entity 结构体重构

**目标形态（方向，非第一周就要全切）：**

```text
EntityId (+ 极少核心态：可讨论范围)
Component / Module 表（或 Manager）
  Position[id], Health[id], Miner[id], Spawn[id], …
启用表：bitmap / archetype / 稀疏集合
Tick：按系统表序更新；系统只扫拥有所需组件的 id
```

**具体目标：**

1. **拆分「核心态」与「功能模块」**  
   - 核心：身份、位置、生命、任务光标等（清单需评审冻结）  
   - 模块：Miner / Spawn / Capture / Cloak / Slave / … 迁出实体字段  
2. **引入模块启用表示**（bitmap 或等价物），查询「有没有 X」不靠「字段是不是 Some 且读整包」。  
3. **Module 状态由 Manager/表拥有**；实体不持 `Box<整模块>`（或仅过渡期持 id/句柄）。  
4. **存储改为可池化 / 可连续扫的方向**（至少：同质组件连续；实体可 slab/arena 或稠密数组——方案另开 ADR）。  
5. **删除路径：薄 `destroy` + 模块级联**：`Module::on_uninit(id)`（或等价表驱动钩子）按启用 bitmap 遍历；世界阶段只留 PointerExpired / Participation / pending_delete。**禁止**继续把新业务拆卸堆进 `uninit_with_context` 长函数。  
6. **禁止用「少一次 O(1)」为反挂模型辩护**；性能验收看：全量 Logic 热路径 cache、模块系统 O(k)、分配次数与工作集。

**非目标（本阶段）：**

- 一次性消灭所有原生地址注释与 oracle。  
- 为 ECS 而 ECS（可用表驱动 / Manager，而不绑特定 ECS 框架）。  
- **时钟 / 墙钟 pacing / `SIM_TICK_MS`**（冻结，见讨论结论）。

#### 2.1.1 Entity 抽象与布局（`refactor` 分支 · 待审计）

> 代码现状：`entity_layout.rs` 仅落地 `ModuleBits`；`GameEntity.modules` 双轨派生。  
> Presence / Capability / destroy 契约仍属本设计，未进代码。  
> **请审计本小节后，再开 P1（Miner 外迁）。**

##### A. 抽象分层

```text
EntityId
EntityCore（目标：薄实例）
  identity / transform / vitality / mission光标
  presence: Presence
  capabilities: CapabilityBits
  modules: ModuleBits          ← 只表示「启用了谁」
ModuleStores（目标：状态在表）
  Miner[id], Capture[id], …
World（名单 / PointerExpired / pending_delete）
```

| 概念 | 职责 | 今日对照 |
|------|------|----------|
| `Presence` | 参与模式：Staging / Active / Carried / Hidden / DeadQueued | `in_limbo` + `object_alive`（lossy 映射） |
| `CapabilityBits` | Logic / Display / Mark / Targetable / Selectable | Logic 成员、Display、cell_marked 等门闩 |
| `ModuleBits` | 功能模块启用 | `Option<Box<…>>` / 部分 Sparse 是否占用 |
| `EntityCore` | 热路径小核 | 今日整坨 `GameEntity`（待削） |

##### B. 布局（内存 / 所有权）

**目标布局：**

```text
EntityStore: id → EntityCore          // 稠密优先；过渡期可仍 Box
MinerStore:  id → MinerState          // 仅 modules 含 MINER 的 id
CaptureStore / SpawnStore / …
```

**禁止（长期）：** 在 Core 上新增 `Option<Box<功能模块>>`。

**过渡布局（已落地一步）：**

```text
GameEntity {
  …既有字段…
  lifecycle: ObjectLifecycle,     // 仍权威
  modules: ModuleBits,            // 派生：sync_module_bits() 自 Option/Sparse
  miner: Option<Box<Miner>>,       // 仍权威状态
  …
}
```

`install_techno_components` 末尾调用 `sync_module_bits()`。

##### C. Core vs 模块冻结草案（审计改）

| 留在 Core（草案） | 迁出为 Module（草案） |
|-------------------|----------------------|
| stable_id, owner, type_ref, category | Miner, Capture, Spawn, Cloak, Slave, Bomb |
| position, body_facing, health, estimated_health | VoxelRecoil |
| mission / mission_leaf / passive_scan（第二波可再迁） | BuildingPart / BuildingArt（可作 Building 模块） |
| veterancy, flashing, stage, emp | InfantryRuntime（INFANTRY bit） |
| presence/capabilities（新）取代 lifecycle 布尔 | passenger 关系可归 Passenger 模块 |

##### D. 释放契约（对核心 B）

```text
World::destroy(id)
  → for flag in entity.modules.iter_flags(): Module::on_uninit(id, flag)
  → World::detach_graph (PointerExpired…)
  → presence=DeadQueued; capabilities 清空
  → pending_delete → remove Core + 各表行
```

今日尚未改 `uninit_with_context`；骨架里 `entity_layout::destroy_contract` 仅文档/trait 占位。

##### E. 审计检查清单

- [ ] Presence 五态是否够用（是否要 Deploying / DyingAnim 等）  
- [ ] Capability 位是否够 / 是否过细  
- [ ] ModuleBits 初始集合（MINER…BUILDING）是否要加减  
- [ ] mission 是否第一波必须留 Core  
- [ ] 派生 `modules` 双轨是否可接受，直到 Miner 试点外迁  
- [ ] 是否同意时钟继续冻结

### 2.2 Constructor 重构

**目标形态：**

```text
resolve type → 写启用表 → 对每个启用模块调用 Module::init(id, ctx)
→ 注册进各 Manager/表 → 再 Unlimbo / 子对象事务（若仍需要）
```

**具体目标：**

1. **单一构造管线 API**（命名待定）：输入类型/房主/位姿/来源（Authored|Runtime），输出 `EntityId` 或失败原因。  
2. **消灭「先 Default 填满上帝对象再 if 挂肉」作为长期形态**；壳若仍存在，只允许核心态。  
3. **`install_techno_components` 拆成按模块注册的 init 表**（数据驱动或显式 `ModuleInit` 列表），禁止继续无限加长 if 瀑布。  
4. **Init_Managers（Spawn/Slave 子单位）** 变为「父模块 init 事务」的明确阶段，而不是藏在 world_spawn 深处的隐式副作用。  
5. **Authored vs Runtime** 差异收成策略对象，而不是两套散落分支。  
6. 构造路径可测：给定类型 → 启用哪些模块、分配几次、表里有哪些行，快照断言。

**落地（2026-11-27）：** 原生瀑布拆成 17 条 phase（`construction_phases.rs`，序=原语句序）；扩展走 `ModuleCatalog` 的 `on_construct` hook（`external_modules.rs`，注册序后置批跑，驱动零点名）；Ares 六个覆盖写收进 `sim/ares_construction.rs`，Phobos AE/Shield 自注册。`InstallCtx`（`install_ctx.rs`）为 phase 与 hook 的统一视图。

---

## 2.3 P1 试点：Miner 外迁（进行中）

**选择理由：** 边界清晰（`sim/miner` 已自成系统）、构造侧只有一个 phase、probe 已是 `miner.is_some()`。

**目标形态：**

```text
MinerStore: stable_id → MinerState      // 仅 modules 含 miner bit 的 id
GameEntity: 删 miner 字段，留 bit       // sync_module_bits 的 probe 改读 store
Harvest 路径: 系统扫 store（或经 entity bit 过滤）——不再 as_mut() Option<Box>
```

**迁移边界（第一步）：**
1. `Simulation` 挂 `MinerStore`（过渡期与字段双轨：写入双方，读优先 store）。
2. 构造 phase `miner` 改写 store 行；字段保留同步写直到读取方全部切换。
3. 释放：`uninit` 的 miner 拆卸改从 store 删行。
4. 快照/哈希：`MinerState` 序列化进 snapshot 的模块区；hash 门禁语义不变。
5. 全部读取方切换后删字段与双轨。

**落地（2026-11-27，切片 1「表落地 + 三点同步」）：**
- `sim/miner/store.rs`：`MinerStore`（`BTreeMap<stable_id, Miner>`，不序列化——字段仍是存档权威）。
- `ObjectSubstrate.miner_store` 挂载（serde skip）。
- 同步点收敛为三个，写侧零分散镜像：
  1. 构造 phase `miner`：写 field + `install` 行（覆盖「构造后未跑帧」窗口）；
  2. `commit_frame_tail` 帧末一次全量 `sync_miner_store`（就地写入无需逐点同步）；
  3. 快照 `restore_after_snapshot_load` 重建行。
- 测试 `store_tests.rs`（4 个）：构造镜像 / 帧末同步 / 快照重建 / 权威对账。
- 下一切片：读取方逐个迁到 store（`pip_fill`、`world_hash`、`runtime` 统计、`quiet_units`…），最后删 field。

---

## 3. 建议工作切片（实施顺序，可改）

| 阶段 | 内容 | 完成标准 | 状态 |
|------|------|----------|------|
| P0 | 冻结「核心态 vs 模块」清单；标出所有 `Option<Box<…>>` / Sparse 模块所有者 | 清单进本文或附录，评审通过 | **已建 catalog（§7 附录）** |
| P1 | 选 **一个** 模块做试点（建议 `Miner`：边界清晰、系统文件已在 `sim/miner`） | `Miner` 状态进表/Manager；实体只留句柄或 bit；Harvest 路径可走系统扫表（可双轨） | **进行中（2026-11-27）** |
| P2 | Constructor：试点模块从 `install_techno_components` 迁到 `ModuleInit` 注册项 | 矿车创建不再依赖 if 瀑布里的 `Box::new(Miner)` | 骨架就绪（catalog hook 模板） |
| P3 | 推广到 Spawn/Capture/Cloak 等；缩短 install 瀑布 | 瀑布行数显著下降；启用表可查询 | 待 P1 |
| P4 | EntityStore 存储形态 ADR（池化 / 稠密 / 仍 Box 的过渡） | 有书面取舍与基准 | 未开始 |
| P5 | 全量 Logic 与系统表序的双轨/切换策略（parity 门禁） | sim-bench / frame-hash / 相关 oracle 策略明确 | 未开始 |

---

## 4. 风险与硬约束

1. **确定性（本引擎）**：同一实现双端可复现；RNG/命令序不可无故打乱。不要求与 gamemd 逐步同序（§0.1）。  
2. **存档 / `state_hash` / snapshot-layout**：字段搬家要有版本或迁移策略；hash 门禁改为**本引擎语义快照**，除非子系统声明 retail parity。  
3. **模块化后的副作用序**：系统表序下，跨模块副作用要显式排队或文档化；目标是语义稳定，不是复刻「同一对象栈帧内」的原生交织。  
4. **Oracle / 地址注释**：默认不阻塞语义等价改造；若保留，必须标为可选 parity 门禁。  
5. **表现层 `ObjectRecord`**：捕获路径依赖 `GameEntity` 字段名；模块外迁后要改 capture 边界。  
6. **生命周期主语**：优先收成 state+bitmap + 模块 `on_uninit`；若过渡期仍留 Limbo，须显式处理半死窗口，避免逻辑 UAF。

---

## 5. 成功标准（验收意向）

- [ ] 新功能模块默认 **不** 往 `GameEntity` 加 `Option<Box<T>>` 字段。  
- [ ] 至少 1 个原 `Option<Box>` 模块完成表驱动拥有 + 系统更新（或双轨可关旧路径）。  
- [ ] Constructor 有单一入口文档化；`install_techno_components` 不再是唯一扩展点。  
- [ ] 文档与代码头注释不再谎称 ECS（或真做成表驱动后更新表述）。  
- [ ] 有基准：同场景下实体分配次数、模块工作集、Harvest 热路径是否从「全对象 match」变为「矿车集合」。

---

## 6. 明确不接受的借口（记录在案）

1. 「现代堆很大，碎片没事」  
2. 「少一次 Manager O(1) 所以必须挂在实体上」  
3. 「生命周期只能跟对象字段走」（级联销毁可做）  
4. 「先 Default 再 if 挂肉是 Rust 只能这样」（是选型，不是语言强迫）  
5. 「有 InLimbo/lifecycle 事务所以单位存在态就有主了」（更新主语与寿命/参与态主语分裂，见 L2–L5）  
6. 「Rust 没炸说明生命周期没问题」（挡的是内存，不是半死逻辑窗口）  
7. 「改 health=0 / 死亡态就算死了」（不过约定 destroy/UnInit 入口 = 释放错位，见 L6）  
8. 「级联只能写在上帝 UnInit 里」（bitmap + `Module::on_uninit` 可拆；见 L7）  
9. 「必须和原版实现/遍历序/frame-hash 一模一样才能改」（本工程只要逻辑/语义等价，见 §0.1）  
10. 「换四叉树/表驱动就会丢确定性」（双端同实现 + 确定算术即可；丢的是零售逐步等价，不是锁步）  
11. 「释放只能一个巨大 uninit switch 搞定」（类型释放与模块级联应下沉 entity/module 自我释放；见 L8）

---

## 7. 附录：关键文件速查

| 主题 | 路径 |
|------|------|
| 胖实体 | `src/sim/game_entity.rs` |
| 存储 | `src/sim/entity_store.rs` |
| 壳构造 | `GameEntity::new_at_frame_from_constructor_word` |
| 组件安装瀑布 | `src/sim/world/world_spawn/construction.rs` → `install_techno_components` |
| Init_Managers | `world_spawn.rs` → `commit_constructor_owned_techno_children` |
| 矿车状态 | `src/sim/miner/mod.rs` → `struct Miner` |
| 矿车逻辑 | `src/sim/miner/miner_system.rs` 等 |
| 任务分发入口 | `src/sim/world/techno_ai/mission_handlers.rs` |
| 帧相位 | `src/sim/world/master_frame.rs` |
| 生命周期事务 | `src/sim/world/lifecycle/`（`reveal` / `limbo` / `uninit` / `pointer_expiry`） |
| 存在标志 | `ObjectLifecycle` / `TerminalDeath`（`lifecycle.rs`） |
| 延迟销户 | `DeferredDeleteQueue`（`substrate`）→ `PendingDelete`（`master_frame`） |
| Entity 模块启用位 | `src/sim/entity_layout.rs`（`ModuleBits`） |
| 模块启用双轨 | `GameEntity::modules` + `sync_module_bits` |

---

## 8. 变更记录

| 日期 | 说明 |
|------|------|
| 2026-11-25 | 初稿：记录 Entity/Constructor 问题与重构目标（讨论沉淀） |
| 2026-11-25 | 增补 §1.2：lifecycle 名不副实、更新主语与寿命主语断裂、Limbo 总闸、逻辑 UAF / Rust 挡炸问题（L1–L5） |
| 2026-11-25 | 增补 L6「释放错位」：业务态≠逻辑死≠物理释放；旁路改字段/错入口/静默 return |
| 2026-11-25 | 增补 L7：卸载上帝函数 vs bitmap 遍历 `Module::on_uninit`；§2.1 删除路径改为薄 destroy+模块级联 |
| 2026-11-26 | 增补 §0.1：本工程只要逻辑/语义等价，不要求原版实现等价；风险与借口同步 |
| 2026-11-26 | 增补 L8：lifecycle 最大问题——释放职责全堆进 uninit；评估「entity 自我释放」成立边界 |
| 2026-11-26 | §1.6 伴生问题归为割裂产物；§1.7 探明结构/三条管线（构造·Tick·生命周期）草图 |
| 2026-11-26 | 分支 `refactor`：§2.1.1 Entity 抽象/布局待审计；落地 `entity_layout` + `GameEntity.modules` 双轨 |
| 2026-11-27 | §2.2 Constructor 落地：`install_techno_components` 拆 17 条原生 phase（`construction_phases.rs`）；扩展 SDK = `ModuleCatalog` 声明 + 可选 `on_construct` hook（驱动零点名，Ares/Phobos 自注册）；`InstallCtx` 统一视图 |
| 2026-11-27 | P1 启动：选 **Miner** 试点外迁（§3 P1）；状态从 `GameEntity.miner: Option<Box<Miner>>` 迁至 `MinerStore`（id→状态表），实体仅留 bit |
| 2026-11-27 | P1 切片 1 落地：`MinerStore` 上 `ObjectSubstrate`；同步收敛为构造 install + 帧末全量 sync + 快照重建三点；`store_tests` 4 项通过 |
