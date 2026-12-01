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

**实体只持身份与少量核心态；功能模块由 Manager / 组件表拥有；Init 按启用表装配；Tick 按系统表序由 Manager 触发更新；释放由薄世界入口 + 引擎死亡 phase 表——统一主语（见 §2.4）。扩展经 INI 发现与 Entry 宣称，热路径 Any 薄路由。**

「堆很大能吃下」不是合理化现状的理由。相对远端 `main`「瀑布 + 仅 Wasm 旁路」，本 Plan 优先内核可维护与 Manager 主体（§2.4.3）。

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
- 生命周期：可用 state + capability bitmap + **引擎死亡 phase 表**；不要求保留 `InLimbo` 总闸与上帝 `uninit` 长函数形态，也**不引入**模块级 `on_uninit` 钩子。  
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
    → 引擎死亡 phase 表：逐 store 逆操作（构造表的镜像）   // 卸状态 + 业务级联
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
  → 引擎死亡 phase 表（destroy_phases，与construction_phases 对称）:
        phase per store: Capture/Passenger/Lift/Miner/… 的逆操作
  → 世界固定阶段：
        PointerExpired（全局听者）
        Participation 退场（Logic/Display/Mark…）
        alive=false + pending_delete
  → 帧末 physical remove
```

**边界（仍不宜假装是单位私有模块的）：**

- 扫**他人**引用的 PointerExpired  
- 名单 / 占格 / 延迟销户  

**记录结论：** 「Techno 不能自己 Drop」≠「所有级联必须写在一个 UnInit 长函数里」。但「按启用表遍历模块钩子」仍等于把寿命交给模块；定案改成**引擎侧死亡 phase 表**（store 的逆操作，与构造表同构），Sim 只保留薄 destroy 管线 + 世界图阶段。现行全量摊入 `uninit_with_context` 是保真摊平，**改造时应拆，而不是继续加长。**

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
3. **Module 状态由 store 拥有**；实体不持 `Box<整模块>`，也不需要 id/句柄——位即声明。  
4. **存储改为可池化 / 可连续扫的方向**（至少：同质组件连续；实体可 slab/arena 或稠密数组——方案另开 ADR）。  
5. **删除路径：薄 `destroy` + 引擎死亡 phase 表**：每个 store 一个逆操作 phase，按固定序执行（与 `construction_phases` 对称）；世界阶段只留 PointerExpired / Participation / pending_delete。**禁止**继续把新业务拆卸堆进 `uninit_with_context` 长函数。  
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
  modules: ModuleBits          ← 只表示「声明了谁」（静态）
ModuleStores（目标：状态在表）
  Miner[id], Capture[id], …
World（名单 / PointerExpired / pending_delete）
```

| 概念 | 职责 | 今日对照 |
|------|------|----------|
| `Presence` | 参与模式：Staging / Active / Carried / Hidden / DeadQueued | `in_limbo` + `object_alive`（lossy 映射） |
| `CapabilityBits` | Logic / Display / Mark / Targetable / Selectable | Logic 成员、Display、cell_marked 等门闩 |
| `ModuleBits` | 功能模块**声明**（静态；位=声明，行=按需） | 今日由 `Option/Box` 是否存在派生，语义待改 |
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
  modules: ModuleBits,            // 过渡：本期仍派生，语义改为「声明位」
  miner: Option<Box<Miner>>,       // 仍权威状态（P1 收尾删除）
  …
}
```

**位的来源必须收敛到声明，而不是 `Option::is_some`。** 今天 `install_techno_components` 末尾调 `sync_module_bits()`，而矿车在运行期还会 `entity.miner = Some(...)`（`miner_system`），于是位随运行期变、且存档重载不重算——位与声明脱钩。按定案：

- **位 = 声明**：该类型（builtin 表）或该 INI（`[external_module]`）是否声明此模块，构造期一次算定；
- **行 = 状态**：该实体当前是否需要此模块的状态（`MinerStore` 有行才代表有状态）；
- 位为 1 而 store 无行必须合法（例如被引用的建筑尚未生成子对象）；
- `sync_module_bits()` 的输入改为声明表，`Option<Box<…>>` 不再参与；P1 删掉 `miner` 字段后该函数只剩这一步。

P1 现状记录：字段仍是权威（`miner_system` 仍写 `entity.miner`，`miner/store` 每帧从字段重建行），所以此刻「状态已搬完」不成立；写方按 mission 迁完再删字段。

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
  → 引擎死亡 phase 表（与 construction_phases 对称）
     每个 phase = 一个 store 的逆操作，固定序执行
  → World::detach_graph (PointerExpired…)
  → presence=DeadQueued; capabilities 清空
  → pending_delete → remove Core + 各表行
```

**不设模块级 `on_uninit` 钩子。** 保留它等于让模块接管寿命，与定案（模块是函数式系统，销毁 entity 即可，系统不接管生命周期）矛盾。死亡 = 引擎侧第二张 phase 表：今天 `uninit_with_context` 手写的 `free_all_captures → release_locomotor → leave_team → kill_passengers → bomb_defuse → notify_pointer_expired → ObjectKind 分支 → pending_delete` 逐条落成 phase，与构造表同构、可审计、可加 golden trace。

**落地（2026-12-01，E50）：** 析构体已拆成 24 条死亡 phase（`src/sim/world/lifecycle/removal_phases.rs`），与构造侧 `INSTALL_PHASES` 同构：
`pub(super) type RemovalPhase = fn(&mut Simulation, &mut RemovalCtx<'_>)`，`REMOVAL_PHASES` 按原语句序点名（`module_release` … `store_removal`），
`finalize_and_remove_common` 只剩薄驱动——classify → Spotlight 先走 `destroy_spotlight` → 建 `RemovalCtx` → `for phase in REMOVAL_PHASES { phase(self, &mut removal) }`。
每条 phase 的签名是 `fn removal_xxx(&mut self, ctx: &mut RemovalCtx<'_>)`，函数体逐字取自原函数体；前置别名把 `ctx.id` / `ctx.kind` / `ctx.game_state` / `ctx.foot` / `ctx.infantry` / `&mut ctx.context` 还原成原本的局部名。
`RemovalCtx` 只持有调用方上下文（id、kind、GameState 字节、`UninitContext`、两个由 category 派生的布尔），不借 `Simulation`，所以 phase 仍能以 `&mut self` 走原世界。

**落地（2026-12-01，E51 释放主语）：** ① 表序 golden——`REMOVAL_PHASES` 改为 `RemovalStep { name, run }`，`record_removal_phases_for_test` 是一个可选的顺序水龙头（单独一条 `removal_phase_trace`，不碰既有逐字节 trace），`removal_order_tests` 用 Unit 与 Infantry 各跑一遍全表并比对原语句序（对调 `tracking_unregister` / `foot_limbo` → 两条 golden 失败）。② `Presence` 四态读模型（`lifecycle::Presence`：`Limbo` / `Placed` / `Dying` / `DeadLimbo`）——由 `ObjectLifecycle` 的两个原生字节派生，**不加存储**；`every_uninit_exits_through_dead_limbo` 钉住「每条死亡路径都经 UnInit 的 Limbo → 清 Alive 落到 `DeadLimbo`」，`Dying`（清了 Alive 却仍在图上）是原生 UnInit 序不产生的组合，只有测试旁路能造出。

**E53（热模块接链）判定不做：** `unit_ai` 桶 16.6 ms 由 Techno AI 约 20 个逐对象 `*_step` 组成（`techno_ai/common_body.rs`：`veterancy_promotion_step` … `flash_step`），没有一个的状态已住在模块池；VoxelRecoil 是唯一纯行状态的候选，但它的更新（Techno 6FA4D1，`ChargeTurret` 之前同一 visit）受 `quiet` 门控，20k 静止军根本不跑，搬到帧末批还会改同 visit 序（sim-scale deviation）。接链必须先把一个 step 的状态搬进模块池——那是 E48 之后的「step → 池」工作，不是接线；pathfinding 25.6 ms 已由 `movement::path_batch` 批处理持有。

仍未收口：`entity_layout` 里没有 `destroy_contract`/`CapabilityBits`；死亡入口仍是三条（drain、四处直接 scalar、cargo 循环），只是现在都汇到同一张表；**E52（合并死亡入口）判定不做**——三条对应三个原生调用点（`ProcessPendingDelete` drain、cargo 循环里的 TemporalClass 析构、scalar 析构），各自的 GameState 与调用语义不同，合并会抹掉原生证据，且析构里重复的 Limbo 调用在 `techno_limbo_with_context`（Limbo 0x006F6AC0）已有 AlreadyLimbo 早返回，不是重复工作；Limbo 总闸（L3）与逻辑 UAF 窗口（L4）仍待后续；`scalar_delete_building_cargo`、`detach_all*`、`process_pending_delete_with` 仍是各自入口。释放不允许失败、状态机、消费式句柄与级联顺序见 §2.5.3。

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

**落地（2026-11-27）：** 原生瀑布拆成 17 条 phase（`construction_phases.rs`，序=原语句序）；扩展走 `ModuleCatalog` 的 `on_construct` hook（`external_modules.rs`，链序后置批跑（§2.5.4），驱动零点名）；Ares 六个覆盖写收进 `sim/ares_construction.rs`，Phobos AE/Shield 自注册。`InstallCtx`（`install_ctx.rs`）为 phase 与 hook 的统一视图。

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

## 2.4 可扩展 SDK + Manager 主体（共识目标态）

细则见 **[ModuleTrail-proposal.md](ModuleTrail-proposal.md)**（v2）。此处写入 Plan 主线，与 §1.2 生命周期问题、§2.1 实体外迁、§2.2 构造解耦对齐。

### 2.4.1 两段式扩展（冷 / 热）

```text
冷路径（开局一次，可烦）：
  INI [external_module] → Name / Wasm|Native / Entry
  → 加载已编译工件（不 JIT 源码）
  → call Entry → 模块通告 lifecycle + provide（名字 + 函数指针）
  → CallTable / LifecycleTable（`ManagerTable` 待 M4 用 `reflection` 重建）

热路径（每帧 / 互调）：
  update 批 + Manager 公开查询 API
  → 按名查表得到纯函数指针（`fn(QueryCtx<'_>) -> CallResult`；`QueryCtx` 内是只读 `StoreSet` + `CallArgs`）
  → 不做每调用 Any / TypeId / downcast（值级反射只出现在返回值的只读封装，见 §2.4.1a）
  → 解耦 external 与底层功能包的强调用绑定；支撑闭源包
```

周期硬钩子对外只认 **construction** 与 **update**；**死亡不是钩子**——由引擎死亡 phase 表执行（§2.1.1 D），模块不接管寿命。其余能力靠宣称进表，不钉死结构体字段。开发者引用 SDK 模板 `.rs`，实现入口与声明后自由发挥，经公开 Manager/引擎 API 互操作。

### 2.4.1a M2 已落地：provide + list 试点（2026-11-28）

`sdk` 从单文件拆成目录 `src/sim/sdk/{mod,reflection,store_set}.rs`：

- `mod.rs`：`ModuleRegistrar`（`lifecycle(caps)` / `provide(name, callee)`）、`LifecycleTable`、`CallTable`（`BTreeMap<&'static str, CallEntry>` + `names()/list()`）、`SdkTables::query(name, CallArgs, StoreSet)`；`CallEntry { name, source: ModuleIndex, callee }`；`CallArgs { entity: u64 }`（三元组 ABI 已搁置，去掉 a/b）。
- `store_set.rs`：`StoreSet<'a>` 是 `&ObjectSubstrate` 的只读门面（`is_harvester` / `miner_state` / `miner_row` / `storage_bales` 全部转发），不复制第二份逻辑；模块看见的就是这一层。
- `reflection.rs`：`Reflected` + `ReflectValue`（`of::<T>` / `reflect::<T>` / `take::<T>`）**只读**，Any 只活在这个文件里；跨模块返回结构化值走它，注册路径与热路径都不做 per-call downcast。

试点 = 矿车：`miner.status`（`STATUS_CAPABILITY`）由 `register_miner_sdk` 以 `reg.provide(..., Callee::Query(miner_status))` 宣称，答 `MinerStatusView { state, kind, cargo, capacity, harvesting }`；无行答 `Declined`，未知名答 `UnknownName`。调用方是新增的 `Simulation::miner_status(stable_id)`，`src/app/telemetry_capture.rs` 改走它，app 不再直连 `miner_store()`。

注册失败不再 `assert!` 掉进 OnceLock 初始化：`RegisterError { DuplicateName, EmptyName, DuplicateLifecycle }` 逐条收集，`merge_claims` 全量拒绝并一次列出。`ManagerTable` / `ManagerPayload` / `CallAbi` / `MinerManagerHandle` 已删除——M4 用 `reflection` 重建管理表，而不是恢复 `dyn Any` 句柄。

### 2.4.1b M1 已落地：catalog 只登记 pack（2026-11-28）

`ExternalModuleEntry` 与 `external_entries()` 手写 fn 表已删除；catalog 里只剩 `register_packs(&mut ModuleCatalogBuilder)` 一处命名 pack，按声明序 `ares_construction` → `attach_effect` → `shield`。每个 pack 自己声明模块名、探针与 SDK 登记入口，引擎只排序。

三个 pack 在**所有构建**里都声明自己的行。`phobos_attach_effect` 无条件 `declare_external_sdk`，`attached` 探针与 `on_construct` 内部按 feature 分支（无该特性时恒 false / 空实现）。`shield` 的实现（`Seldom.shield`、`Shield.*` 读取器、warhead 字段）本身只随 `phobos` 编译，所以 `declare_shield` 在无该特性时声明一行空行：探针恒 false、注册一个不 claim 任何东西的 SDK 入口。构建分支因此只出现在 pack 自己的文件里（`attach_effect.rs` 与 `external_modules.rs` 的 `declare_shield`），catalog 的 pack 清单不再有匿名 cfg 项。

- 收益：catalog 形状与 module index 跨构建一致，存档里的 bit 不再随构建漂移；模块是否 live 由游戏数据（`Shield.*`、`AttachEffect.AttachTypes`）决定，而不是由构建决定。
- 边界：`shield` 的**实现**仍随特性编译（拆掉它要把 `Seldom.shield`、规则读取器与 warhead 字段都改成无条件，另一条链）。pack 集合仍是编译期常量，因为 pack 就是编进二进制的 Rust 模块；「新增 pack 不改引擎」要等 M5 的工件加载。
- 回归测试：`sdk_tests::every_linked_pack_is_declared_in_every_build` 断言三个模块在 registry 里按序存在、且 `LifecycleTable.construction` 恒为 3 条（无 phobos 的旧代码上该测试失败）。

### 2.4.1c M3 已落地：每个模块一行 update 占位（2026-11-28）

`LifecycleTable.update` 从「被认领的钩子列表」改成「每个 catalog 模块一行」：`UpdateSlot { module, name, hook: Option<UpdateHook> }`，按每局更新链序排列（没有包声明 `Update.After=` 时即 catalog 序）。模块在自己的 `sdk_register` 里用 `reg.lifecycle(LifecycleCaps::update(hook))` 认领本行；没认领的模块保留 `hook: None` 的占位行。

- **位置**：批从 pending-delete 之后移到 `commit_native_frame` 之前。钩子看到的是本帧活集，不会碰到帧末死亡清扫已移除的实体；帧序仍是 N 之内（提交前）。
- **驱动**：`run_update` 只跑认领过的行并返回实际条数；占位行不产生间接调用。没有模块认领时整批只付一次 `claimed_updates()` 检查。
- **顺序**：模块的位置只由每局更新链序决定，不取决于它今天有没有 claim；把占位换成真钩子不改链序。
- **回归测试**：`sdk_tests::every_catalog_module_owns_an_update_slot`（23 行、同序、当前全部未认领）；`run_update_runs_claimed_slots_and_skips_placeholders`（两个认领夹一个占位 → 只跑 2 条，序为链序）。
- **边界**：`UpdateCtx` 仍把整个 `&mut ObjectSubstrate` 交给钩子（审计 A3 未解）；收窄视图随 M4 的管理器边界一起做。

### 2.4.1d ApiSnapshot 已落地：SDK 的冻结投影（2026-11-28）

`src/sim/sdk/api_snapshot.rs`：从 `SdkTables` 派生一份只读投影 `ApiSnapshot` —— `modules()`（每模块 index + 名字，更新链序；没有包声明 `Update.After=` 时即 catalog 序）、`capabilities()`（名字序的名字 + 归属模块）、`construction_hooks()`、`update_rows()`（每行 index + 名字 + 是否认领）、`claimed_updates()`、`hash()`。它是 CallTable 与 LifecycleTable 的**投影**，不是第二份权威：`merge_claims` 成功时投影一次，`SdkTables::snapshot()` 只读返回。

- **为什么现在做**：§2.5.6 把「ApiSnapshot 的 hash 口径」列为未定；hash 一旦要进 `multiplayer_rules_digest` 与存档 manifest，口径必须先写死并有测试。今天它还没有消费者（装配表未落），但口径已冻结。
- **hash 口径（写死）**：FNV-1a 64，按序覆盖——每个模块行（index、名字、`0` 分隔）、每个能力行（名字序：名字、`0`、归属 index）、构造钩子数（little-endian u64）、释放钩子数（little-endian u64）、每个释放行（index、是否认领、名字、`0`）、每个更新行（index、是否认领、名字、`0`）——释放行在更新行之前，与 `project` 的写法一致。同一构建的相同宣称 → 同 hash；新增、删除、改归属或改认领 → hash 变。
- **边界**：投影只含名字与数字，不含函数指针，因此可以安全地写存档与日志；`sim::sdk` 仍是 `pub(crate)`，对外暴露面按 §2.5.6 第 4 条处理。
- **回归测试**：`sdk_tests::api_snapshot_lists_the_hosted_modules_and_hashes_stably`（模块数 / 更新行数 = catalog 长度、`miner.status` 归属 miner、同一构建两次同 hash）；`a_new_capability_or_update_claim_changes_the_snapshot_hash`（能力行按名排序；新增能力与认领更新都改 hash）。`sdk_tests` 现 11 项通过。

### 2.4.2 Manager 接替「更新与寿命主语」（统一主体）

**目标：** 各功能模块有自己的状态 store（id→状态）与登记进 `ManagerTable` 的查询/命令面；没有「管理器对象」。`Simulation` 退化为编排壳：开局合并宣称、按系统表序 **触发** Manager.update、协调存档与命令——**不再**是 Logic 大 switch 里顺带 `as_mut` 模块、也不再是 `uninit` 上帝函数里手写级联的唯一主语。

| 今日（断裂，见 L2/L8） | 目标 |
|--|--|
| 更新主语：Logic 扫对象 → AI/mission 分支 | Manager / 系统表序触发 update |
| 寿命/释放主语：`uninit_with_context` 堆万责 | 薄 `World::destroy` + 引擎死亡 phase 表逐 store 卸行（无模块钩子） |
| 模块态：挂在 `GameEntity` 上 | Manager 拥有；实体留身份 + bit |

这直接对准 §1.2：**统一更新主语与模块寿命主语**——Plan 里的生命周期问题在架构上靠 Manager 体系收口，而不是继续加长 `uninit`。

**分层（定案）：** 生命周期（全局帧推进、卸行）由 **entity 根管理器** 负责；物理等可设 **子管理器**，子管理器只从根管理器领调度，不自行启动帧。管理器 **无状态**：状态在 `id → State` 的 store 里，管理器是「连续池化 entity 池上方的管理模块」，负责按 entity 调度与寿命，提供查询与命令。于是 `ManagerTable` 只登记「名字 + store 访问 + 查询/命令函数指针」，既不存 `Box<dyn Any>`，也不需要 downcast。

**调度主权（定案：module-major）：** 根管理器按系统表序批跑各模块 update，而不是沿对象逐个走完所有模块。代价写明：与 gamemd 的 entity-major 逐对象顺序不再等价，「逐帧等价」作废为验收手段，改用**同 tick 效果 + 状态哈希**与 golden 场景；任何顺序差异在 PR 里记录以便对照 playtest。

**模块身份是对局契约（细则见 §2.5.5）：** builtin 是固定编号的闭集（`#[repr(u8)]` 判别值；Ares 特殊，暂留 builtin）；external 是可追加表，编号 = `BUILTIN_COUNT + 规范序`（按 entry 名排序，不看 INI 书写序），启动时一次定死。因此模块清单与编号必须进 `multiplayer_rules_digest` 与 rules parts（缺模块拒开局并点名）、存档只存清单（重载缺模块时明确报错），不得让同一条 INI 在两台机器上给出不同编号。

**跨模块请求：** 不做同帧重入调用（`&mut` 会撞同一 store）。模块声明依赖边，根管理器按拓扑序批跑；v1 的 CallTable 只登记名字与函数指针，不实现路由调用方。

P1 `MinerStore` = 该方向的第一个 store 雏形；后续模块外迁都补上「管理器描述 + 可选 provide」。

### 2.4.3 相对远端 `main` 的取舍（记录在案）

远端 `main`：构造仍是 `install_techno_components` **大瀑布**（Ares/Phobos 写死其中）；扩展主推 **Wasm guest 能力总线**（RFC 0001），**不拆** Entity/三管线抽象。

本分支目标态：

- 内核：**零售 phase + 模块外迁 + Manager 主语**（解决上帝对象与 L8）；
- 扩展：**INI 发现 + Entry 宣称 + CallTable（名字 + 函数指针）**（加包不改引擎源码；可闭源）；
- 与上游 Wasm **可对接、不互相替代**——guest 可挂在同一调用/查询面之上。

**判断（共识）：** 对本工程「可扩展且可维护内核」而言，本抽象优于远端 `main`「瀑布不变 + 仅加 Wasm 旁路」——后者产品面强，但宿主接线与上帝对象双线债仍在。

---

### 2.5 数据布局、从属实体、释放协议与调度顺序（2026-11-28 定案）

四条定案一起生效，互相咬合：**一个模块一个池**、**从属实体是关系**、**释放自实现且不允许失败**、**builtin 按原版顺序显式化 + external 按名插入**。每条都写了「为什么」和「不允许的做法」，避免下一轮退回今天的位置。

#### 2.5.1 一个模块一个池

```text
EntityStore      id → EntityCore          // 小核心：身份/类型/位置/朝向/生命/阵营/参与态/位集
MinerStore       id → MinerState          // 只装声明了 MINER 的 id
ShieldStore      id → ShieldState
…
ParentIndex      child_id → (parent_id, slot)   // 从属实体的父子关系，归实体图
```

- **不采用「把胖实体按字段切成一块、以簇代替模块池」**：那等于把今天的胖实体按块切，遍历时仍把用不到的字段拉进缓存。按模块分池后，一次 update 只扫装了这个模块的实体，工作集正比于该模块的实体数，不是 2 万。
- **采用「实体行成簇」（2026-12-01 定案，E46 起，§2.5.7）**：池化单位是实体行，不是模块。一个实体行 = 核心态 + 该原型固定装上的模块态，在同一个 cell 里；同原型 cell 连续成 slab。条件模块仍留各自行池——它们不是每个实体都有，内联会给所有实体加宽。模块行走仍走本节的稠密侧表，但一次访问只碰该实体自己的簇；代价是「按簇步进」替代「紧凑池顺序读」，先实现、事后用 20k profile 复核。
- 池的形态固定为「稠密数组 + 编号→槽位的代数表」：槽位复用带代数（generation），过期句柄能被抓住；**不用裸指针、不做链表**。模块位集用位图 + 稠密侧表（装了的编号连续排一份），比链表少一次指针追逐。
- 从属实体的行按父**连续追加**分配：一身附着效果的子行落在相邻槽位，父遍历子时是顺序访问。
- 存档按编号写；槽位顺序不是权威，读档后重建。
- **落地（2026-11-29，E10：稠密模块池）**：`src/sim/module_pool.rs` 新增 `pub(crate) struct ModulePool<T>`——`slots: Vec<Slot<T>>`（`Slot { id, generation, value: Option<T> }`）是稠密数组，`slot_of: HashMap<u64, u32>` 是「编号→槽位」表，`free: Vec<u32>` 记空槽。`insert` 对已存在的 id 原地替换、不换代数；对空槽复用则 `generation = generation.wrapping_add(1)`，新槽从 `1` 起。`remove` 归还槽位，`clear` 复用整块内存。`PoolHandle { slot, generation }` 与 `handle(id)` / `get_by_handle(handle)` 让移除前的句柄解析成 `None`，不会读到别人的行。`ids()` 按槽位序吐存活编号；文档写明「槽位顺序不是权威，要 id 序的调用方自己排」。`MinerStore` 的 `BTreeMap<u64, Miner>` 换成 `ModulePool<Miner>`，对外 API（`install`/`remove`/`get`/`get_mut`/`ids`/`sync_miner_store`）不变；存档权威仍是实体字段（双轨未退役），读档由 `sync_miner_store` 重建行。回归 3 条（复用槽需新句柄、同 id 重装保持槽位与代数、`clear` 后槽位复用且旧句柄失效）：`sim::module_pool::` 3 通过、`sim::miner::` 28 通过、`sim::snapshot::` 116 通过、全量 core lib 9435 通过 / 1 基线（`GameEntity is 1216 bytes` 上限 1208）。
- **仍缺（§2.5.1）**：①模块状态的搬家已收尾（E44 搬完最后一个 `miner`）：`GameEntity` 上不再有模块的 `Option<Box<_>>` 字段；②按模块的稠密侧表已落地（E45）：`src/sim/module_members.rs` 的 `ModuleMembers` 给 64 个 `ModuleIndex` 各一条升序 id 列表（桶内二分插入/删除），`masks: HashMap<u64, u64>` 反向记每个编号已索引的位，写入口 `note` / `restamp`（old^new 逐位）/ `forget` / `rebuild`；表挂 `ModuleRows::members` 并 `#[serde(skip)]`（不进存档、不进哈希，读档在 `renote_moved_module_bits` 末尾按位图 `rebuild` 一次）。写点全部收在 `ObjectSubstrate::note_module_index`（12 个 `note_*_row` 共用）、10 个自由 `install_*_row`、`GameEntity::sync_module_bits` 的第三参 `rows`（走 `restamp`）与 `forget_module_rows`。行走改 `ObjectSubstrate::ids_with_module`：读该模块自己的稠密表，再过滤 `EntityStore::is_walkable`（只吐 `Alive` 槽），成本是该模块的对象数；`EntityStore::ids_with_module` 的整表过滤删除，`UpdateCtx::own_entity_ids` 是同一入口。`debug_check_module_rows` 增加两条一致性断言（每个编号的 `members.mask` 等于 `entity.modules.bits()`；每个成员都有实体且带位）；③从属实体行「按父连续追加」不再是路线图项（2026-12-01：模块没有子模块，池化需求落在实体表本身，见 §2.5.7）；④模块池的行不单独存档：`module_rows` 的 `behind_anim` / `ares_super` / `voxel_recoil` / `damage_fires` / `low_bridge_tube` / `rocking` / `invulnerability` / `bomb` / `capture_manager` / `slave_manager` / `cloak` / `spawn_manager` / `disguise` / `miner` 直接随 substrate 序列化（`ModulePool` 手写 serde，只写 id 序的 `(id, 值)`，读档 `insert` 重建，位由 E30/E31 的重盖章补齐），双轨退役后仍要补版本迁移。

#### 2.5.2 从属实体是关系，不是新种类

- 实体只有一种。**不新增 `EntityKind::Child`**，只新增「父 + 槽位」这条关系。所有系统只判断「有没有父」，不判断「是什么种类」——否则每个系统都要多一个分支。
- 两类子对象按门槛分：**附庸**（无独立编号、不能被选中/打死/单独存档，就是父模块里的一个小数组）与**从属实体**（有独立编号、进模块池、由父驱动更新与释放）。
- **升级门槛（四条全满足才升）**：能被单独选中 / 能被单独打死 / 要单独存读 / 会被别的系统按编号查到。缺一条就留成附庸。理由是成本：子实体要占编号、占池行、占存档、占同步；20k 单位各挂十个附着效果就是 20 万实体。
- 父子链接归**实体图**（`ParentIndex`），模块只读。子可以读父，**父不读子的内部字段**；要改父的状态走父的模块接口。
- 编号确定性：子编号要么由「父编号 + 槽位」推导，要么由确定的创建顺序分配；不能来自随机或哈希序。否则联机两边同场战斗编号错位，存档也读不回。
- 子更新的数据来源：父在自己的 update 里把必要数据（位置、朝向、目标）写进子行，子模块的 update 只扫子池，不回头扫父池——避免一个系统里跨两级池同时可变借用。
- **未落地与依据（2026-11-29）**：`ParentIndex` 仍没有真实消费者。今天唯一的「父子」是两类：附着效果（`AttachEffectInstance`）是父模块内的小数组，按 §2.5.2 的门槛属于**附庸**，不占编号；spawn / slave 子对象用原生 `SpawnOwner` / `Slave owner` 字段，父死时由 `pointer_expiry` 的引用扫描清链。先建一张没人读的空索引只会重复 `ModulePool::handle` 的死代码问题。等第一个同时满足四条门槛（可单独选中 / 可单独打死 / 要单独存读 / 会被别的系统按编号查到）的子对象出现，再引入 `ParentIndex { links: BTreeMap<u64, (u64, u32)>, children: BTreeMap<u64, Vec<u64>> }`（BTreeMap 保证存档确定性），并把引用扫描改成读索引；在此之前不改现有的 spawn/slave 语义。
- **2026-12-01 决定**：`ParentIndex` 退出路线图。模块没有子模块，池化需求落在实体表本身（§2.5.7）；这条留作「将来出现四条门槛全满足的子对象」的记录，不排期。

#### 2.5.3 释放协议：自实现、不允许失败

```text
槽位状态： Alive → Releasing → Released（槽位不在数组里就是空；`insert` 复用空槽后回到 `Alive`，没有单独的 Vacant 态）
```

- **释放不是 `Drop`。** `Drop` 拿不到世界、不能失败、不能等待、字段顺序由编译器定；把世界语义写进去，最后一定靠全局状态或 `unsafe` 取上下文。
- 取实体返回**消费式句柄**（`EntityMut`），唯一出路是 `release()`；漏调则借用结束后再也拿不到，下一次访问撞状态机报错。漏释放由状态机抓，不由 `Drop` 兜底。
- **`Drop` 只做两件事**：回收内存；debug 下断言「这个槽位确实已 release」。生产构建最多记一条日志，绝不做世界操作。
- **释放不允许失败（定案）**：每个模块的 release 内部只记错误、不 panic；外部插件的 release 用隔离层包住，炸了记下来继续下一个。整条链必然跑完，槽位落到 `Released`。不做「部分完成、下一帧收尾」的分步协议——RA2 的释放都是同步的，分步只会拉长半死窗口。
- **级联三条硬规则**：后序（先解链，再释放子，最后释放父；父的数据留到子释放完，因为子解挂要读父）；迭代（队列一层层来，不递归，防子生孙爆栈）；幂等（父子同帧进待删队列是常态，第二次进来什么都不做）。
- 封装只在**实体仓库边界**一层：模块内部的小结构照常用 `Drop`。判断标准一句话：这个东西的消失，外面有没有人需要知道？需要就走协议，不需要就交给 `Drop`。
- **落地（2026-11-29，E9：释放状态机 + 消费式句柄 + 隔离层）**：槽位状态机进 `EntityStore`——`#[derive(Clone, Copy, PartialEq, Eq)] pub(crate) enum SlotState { Alive, Releasing, Released }`（E15 删掉 Vacant：不在数组里就是空） 与 `states: Vec<SlotState>` 并列于 `entities`/`sleep`（不存档、不哈希、读档一律 `Alive`），`insert` 的四条路径都置 `Alive`，`compact` 随槽位交换/截断，`remove` 先 `debug_assert!(Alive | Releasing)` 再落 `Released`。取行只剩一条出路：`begin_release(id)` 负责 `Alive → Releasing`（幂等），`release_entity(id) -> Option<EntityRelease<'_>>` 只对已在 `Releasing` 的槽交出消费式句柄，`EntityRelease::into_entity(self)` 是唯一终点（内部调 `remove`）；句柄 `Drop` 只在 debug 断言 + 记日志（`release handle for entity {} dropped without into_entity`），不碰世界。`begin_release(id) -> bool` 幂等（E29 起返回 `ReleaseStart` 三值，见 §2.5.4），生产路径在 `finalize_and_remove_common` 开头对 `ObjectKind::Entity` 调用，`src/sim/world/lifecycle/uninit.rs` 的删除尾改成 `release_entity(...).and_then(|r| r.into_entity())`，只有 id 已不在任何槽位时才回落到 `remove`。失败隔离层是新文件 `src/sim/world/release.rs` 的 `isolate_extension(step, f) -> bool`：`catch_unwind(AssertUnwindSafe(f))`，炸了记 `release step "{step}" panicked; the release chain continued` 并返回 `false`，链继续——今天接的是 phobos 的 tracking begin/end uninit 两步；`src/sim/world/release.rs` 在 E12 起不再 `cfg`，SDK 无条件调用它。回归 5 条（状态迁移、槽位复用回 `Alive`、二次释放无句柄、漏释放句柄 `#[should_panic]`、隔离层后下一步仍执行）：`sim::entity_store::` 18 通过、`sim::world::lifecycle::` 14 通过、全量 core lib 9432 通过 / 1 基线失败（`GameEntity is 1216 bytes` 上限 1208）。
- **审计修正（2026-11-29，E11）**：`release_entity` 只对 `Releasing` 槽发句柄（`Alive` 直接返回 `None`，必须先 `begin_release`），状态机的中间态不能再被跳过；回归 `an_alive_slot_does_not_hand_out_a_release_handle`。
- **落地（2026-11-29，E12：模块 release 钩子）**：SDK 多了一等公民的 release 接口——`pub type ReleaseHook = fn(&mut ReleaseCtx<'_>)`、`LifecycleCaps::release(hook)`、`ReleaseCtx { substrate: &'a mut ObjectSubstrate, stable_id: u64 }`。`LifecycleTable` 在 update 行之外并排一份 `release: Vec<ReleaseSlot>`（`module` / `name` / `hook`，每个模块一行，未认领的是占位），`merge_claims_in_order` 让两种行共用 `order_chain` 按本局链序排序；`SdkTables::run_release(&self, &mut ReleaseCtx) -> usize` 逐行跑 `isolate_extension(name, || hook(ctx))`——炸了记账后继续，返回值是尝试过的钩子数（含 panic），链必然走完。生产调用点在 `finalize_and_remove_common` 的 `begin_release` 之后、删除尾之前：实体仍 `Releasing`、行仍在，模块先撤自己的状态，级联归引擎；`src/sim/world/release.rs` 因此不再 `cfg`。`ApiSnapshot` 新增 `release_rows()` 与 `release_hooks()`，每行的 index/claimed/name 在 construction 计数之后混进 hash。回归 2 条：`a_claimed_release_hook_runs_for_the_released_id`（`run_release` 返回 1、钩子收到 stable_id、投影计数 1）、`a_panicking_release_hook_does_not_stop_the_next_module`（两个模块、第一个 panic、第二个仍收到、返回 2）；`sim::sdk_tests::` 14 通过、`sim::world::lifecycle::` 14 通过、`check -p vera20k --lib --bins` Finished。
- **审计修正（2026-11-29，E13）**：`UpdateCtx` 与 `ReleaseCtx` 的 `substrate` 字段收成私有，只能经 `UpdateCtx::new` / `ReleaseCtx::new`（`pub(crate)`）构造；模块侧只留 `frame()`、`miner_store()` 与 `stable_id()` 访问器，不再整块交出 `&mut ObjectSubstrate`。`sim::sdk_tests::` 14 通过。
- **落地（2026-11-29，E14：第一个 release 钩子消费者）**：miner 模块在 `src/sim/miner/store.rs` 的 `register_miner_sdk` 里 `reg.lifecycle(LifecycleCaps::release(release_miner))`；`release_miner(ctx)` 用 `ctx.miner_store().remove(ctx.stable_id())` 在实体仍是 `Releasing`、行仍在时删掉侧表行，删除漏斗不再自己动这张表。每帧末的 `sync_miner_store` 仍是双轨重建（实体字段今天还是写权威），只是删除当帧已经由钩子保证；权威迁移后它才退为读档兜底。回归 `the_miner_module_releases_its_row_through_the_sdk_hook`：真实构造 HARV，断言 `sdk_tables().lifecycle.claimed_releases() == 1`，调钩子后行消失；`sim::miner::` 29 通过、`sim::sdk_tests::` 14 通过、`sim::world::lifecycle::` 14 通过、`check -p vera20k --lib --bins` Finished。
- **审计修正（2026-11-29，E15，按 design-auditor-3 报告）**：①`finalize_and_remove_common` 现在只有 `begin_release` 返回 true（`Alive` → `Releasing`，或已经是 `Releasing`）才跑 release 钩子，第二次 finalize 不会在 `Released` 槽上重跑；②删除删除漏斗里直接 `miner_store.remove` 的重复写，miner 行只由模块钩子删除（漏斗末尾改为 debug 断言「行已不存活」）；③`SlotState::Vacant` 删除——槽位不在数组里就是空，enum 只剩 `Alive` / `Releasing` / `Released`，`begin_release` 对 `Released` 返回 false，文档同步；④`ApiSnapshot` 不再只混 release 计数，`release_rows()` 把每行 index/claimed/name 混进 hash，换认领模块会换 hash；⑤`ModulePool::handle` / `get_by_handle` 收成 `#[cfg(test)]`（没有生产消费者前不占 API）；⑥miner 的回归测试改成走真实删除漏斗（`uninit_with_rules` + `process_pending_delete_with`），不再直接调钩子、不再读进程单例。`sim::miner::` 29、`sim::sdk_tests::` 14、`sim::entity_store::` 19、`sim::snapshot::` 116、`sim::module_pool::` 3、`sim::world::lifecycle::` 14 通过，`check -p vera20k --lib --bins` Finished。
- **审计修正（2026-11-29，E18）**：`EntityStore::remove` 收成 `pub(crate)`，删除漏斗的回落只对「不在任何槽位」的 id 生效；`insert` 对 `Releasing` 槽加 debug 断言（释放进行中的槽不能写回 `Alive`）；读档时名字相同而 claims 不同报新的 `ModuleCapabilitiesMismatch`，不再渲染两个空列表；shield 包在没有 phobos 的构建里也 claim 同样的 construction 行，`ApiSnapshot` hash 与存档 manifest 不随构建变化（跨构建存档仍由 layout 拒绝）。
- **仍缺（§2.5.3）**：①释放仍是 `uninit_with_context` / `finalize_and_remove_common` 两侧的手写语句序，没抽成死亡 phase 表（§2.1.1 D）；②级联的「后序 + 迭代队列 + 幂等」今天由 pending-delete 与各 store 各管一段，没有一条统一队列；③release 钩子与隔离层已就位，miner 是第一个认领者，其余 builtin 仍无钩子（隔离层的消费者仍只有 phobos 两步）；④`EntityRelease` 只在实体删除漏斗用；`UpdateCtx` / `ReleaseCtx` 已收窄为私有 substrate + 访问器（`frame()`、`stable_id()`、`miner_store()`），模块拿不到整块 `&mut ObjectSubstrate`，但模块自己的实体池还没建（§2.5.1），删除仍由引擎漏斗完成。
- 与死亡 phase 表的关系：phase 表是**顺序**，释放协议是**机制**。每个 phase = 某个 store 的逆操作（从池里删行），phase 之间用队列串起级联；两者都要 golden trace 才能改顺序。

#### 2.5.4 调度顺序：builtin 按原版阶段显式化，external 按名插入

- **builtin 的顺序就是原版顺序**，不需 modder 理解，也不可配：构造侧已是 `INSTALL_PHASES` 的 17 条（每条带原生地址），更新侧以 20 个 builtin **模块名**为阶段锚（E21 定案，§2.5.6 第 1 条）；名字随模块名进文档与诊断（digest、parts、日志），改名要先加别名；golden trace 的产物尚未建立，等 §2.5.6 第 3 条一起做。
- **external 用 INI 声明插入点**：

```ini
[external_module]
Name=MyShieldPack
Entry=vera_module_register
Update.After=bomb            ; 插在某个模块之后（锚点是本局表里的模块名）
Update.Priority=100          ; 同一锚点内的排序，小的先
```

  规则：先按锚点插进本局表的 builtin 阶段链（锚点可以是 builtin 名，也可以是外部 entry），锚点内按 priority，priority 相同按 entry 名序（大小写折叠后升序，启动时定死；这决定的是**更新顺序**，模块编号另见 §2.5.5 的规范序）。没有 `Update.After` 的外部模块默认排在所有 builtin 之后。
- **启动时构造一条有序回调链**：每项 = {阶段名, 模块, 函数指针, 该模块的实体池}。帧内只走这条链，不再在驱动里点名任何模块。
- **每个模块只遍历装了自己的实体**（走位图/稠密侧表），不是「遍历全实体再问有没有这个模块」。今天走 `ObjectSubstrate::ids_with_module`，读该模块自己的稠密表（E45，见 §2.5.1「仍缺」②），成本是该模块的对象数；`UpdateCtx::own_entity_ids` 是同一入口。
- 这条链进 `multiplayer_rules_digest`（顺序不同 = 结果不同）；存档只存模块清单，不存链——链在启动时按同一份 INI 重建。
- **跨模块依赖**仍走声明边 + 根管理器拓扑序（§2.4.2），不重入对方 update：同一 store 的 `&mut` 会撞。
- **落地（2026-11-29，E6：更新链 + 构造走每局表）**：`src/sim/module_assembly.rs` 新增 `plan_update_order(catalog, decls)`，把 §2.5.4 的插桩规则变成一条确定序列：先按目录序排 builtin 行（即原版阶段序），再对每个 builtin 阶段用深度优先发出锚在它名下的外部包（同一锚点内按 `Update.Priority` 升序、再按 entry 名），锚在外部包上的包递进跟在其后，没有 `Update.After` 的包排在全部 builtin 之后。校验两条：锚点必须是本局存在的模块（否则 `UpdatePlanError::UnknownAnchor { entry, anchor }`），`Update.After` 边不能成环（否则 `Cycle { entries }`）；两者都进 `UpdatePlanErrors` 并由 `ModuleAssemblyErrors::update_plan()` 一次报全。链本身是 `ModuleAssembly::update_order()`，SDK 侧新增 `tables_for_catalog_ordered(catalog, order)`（`merge_claims_in_order` 把 `lifecycle.update` 行按链稳定重排，未排到的落到末尾），因此 `run_update` 走的行序就是链序——**身份不动**：包的编号与位图位仍由 `BUILTIN_COUNT + 名序` 定，插桩只改行序。构造路径也切到每局表：`Simulation::install_techno_components` 增加 `tables: &SdkTables` 参数（5 处调用点传本局 `assembly.sdk()`），构造期不再读进程单例。4 条回归测试（锚点之后、同锚点按 priority、未知锚点点名、成环拒绝）。
- **落地（2026-11-29，E7：链进 rules 协议）**：联机一致性现在覆盖模块链。`ProcessAssets::multiplayer_rules_digest` 读 `NativeRulesProcessOwner::selected_rules_root()`，用与 rules 加载同一个 `parse_external_modules` 读 `[ExternalModules]` 声明，再经 `external_modules::declared_module_chain(&ExternalModuleCatalog)`（`catalog_for_declarations` + `plan_update_order`）得到**链名序**，写入 `b"module chain\0"` 段：每个包 `entry` + 0 + `Update.After` 锚点（无则空）+ 0。**无声明时一个字节都不写**，所以纯原版数据的房间与旧构建仍然对得上。`app::rules_parts` 同名新增 `modules: Vec<String>`（链名序，`skip_serializing_if` 空，`VERSION` 仍为 1，受 8192 字节上限裁剪），玩家看到的是模块名而不是「有什么不一致」。链以**声明目录**为输入而不是 `RuleSet`：digest 在 `ProcessAssets` 里计算，那里只有进程 owner 与选中的 rules 根，没有本局 `RuleSet`（`NativeScenarioRulesLoad::rules()` 属于场景加载，不在这一层）。回归测试 2 条：`declared_chain_names_the_packs_in_run_order`（锚定包在前、无锚点在后、无声明为空）、`a_declared_module_chain_is_named_in_the_rules_parts`（parts 出现 `["shield"]`、同文件两次 digest 相同、无声明时没有 `modules` 字段）；`sim::module_assembly::` 8 通过、`app::process_assets::` 17 通过、`check -p vera20k --lib --bins` Finished。**事故**：对 `src/rules/mod.rs` 跑 rustfmt 会把整份 `mod` 列表按字母重排（`reorder_modules` 默认开），46 行无关改动——已 `git checkout --` 后只加一行；`mod.rs` 永远不跑 rustfmt。
- **落地（2026-11-29，E8）**：app 开局与读档现在都安装**本局**装配。`Simulation::install_module_assembly` 的返回类型换成公开的 `sim::world::ModuleAssemblyRefusal`（`String` + `Display` + `Error`），结构化 SDK 错误仍是 `pub(crate)`——不为 app 扩大 SDK 公开面（缺口⑨）。新鲜加载在 `src/app/loading/init.rs` 交付 `MapLoadResult` 之前调用，声明被拒即整次加载失败并带上完整条目；读档在 `src/app/persistence/mod.rs` 的 `PreparedLoad::prepare` 里 `restore_player_world` 之后调用（存档 manifest 已按构建集合接纳），失败走新变体 `PreparedLoadError::ModuleAssembly(String)`，`src/app/persistence/commands.rs` 的日志 match 同步收录。回归：`sim::module_assembly::` 9 passed（新增 `installing_the_match_assembly_replaces_the_default_one`：默认表含 `shield`，装 `[MyPack] Entry=ares` 后只剩 `ares`）、`app::persistence::` 137 passed、`check -p vera20k --lib --bins` Finished。
- **落地（2026-11-29，E16：模式 INI 的声明层）**：链的输入从「rules 根一份声明」扩展为「rules 根 + 选中模式 INI 逐层叠加」。`ExternalModuleCatalog::layered_over(later)` 按大小写折叠的 entry 名合并：后层同名 entry 原地替换（保留首层 section 顺序），新 entry 追加，`rejected` 也合并——因此 `Update.After` / `Update.Priority` 可以被模式改锚点，重复 entry 仍然只报一次。app 侧新增 `ProcessAssets::match_module_chain(rules, assets, mode)`：先读选中 rules 根，模式存在时 `select_mode_ini(assets, Some(mode))` 再叠一层，最后走同一个 `declared_module_chain`；`multiplayer_rules_digest` 与 `multiplayer_rules_parts`（每个 mode 各自算一份 `modules`）都改走它，所以同一房间在不同模式下对链的判定一致。回归 2 条：`a_later_layer_overrides_one_entry_and_appends_the_rest`（核心合并语义）、`a_mode_ini_reanchors_a_declared_module`（`audio_test_install` 里 rules 根声明 `shield` 锚 `miner`，选中的模式文件把同一 entry 改锚 `infantry`：digest 不同、`modules` 名序相同）；`rules::external_module::` 4 passed、`app::process_assets::` 18 passed，全量 core lib 9441 passed / 1 基线，`check -p vera20k --lib --bins` Finished。
- **审计修正（2026-11-29，E17，按 design-auditor-4 报告）**：①「哪个声明胜出」只剩一个 owner——`ExternalModuleCatalog::upsert` 按 entry 名原地替换，`parse_external_modules` 与 `layered_over` 都调它；因此合成后的场景规则根里，模式/地图层同名 entry 是**覆盖**而不是 `rejected`，装载不再因为一层重声明拒绝整张图，E16 的改锚在**对局里**真正生效（新增回归 `an_overridden_declaration_installs_and_reanchors`：规则根 `shield` 锚 `bomb`，后一层同名段改锚 `infantry`，`install_module_assembly` 通过且链里 `shield` 紧跟 `infantry`）。②`parse_external_modules` 的文档写明入参通常是**合成后**的 `IniFile`（rules 根 → 模式 → 地图，按层序），单文件只是单层特例。③修复 `src/sim/sdk/api_snapshot.rs` 三处「registration order」注释，实际是链序。④`src/app/loading/init.rs` 的安装改为 `if let Some` + `else bail!`，不再有静默留用构建默认包集的路径。⑤`ModulePool` 的 `PoolHandle` 类型与访问器一并收成 `#[cfg(test)]`。⑥Plan §2.5.3 的状态图同步为 `Alive → Releasing → Released`（无 Vacant）。回归：`rules::external_module::` 4、`sim::module_assembly::` 10、`app::process_assets::` 18 通过，全量 core lib 9442 passed / 1 基线，`check -p vera20k --lib --bins` Finished。
- **审计修正（2026-11-29，E11）**：`run_update` 的链序测试改走 `merge_claims_in_order`（真正重排后再跑），新增 `an_anchored_pack_runs_after_the_stage_it_names` 经 `tables_for_catalog_ordered` 断言锚定包紧跟锚点、快照同序；`a_pack_runs_after_the_stage_it_names` 走 `ModuleAssembly::from_rules` 断言链序；文档里「同 priority 按注册序」改为按 entry 名序，`Update.After=BombList` 的示例改为模块名 `bomb`（阶段名仍是 §2.5.6 的缺口）。
- **落地（2026-11-29，E19：三个管理器的类型门）**：`type_declared` 又移植 3 个门，全部有原生依据：`spawn` ← `object.spawns.is_some() && object.spawns_number > 0`（`TechnoClass::Init_Managers @ 0x006F3F40` 的 spawn 描述符，`SpawnManagerClass` 构造 0x006B6C90 先在 `Spawns=` 解析出飞机类型、再要求 `SpawnsNumber>0`）；`slave` ← `object.enslaves.is_some()`（`Enslaves=` 的主人持有 `TechnoClass+0x2D8` 的 `SlaveManagerClass`）；`bomb` ← 四个技术单位分类（`BombListClass::Attach @ 0x00438E70` 把炸弹记在载体的 `ObjectClass+0x38`，联盟、`Bombable=`、建筑、血量都不测，所以任何 Techno 都能被安放）。声明是安装的超集（安装还要求 `Spawns=` 解析为飞机、`Enslaves=` 解析为步兵），位 1 行 0 因此合法。`capture` / `cloak` 继续用安装探针：capture 的判据要读 `GetWeapon(0)` 的 warhead 是否 `MindControl`（`0x006F4090..0x006F40F2`），缺 rules 输入；cloak 的安装不止类型种子——老兵武器的 `Ability=Cloak`（`has_weapon_ability`）、拾箱的 `StealthAbility`、Ares attached effect（`GameEntity::cloak_ability_active`）都按实体授予，只用 `Cloakable=` 的门会在运行中的 `CloakRuntime` 行上把位清成 0，恰好违反「位 0 行 1 禁止」，故等声明与实例授予分开再改。其余 8 个（building_art / damage_fires / animation / invulnerability / rocking / low_bridge_tube / ares_super / behind_anim）与上面两个一起保持安装探针，原因同 E2（安装由运行期事件触发，且多数缺原生安装判据）。回归测试 1 条：`manager_modules_follow_their_type_keys`（三条位断言都走生产盖章 `sync_module_bits`）；`sim::game_entity::external_modules::` 18 passed、`check -p vera20k --lib --bins` Finished。
- **落地（2026-11-29，E21：阶段名词表冻结）**：§2.5.6 第 1 条的「20 个更新阶段」定案为 **builtin 模块名本身**，不再另造一套映射。理由：模块的 update 钩子由同一条批在帧末统一走链（`src/sim/world/master_frame.rs` 的 update 批），今天没有「哪个模块接管哪个帧相位」的证据；而 `LOGIC_STEPS`（`src/sim/world/master_frame.rs:88-109`）是 20 个**帧**步骤，属另一层，不能拿来当模块阶段名。因此 `Update.After=` 的合法锚点就是本局表里的模块名（builtin 名 + external entry），匹配大小写折叠。回归 3 条：`the_builtin_stage_vocabulary_is_frozen` 只按枚举序把 20 个名字钉死（改名会让它失败，提示改名前先加别名，不建汇编）；`an_anchor_matches_a_stage_name_in_any_case` 与 `an_external_entry_is_a_legal_anchor` 都走 `ModuleAssembly::from_rules` → `plan_update_order`，前者钉 `Update.After=MineR` 与 `miner` 等价，后者钉外部 entry 也能当锚点。`sim::module_assembly::` 13 passed。
- **落地（2026-11-29，E23：位图当行走源 + 链行走自己的模块）**：§2.5.4 的「每个模块只遍历装了自己的实体」有了机制。`EntityStore::ids_with_module(ModuleIndex) -> Vec<u64>`（`src/sim/entity_store.rs`，在 `keys_sorted` 之后）按升序吐出声明了该模块的编号：位图是行走源（§2.5.5），行不参与判断——声明了没行合法，有行没位仍由 `debug_check_module_rows` 抓。`UpdateCtx` 新增 `module: Option<ModuleIndex>` 与 `ids_with_module(module)`；`run_update` 在每个认领行调用钩子前 `enter_module(slot.module)`，于是模块侧 `ctx.module()` 就是自己这一行的身份（§2.5.4 链项里的「模块」），`ctx.own_entity_ids()` 直接得到自己的对象（E25 收紧了这一点：只能问自己，且步外返回 `None`）。回归 `an_update_hook_walks_exactly_the_entities_that_declare_it`：两个模块各认领一个 update，三个实体（只有 4 的位、只有 5 的位、两者都有），各步只看到自己的对象且升序（`[(4, [11, 13]), (5, [12, 13])]`）；`sim::sdk_tests::` 15 通过（E25 后 16）。
- **审计发现（2026-11-29，E24：安装探针不统一）**：`sync_bits` 对一部分模块答的是「字段在不在」而不是「装没装」——`disguise` 由 techno 构造无条件填 `Some(DisguiseRuntime::new(...))`（`src/sim/game_entity.rs:2006`），于是任何 techno 都「有」disguise 状态。这就是为什么 §2.5.5 的「位 0 行 1」只能按模块查（miner 侧表 + 10 个类型门），不能写成通用的「探针 ⊆ 声明」断言：试过在 `sync_module_bits` 加这条断言，42 个 `world_spawn` 测试立刻以 `entity 1 carries disguise state without its declaration bit (§2.5.5: bit 0, row 1 is forbidden)` 失败。结论：通用反向闸门要等每个模块的安装判据独立于容器字段（如 disguise 的 `CanDisguise=` 门已经这么算）才成立；今天的闸门仍是「位 ⊆ 本局表」+ miner 行方向。
- **落地（2026-11-29，E26：授予即记位）**：cloak 的运行期安装现在由 owner 一并记位。新增 `GameEntity::install_cloak(current_frame, fully_cloaked)` 与 `GameEntity::install_cloak_if_absent(current_frame)`：前者替换 `initialize_cloak_after_unlimbo` 里直接调 `CloakRuntime::install(&mut entity.cloak, …)` 的写法（5 条 Unlimbo 漏斗共用），后者替换 `techno_ai_cloak` 每帧的 `install_if_absent`；两者装好行后 `self.modules.insert(BuiltinModule::Cloak.index())`。这样「位 = 声明 ∪ 安装」有了第二条写路径——构造盖章看不见 Unlimbo 才出现的行，而 §2.5.5 禁止「位 0 行 1」。E19/E20 把 cloak 留在安装探针的理由不变：类型门仍写不出实体级授予（rank 武器 `Ability=Cloak`、拾箱 `StealthAbility`、Ares attached effect），只是今天这些授予都经过上面两个 owner，所以位不会缺。回归 `a_constructor_cloak_row_carries_its_module_bit`（`Cloakable=yes` 的 SUB 在 Unlimbo 后有行有位；MTNK 无行无位），已按「撤回修复即失败」验证（失败时 `ModuleBits { bits: 278560 }`）；`sim::world::world_spawn::` 59 passed、全量 core lib 9451 passed / 1 基线、`check -p vera20k --lib --bins` Finished。
- **落地（2026-11-29，E27：授予即记位推广到 invulnerability / ares_super / behind_anim）**：E24 记下的「盖章时机」缺口再收三处，写法与 E26 一致——装行的人一并记位。①`src/sim/superweapon/invulnerability.rs`：`apply_invulnerability`（:314，`pub fn apply_invulnerability(entity: &mut GameEntity, current_frame: u32, duration_frames: i32, kind: InvulnKind)`）末尾改调新 owner `GameEntity::install_invulnerability(&mut self, state: InvulnerabilityState)`（同文件 :337），后者写 `self.invulnerability = Some(state)` 后 `insert(BuiltinModule::Invulnerability.index())`；curtain 行一旦装上就随实体存活（timer 只表示是否仍受保护），所以位只增不清。②`src/sim/game_entity.rs`：`set_ares_super_weapon`（:860）与 `attach_ares_super_target`（:873）写 `self.ares_super_weapon = Some(origin)` 后各 `insert(AresSuper.index())`。③`src/sim/game_entity/behind_indicator.rs`：`retain_behind_anim`（:19）`insert(BehindAnim.index())`，`expire_behind_anim` 与 `take_behind_anim` 在行消失时 `remove` 该位——位与行同生同灭。回归 3 条：`a_curtain_records_the_invulnerability_module_bit`（MTNK 施加前无位、`apply_invulnerability` 后有位）、`hunter_seeker_tests.rs` 的分步断言（`set_ares_super_weapon` 前无位、后有位）、`the_behind_anim_keeps_its_module_bit_with_its_row`（retain 7 有位；expire 9 不动；expire 7 清位；retain 11 后 take 清位）。验证：`sim::superweapon::invulnerability::` 7 passed、`sim::game_entity::` 93 passed、`sim::world::world_spawn` 59 passed、`check -p vera20k --lib --bins` Finished、全量 core lib 9448 passed / 1 基线（唯一失败仍是 HEAD 既有的 `GameEntity is 1216 bytes` 尺寸测试）。仍存：`rocking` 在生产代码里从不置 `Some`（只有测试夹具写它），所以它的行今天不会出现在盖章之后；其余行（animation / low_bridge_tube / building_art / damage_fires）的安装时机仍是下一项。
- **落地（2026-11-29，E28：foot tube 记位）**：`low_bridge_tube_state` 的行也在盖章之后才出现——`src/sim/movement/tube_movement.rs` 的 `walk_tube_head` 在进入管道时写 `LowBridgeTubeMovementState::entered(tube_id, target)`（Enter walk/hover 臂与 Drive 的 track 臂），在 `unit_tube_exit` 与 `infantry_tube_exit` 清空（`tube_end` 只是返回出口分支的纯函数）。新增 owner `GameEntity::install_low_bridge_tube(&mut self, state: Option<LowBridgeTubeMovementState>)` 与 `retire_low_bridge_tube(&mut self)`（同文件 `impl GameEntity`）：写字段后经 `note_module` 加/清 `LowBridgeTube` 位。Drive 臂的借用顺序改为先 `store_track_progress`、后安装，`locomotor` 的可变借用在安装前结束（否则 E0499）。回归 `a_tube_entry_records_the_low_bridge_tube_module_bit`（`infantry_walking_into(0)` 进入前无位，`process_ground_locomotor_for_test` 走到入口后 `low_bridge_tube_state.is_some()` 且有位）；把 walk 安装点改回直写即失败（`the entry recorded the module bit`，`tube_movement.rs:1349`），`sim::movement::tube_movement` 10 passed；`a_large_map_tube_index_keeps_the_native_byte_at_entry` 另断言 Drive 臂入管时「有行就有位、越界哨兵则无位」（`:1616-1620`）。
- **落地（2026-11-30，E41：cloak 行搬进模块表）**：`GameEntity` 的 `cloak: Option<Box<CloakRuntime>>` 字段删除（`CloakProgress +0x224`、re-cloak `+0x240/+0x248`、Building 淡出 `+0x6ED`），换 `module_rows::ModuleRows::cloak: ModulePool<CloakRuntime>`（行就是运行态：state、depth、step_delta、step_timer、recloak_delay、building_stage）。owner 移到 `ObjectSubstrate`：`cloak(id)`（公开读：PIP、拾取/可见性、威胁扫描、建筑淡出、传感器）、`cloak_mut(id)`（`pub(crate)`，只写已有行；没有派生索引读该行，所以不记 touch）、`install_cloak(id, current_frame, fully_cloaked)`（Unlimbo 漏斗的 5 个入口：取现有行或 `CloakRuntime::new`，`fully_cloaked` 时 `establish_unlimbo_fully_cloaked`，再写行）、`install_cloak_if_absent(id, current_frame)`（`techno_ai_cloak` 每帧的授予）、`#[cfg(any(test, feature = "test-support"))] install_cloak_for_test`；私有 `note_cloak_row`。`ModuleRows::cloak(id)` 另给只持表的读者（`greatest_threat` 的候选事实）。`install_cloak_row`（`src/sim/module_rows.rs:1126`）是唯一「写行 + 写位」路径，两个 install 拆借用委托它；行活到实体死（`forget_module_rows` 清行，`renote_moved_module_bits` 按行补位），没有「拆 cloak」语义（`start_uncloaking` 只改行，不删行）。`hash_cloak` = `1u8` tag + state/depth/step_delta/step_timer/recloak_delay/building_stage，缺行时 `0u8`，与旧字段折叠逐字节一致。闸门（`src/sim/external_modules.rs`）查行：`entity {id} carries a cloak row but no cloak module bit (§2.5.5: bit 0, row 1 is forbidden)` 与 `cloak row for entity {id} outlives its entity`。读它的判据也参数化，不再把实体塞给静息/视觉判断：`rests(...)` 加 `cloak` 参（`src/sim/world/quiet_units.rs`）、`infantry_rests(...)` 同（`src/sim/world/idle_sleep.rs`）、`cloak_producer_ticks` 加第 4 参（`src/sim/world/techno_ai_cloak.rs`）、`BlockerFacts::of` 加 cloak 参（`src/sim/world/entry_facts.rs`）、`GameEntity::visual_character` 与 `building_cloak_stage` 加 cloak 参、`techno_target_facts` 加第 7 参（`src/sim/combat/combat_weapon.rs`）；威胁链显式带表：`ScanContext` 加 `module_rows`，`greatest_threat`（14 参）、`calculate_threat_score`（11 参）、`threat_score`、`greatest_threat_for_entity`、`calculate_ai_threat_score` 都透传。伤害夹具加 `FixtureInstall::Cloak`（`src/sim/combat/receiver_fixture.rs`）与跟踪变体 `commit_damage_events_tracking_cloak` / `resolve_attacker_fire_tracking_cloak`——`with_world` 的临时世界丢弃行表，行经夹具传入、状态经跟踪带回。拾取 `PickSource` 加 `cloak(id)`（裸 `EntityStore` 返回 `None`），`pick_admits_object` 与 `faded_out_unsensed` 收 cloak 参；app 的 `Answers::of`、`ObjectRecord` 的 cloak/建筑淡出、`flying_credits` 都改读 `at.sim.substrate().cloak`，测试用 `ObjectRecord::of_test_with_cloak`。回归 `a_cloak_row_carries_its_bit_and_leaves_with_its_entity`（撤回 `install_cloak_row` 的 `note_module` 即失败于 `module_rows_tests.rs:581`），`sim::module_rows::` 11 passed；全量 core lib 9461 passed / 0 failed、`app::` 2645 passed。
- **落地（2026-11-30，E40：slave manager 行搬进模块表）**：`GameEntity` 的 `slave_manager: Option<Box<SlaveManager>>` 字段删除（`TechnoClass+0x2D8`），换 `module_rows::ModuleRows::slave_manager: ModulePool<SlaveManager>`（行就是管理器：按行走序的从属节点、管理器自己的 AI 状态与 reload/regen 速率）。owner 移到 `ObjectSubstrate`：`slave_manager(id)`（公开读：采掘任务、per-cell、履带宿主、工厂寿命、卖出、快照引用、构造与命令记录）、`slave_manager_mut(id)`（`pub(crate)`，只写已有行；没有派生索引读该行，所以不记 touch）、`take_slave_manager(id)`（部署交接与释放：行与位一起交出）、`install_slave_manager(id, Option<_>)`（`None` 清行清位）、`#[cfg(any(test, feature = "test-support"))] install_slave_manager_for_test`；私有 `note_slave_manager_row`。`ModuleRows::slave_manager(id)` 另给只持表的读者（`SlaveDepositQuery`）。`install_slave_manager_row`（`src/sim/module_rows.rs:1034`）是唯一「写行 + 写位」路径，`install_slave_manager` 拆借用委托它；`Enslaves=` 类型由 `create_slave_manager`（构造函数 `0x006AF1A0`）安装，行随管理器交给接手的实体（部署精炼厂 / 取消部署的 Slave Miner），除交接与实体死之外没有「拆管理器」语义（`forget_module_rows` 清行，`renote_moved_module_bits` 按行补位）。`hash_slave_manager` = `b"slave-manager-v209"` + `manager.hash`，与旧字段折叠逐字节一致（无管理器不写字节）。闸门（`src/sim/external_modules.rs`）查行：`entity {id} carries a slave manager row but no slave module bit (§2.5.5: bit 0, row 1 is forbidden)` 与 `slave manager row for entity {id} outlives its entity`。读它的判据也参数化，不再把实体塞给静息判断：`rests(...)` 加 `enslaves: bool`（`src/sim/world/quiet_units.rs`）、`infantry_rests(...)` 同（`src/sim/world/idle_sleep.rs`）；`SlaveDepositQuery` 加 `slave_managers: Option<&ModuleRows>`，`select_step_head_at` 与 `prepare_step_head` 加 `slave_managers` 参（生产传本局表，test-support 适配器传 `None`）。伤害夹具加 `FixtureInstall::Slave`（`src/sim/combat/receiver_fixture.rs`），`combat_tests` 新增 `commit_hits_with_installs`，`retaliation_tests` 的 spawn/slave 用例改由夹具安装；app 的工厂存档测试经 `install_slave_manager_for_test` 改行。回归 `a_slave_manager_row_carries_its_bit_and_leaves_with_its_entity`（撤回 `install_slave_manager_row` 的 `note_module` 即失败于 `module_rows_tests.rs:524`），`sim::module_rows::` 10 passed；全量 core lib 9460 passed / 0 failed。
- **落地（2026-11-30，E39：capture 行进模块表）**：`GameEntity` 的 `capture_manager: Option<Box<CaptureManagerState>>` 字段删除（`TechnoClass+0x2BC`），换 `module_rows::ModuleRows::capture_manager: ModulePool<CaptureManagerState>`（行就是管理器：控制链、俘获槽与 Mastermind 过载计时器）。owner 移到 `ObjectSubstrate`：`capture_manager(id)`（公开读：PIP、控制连线、伤害与投降门）、`capture_manager_mut(id)`（`pub(crate)`，只写已有行；写入前先 `entities.note_row_touch(id)`，否则 pointer-expiry 监听器索引读到陈旧俘获列表）、`install_capture_manager(id, Option<_>)`（`None` 清行清位，构造期 `Init_Managers` 描述符决定装不装）、`#[cfg(any(test, feature = "test-support"))] install_capture_manager_for_test`；私有 `note_capture_manager_row`。`install_capture_manager_row`（`src/sim/module_rows.rs:929`）是唯一「写行 + 写位」路径，`install_capture_manager` 拆借用委托它；`init_capture_manager`（`src/sim/capture_manager.rs:607`）只在 `GetWeapon(0)` 的 warhead 带 mind_control 时给出 `Some`。行活到实体死（`forget_module_rows` 清行，`renote_moved_module_bits` 按行补位），没有「拆管理器」语义。`hash_capture_manager`（`src/sim/module_rows.rs:947`）= `3u8` tag + `manager.hash`，与旧字段折叠逐字节一致（无管理器不写字节，无超控的世界哈希不变）。闸门（`src/sim/external_modules.rs`）查行：`entity {id} carries a capture row but no capture module bit (§2.5.5: bit 0, row 1 is forbidden)` 与 `capture row for entity {id} outlives its entity`。读它的谓词也参数化，不再把实体塞给静息/过期判断：`rests(...)` 加 `captured: bool`（`src/sim/world/quiet_units.rs`）、`infantry_rests(...)` 同（`src/sim/world/idle_sleep.rs`）、`techno_pip_fill_level` 加第 4 参 `capture: Option<&CaptureManagerState>`（`src/sim/game_entity/pip_fill.rs`）；过期监听器索引改带 `module_rows: &ModuleRows`（`ListenerStores`，`src/sim/world/expiry_listeners.rs`），`entity_expiry_holds` 与 `entity_expiry_listener_acts` 收 capture 参数。伤害夹具的末参从 `curtains: &[(u64, InvulnerabilityState)]` 改为 `installs: &[FixtureInstall]`（`src/sim/combat/receiver_fixture.rs`，`crate::sim::combat::FixtureInstall::{Curtain, Capture}`），9 个传 `&[]` 的调用点零改动，`combat_aoe` 的 `ReceiverCommit` 改 `installs`。本轮还修掉两处由搬家暴露的错误：`unit_can_enter_radio` 查的是乘客不是运输车（`0x00737616`），以及行写入必须记 touch（`TouchLogs::note_row` / `EntityStore::note_row_touch`）——否则过期监听器索引与被控者释放不同步。回归 `a_capture_row_carries_its_bit_and_leaves_with_its_entity`（撤回 `install_capture_manager_row` 的 `note_module` 即失败于 `module_rows_tests.rs:474`），`sim::module_rows::` 9 passed；全量 core lib 9459 passed / 0 failed。
- **落地（2026-11-30，E38：bomb 行搬进模块表）**：`GameEntity` 的 `bomb: Option<Box<Bomb>>` 字段删除（`ObjectClass+0x38`），换 `module_rows::ModuleRows::bomb: ModulePool<Bomb>`（行就是炸弹本身）。owner 移到 `ObjectSubstrate`：`bomb(id)`（公开读：引信、爆炸、拆除、AI 拒绝）、`bomb_ids()`（`pub(crate)`，槽位序）、`bomb_mut(id)`（只写已存在的行：seen_by 掩码）、`install_bomb(id, Option<Bomb>)`（`None` 清行清位——安放失败与拆弹都经这里）、`take_bomb(id) -> Option<Bomb>`（起爆取出，行与位一起消失）、`#[cfg(any(test, feature = "test-support"))] install_bomb_for_test(id, Option<Bomb>)`，以及私有 `note_bomb_row`。行与位由同一个函数写下：`module_rows::install_bomb_row(rows, entity, bomb)`（`note_module(Bomb, bomb.is_some())` 后 Some→insert / None→remove），`install_bomb` 拆借用后委托它，因此默认构建也有生产使用者。`forget_module_rows` 清行（行不活过实体），`renote_moved_module_bits` 读档重盖章后补位。哈希口径不变：`module_rows::hash_bomb(row)` 有行时 `0x38_u32` 标签 + `Bomb::hash`（planter / house / 时钟 / 坐标 / seen_by / weapon / death_bomb），缺行时调用方传 `None`，与旧字段折叠逐字节一致（`src/sim/world/world_hash/entity.rs`）。生产读写全部改走行：`src/sim/bomb.rs` 的 `carried_bombs`（**cache 是编号序、池是槽位序，故 `ids.sort_unstable()` 后再遍历**）、引信 / 爆炸 / 坐标 / 图像 / 可拆 / seen_by 读点、`bomb_list_update` 的写、安放（`BombListClass::Attach @ 0x00438E70`）与拆除 / 起爆；`combat/fire_error_world.rs` 的目标事实（`TargetFacts.bomb`）先 `let carries_bomb = self.world.substrate.bomb(id).is_some();` 再组结构；`snapshot/object_references.rs` 的 planter 引用、`world/idle_sleep.rs` 与 `world/quiet_units.rs` 的静息判据（`infantry_rests` 第 5 参 `bomb: bool`、`rests` 第 12 参 `bomb: bool`，调用点先取行）、`world/world_commands/admission.rs` 的 DETONATE 主语（载体不在或无行时落回房主）、`world/world_commands/records.rs` 的 `house`。app 侧：`input/context_order/infantry.rs` 的 `ivan_bomb_refused(target_obj: Option<&ObjectType>, bombed: bool)`（去掉实体首参，`cursor.rs` 三处与 `allied_object_action_tests.rs` 跟着改）、`input/cursor.rs` / `smart_command.rs` 的炸弹门、`presentation/ui_overlays.rs` 的 `HudBomb`。测试：`Bomb` 没有 `Default`，新增 `#[cfg(any(test, feature = "test-support"))] Bomb::for_test(start_frame, end_frame)`（planter None、house 默认、无 sound / weapon、seen_by 0、death_bomb false）。探针 `BuiltinModule::Bomb` 改读位，`debug_check_module_rows` 增「有 bomb 行 ⇒ 实体在且位 1」与「bomb 行不活过实体」两条（消息 `entity {id} carries a bomb row but no bomb module bit (§2.5.5: bit 0, row 1 is forbidden)`）。回归 `a_bomb_row_carries_its_bit_and_leaves_with_its_entity`（`sim::module_rows::tests`：未炸弹无行无位 → `install_bomb(14, …)` 后行 + 位同在、闸门通过 → `take_bomb` 后两者都没 → 再 install、`entities.remove` + `forget_module_rows` 行消失）；把 `install_bomb_row` 里的 `note_module` 注掉即失败（`module_rows_tests.rs:418`）。验证：`sim::module_rows::` 8、`sim::bomb` 25（3 ignored）全过；`check -p vera20k-core --lib --tests` 与 `check -p vera20k --lib --tests` 零错误，`test -p vera20k --lib app::` 2645（154 ignored）全过；全量 core lib **9458 passed / 0 failed / 255 ignored**。
- **落地（2026-11-29，E37：invulnerability 行搬进模块表）**：`GameEntity` 的 `invulnerability: Option<InvulnerabilityState>` 字段删除，换 `module_rows::ModuleRows::invulnerability: ModulePool<InvulnerabilityState>`（行就是状态本身）。owner 移到 `ObjectSubstrate`：`invulnerability(id)`（公开读：伤害门、呈现 tint、`digital_display`）、`invulnerability_mut(id)`（只步进已有行的 tint 计时器）、`install_invulnerability(id, state)`（构造期盖章之后超武才落地，所以安装器必须一并记 `Invulnerability` 位；行一旦装上就活到实体死——计时器只说明它是否仍保护，位因此只增不清，**没有卸载语义**；实体不存在返回）、`invulnerability_or_insert(id)`（懒物化，Phobos 的 `ares_write_curtain_timer` 给从未被罩的对象写计时器，首写即安装）、`#[cfg(any(test, feature = "test-support"))] install_invulnerability_for_test(id, Option<state>)`（`None` 删行 + 清位，供 app 夹具）。行与位由同一个函数写下：`module_rows::install_invulnerability_row(rows, entity, state)`；`install_invulnerability` 拆借用后委托它，因此它在默认构建也有生产使用者（否则只有 `#[cfg(feature = "phobos")]` 的 `world_spawn` 两条搬迁路径用它，会报 dead_code）。`forget_module_rows` 清行（行不活过实体），`renote_moved_module_bits` 读档重盖章后补位。哈希口径不变：`module_rows::hash_invulnerability(row)` = 有行 `1u8` + `InvulnerabilityState::hash_state`（timer / kind / stage / tint timer 序），无行 `0u8`，缺行时调用方传 `None`，与旧 `Option` 字段逐字节一致（`src/sim/world/world_hash/entity.rs:746`）。生产读写全部改走行：伤害门 `combat/receiver_call.rs` 的 `resolve_receive_damage(_with_input)` / `event_arms_ic_isolation` / `near_center_ic_isolation_armed` / `area_near_center_ic_isolation_armed`（第二参由 `&EntityStore` 改 `&ObjectSubstrate`）与 `world_receiver.rs`（`area_isolation_dispatches`、两处 receiver_outcome）、`combat/shield.rs`、`superweapon/iron_curtain.rs` 与 `force_shield.rs`（先取 id 再 `techno_iron_curtain(&mut sim.substrate, id, object, …)`）、`superweapon/ares_warhead_effects.rs`（`ares_curtain_time_left` 读行，`ares_write_curtain_timer` 走 `invulnerability_or_insert`）、`world/world_spawn.rs`（`curtain_to_carry` 读行，搬运用 `install_invulnerability_row`）、`game_entity/attach_effect.rs` 的 `on_construct`（`ctx.module_rows.invulnerability.get(...)`）与 `attach_effect/combat.rs`、`entity_store::capture_building_tint_sample`（新增 `invulnerability: Option<&InvulnerabilityState>` 参数）与 `building_art.rs`（先 `let invulnerability = self.invulnerability(id).copied();` 再传 `as_ref()`，避开 `&mut self.entities` 借用）、`teleport_chrono.rs` 4 处、`crush/bump_crush.rs`（`from_entity(entity, frame, curtain)` / `crushes(victim_id, substrate, …)`）与 `per_cell.rs` / `unit_damage_response.rs` / `foot_approach.rs`、`world/quiet_units.rs` 的 `rests`（第 11 参 `curtain`）、`entry_facts::BlockerFacts::of`（第 4 参，转给 `CrushTarget::from_entity`）、`digital_display.rs`，以及 app 侧 `presentation/frame.rs` 的 `ObjectRecord.invulnerability` 与 `input/smart_command.rs` 的 C4 目标门。测试夹具一处坑：`combat/receiver_fixture::commit_damage_events` 现在是 **17 参**，末参 `curtains: &[(u64, InvulnerabilityState)]`——`with_world` 里 `world.substrate.entities = std::mem::take(entities)` 会把测试的 `EntityStore` 搬进新 `Simulation`，行必须在 world 内安装；`combat_aoe/tests.rs` 的 test-local `ReceiverCommit` 因此新增 `curtains` 字段，`gsi_04_07` 改用它而不是给实体写字段。app 测试构造器新增 `ObjectRecord::of_test_with_invulnerability(entity, curtain)`（私有 `of_test_world` 在 insert 实体后先 `install_rocking_for_test` 再 `install_invulnerability_for_test`，然后让 frame 自己算 record），`curtain_tint_tests` 的 `curtained` / `shielded` 改为返回 `(GameEntity, InvulnerabilityState)`。探针 `BuiltinModule::Invulnerability` 改读位，`debug_check_module_rows` 增「有 curtain 行 ⇒ 实体在且位 1」与「curtain 行不活过实体」两条（消息 `entity {id} carries a curtain row but no invulnerability module bit (§2.5.5: bit 0, row 1 is forbidden)`）。回归 `a_curtain_row_carries_its_bit_and_leaves_with_its_entity`（`sim::module_rows::tests`：未罩无行无位 → `install_invulnerability(13, …)` 后行 + 位同在、闸门通过 → `entities.remove` + `forget_module_rows` 行消失）；把 `install_invulnerability_row` 里的 `note_module` 注掉即失败（`module_rows_tests.rs:377`）。验证：`sim::module_rows::` 7、`app::presentation` 418（105 ignored）、`app::input` 704（26 ignored）、`render::radar` 149（6 ignored，`RUST_MIN_STACK=33554432`）全过；`check -p vera20k --lib --tests` 零错误；全量 core lib **9457 passed / 0 failed / 255 ignored**。
- **落地（2026-11-29，E36：rocking 行搬进模块表）**：`GameEntity` 的 `rocking: Option<crate::sim::rocking::RockingState>` 字段删除，换 `module_rows::ModuleRows::rocking: ModulePool<RockingState>`（行就是状态本身，不另造结构）。owner 移到 `ObjectSubstrate`：`rocking(id)`（公开读，presentation 用）、`install_rocking(id, Option<state>)`（`None` 清行清位）、`rocking_or_insert(id)`（**懒物化**：首个生产者的写就是安装——行不在时先 `note_rocking_row(id, true)` 再 `insert(RockingState::default())`，与 E34 damage_fires 同式；实体不存在返回 `None`）、`rocking_mut(id)`、`update_rocking(id, rules_obj, coeff, frame) -> bool`（`RockingUpdate70B570` 一访的宿主：调用方不再持状态副本，true 请求宿主释放实体借用后应用 C4 伤害）、`#[cfg(any(test, feature = "test-support"))] install_rocking_for_test`（crate 边界：安装器留在 sim 内）。`forget_module_rows` 清行（行不活过实体），`renote_moved_module_bits` 读档重盖章后补位。哈希口径不变：`module_rows::hash_rocking(row)` = 0/1 tag + `native_bits()`，缺行时调用方传 `None`，与旧 `Option` 字段逐字节一致。生产读写全部改走行：`src/sim/combat/area_rocker.rs`（5 处读改 `world.substrate.rocking(X)`）、`parasite.rs` / `parasite_grapple.rs`（清零改 `rocking_mut`）、`crash.rs` / `ion_blast.rs`、`movement/track_host.rs` / `mech.rs` / `per_cell.rs` 的读写、`rocking/rocking_system.rs` 的更新改经 `update_rocking`（`drone_rocking_tests` 同式：`assert!(!sim.substrate.update_rocking(id, rules_obj, coeff, frame))`——持副本调用 update 只改副本不写回，`track_host_tests.rs:3290` 当场失败，这是本条踩过的坑）。app 侧：`RenderPose::read(entity, recoil, rocking: Option<RockingState>, frame)` 第 3 参由 `frame.rs` 从 `substrate().rocking(id)` 取（`ObjectRecord.rocking` 与 `hover_draw_slope` 同帧取行）；战术捕获的 `rocking_angles_fixed_bits` 读行。测试构造器 `ObjectRecord::of_test_in_with_rocking(entity, terrain, rocking)`：**先把行装进世界再让 `PresentationFrame` 自己算 record**（私有 `of_test_world` 在 insert 实体后 `install_rocking_for_test` 再取 record）——事后在 `of_test`（terrain=None）产物上盖章 pose.angles 会让 `hover_draw_slope`（cells=None 时恒 0）与格子坡度脱节，`hover_draw_tests.rs:221` 断言 Stable(RAMP) 当场失败；`of_test_with_rocking` 保留为 terrain None 薄封装。读档：`restore_after_snapshot_load` 在 `sync_miner_store` 之后调 `renote_moved_module_bits()`——只走 load+restore 不装装配的测试（`crash_tests`）里 `GameEntity::modules` 是 serde skip，行随 `module_rows` 恢复但位为 0，由 renote 补名（否则闸门报 `entity 1 carries a rocking row but no rocking module bit`）。回归 `a_rocking_row_carries_its_bit_and_leaves_with_its_entity`（`sim::module_rows::tests`：未 rocking 无行无位 → `rocking_or_insert` 后行+位同在、`set_angle_sideways(0.25)` 生效、闸门通过 → `entities.remove` + `forget_module_rows` 行消失）；把 `rocking_or_insert` 里的 `note_rocking_row` 注掉即失败（`module_rows_tests.rs:331`，5 passed / 1 failed）。验证：`sim::module_rows::` 6、`sim::rocking::` 7、`sim::movement::` 570（38 ignored）、`sim::world::` 1740（71 ignored）、`sim::combat::` 688（15 ignored）、`sim::world::world_hash::` 54、`app::presentation` 418（105 ignored）、`app::input` 704（26 ignored）、`render::radar` 149（6 ignored，`RUST_MIN_STACK=33554432`，既有栈边界附注见 E35 条）全过；`check -p vera20k --lib --bins` Finished；全量 core lib **9456 passed / 0 failed / 255 ignored**。
- **落地（2026-11-29，E35：foot tube 行搬进模块表）**：`GameEntity` 的 `low_bridge_tube_state: Option<LowBridgeTubeMovementState>` 字段与 `active_tube` / `install_low_bridge_tube` / `retire_low_bridge_tube` 三个方法删除，换 `module_rows::ModuleRows::low_bridge_tube: ModulePool<LowBridgeTubeMovementState>`（行就是状态本身，不另造结构）。owner 移到 `ObjectSubstrate`：`low_bridge_tube(id)`、`active_tube(id)`（保留符号门 `tube_id().0 <= i8::MAX as u16`——Unit AI `7363A4` / Infantry AI `51BAB8` 要求非负有符号字节，`GetDestinationCoords 4DBDF7` / `ShouldBeOnBridge 4DDC40` 同门）、`install_low_bridge_tube(id, Option<state>)`（`None` 是 `entered` 的越界臂：无行，位也清）、`retire_low_bridge_tube(id)`，以及给 app 测试留的 `#[cfg(any(test, feature = "test-support"))] install_low_bridge_tube_for_test(id, Option<state>)`（crate 边界：安装器留在 sim 内）。行与位仍由**同一个**函数写下：`module_rows::install_low_bridge_tube_row(rows, entity, state)`；`forget_module_rows` 清行（行不活过实体），`renote_moved_module_bits` 读档重盖章后补位。哈希口径不变：`module_rows::hash_low_bridge_tube(state)` 就是 `state.hash(hasher)`，缺行时调用方传 `None`，与旧 `Option` 字段逐字节一致。生产读写全部改走行：安装/清除在 `src/sim/movement/tube_movement.rs` 的 walk/hover 与 Drive track 臂、`unit_tube_exit` / `infantry_tube_exit`（`tick_active_tube_object` 改收 `&mut ModuleRows`，以行读、以行写）；读点有 `deploy`（`CanDeploySlashUnload` 的管中拒绝）、`miner/ore_scan`、`movement/hover_process`、`radio/receive`（`UnitWantRide` 只看字段在不在，故用 `low_bridge_tube`、不带符号门）、`move_cell_input`、`lifecycle/reveal`、`techno_ai` / `techno_ai/foot_patrol` / `techno_ai/scan_batch`、`team_script_vm/follow_friendlies`、`trigger_runtime/dispatch`、`command_schedule`、`particles/smoke`、`world/object_turn`、`world/sim_frame_upkeep`、`world/idle_sleep`、`world/quiet_units`，app 侧 `presentation/frame`（`in_tube`）与 `render/radar/visibility`。只拿 `&GameEntity` 的纯函数改为**显式传参**，不把 store 递进去：`navigation_coordinate(..., tube)`、`core_search_cells(..., tube)`、`object_navigation_coordinate(..., tube)`、`entity_navigation_cell_identity(..., tube)`、`heads_for_own_cell(..., tube)`、`defer_path_search`（第四参由 `&EntityStore` 改 `&ObjectSubstrate`，内部取行与实体）、`PathfindingContext::tube` 字段；布尔判据同样参数化：`tube_active(entity, in_tube)`、`wake_anchor_for(..., in_tube, ...)`、`infantry_rests(..., in_tube)`、`rests(..., in_tube)`、`enemy_sensed_prefilter(entity, in_tube)`。探针 `BuiltinModule::LowBridgeTube` 改读位，`debug_check_module_rows` 增「有 foot tube 行 ⇒ 实体在且位 1」。原生夹具一处坑：`bridge_layer_oracle_tests::candidate` 建不出行（拿不到 substrate），新增 `install_candidate_tube(sim, id, input)` 供 `base_defense_response_tests` 与 `miner/ore_scan` 在插入实体后调用；不补这一句三个 oracle 测试当场失败（`base_defense_response_tests.rs:799`、`bridge_layer_oracle_tests.rs:235`、`ore_scan.rs:477` 的 `unwrap`）。回归 `a_low_bridge_tube_row_carries_its_bit_and_leaves_with_its_entity`（`sim::module_rows::tests`：未进管无行无位 → install 后行 + `active_tube` + 位同在、闸门通过 → retire 后两者都没 → 再 install 后 `entities.remove` + `forget_module_rows` 行消失）；把 `install_low_bridge_tube_row` 里的 `note_module` 注掉即失败（`module_rows_tests.rs:270`，4 passed / 1 failed）。验证：`sim::module_rows::` 5、`sim::movement::` 570（38 ignored）、`sim::world::` 1740（71 ignored）、`sim::particles::` 96、`sim::world::world_hash::` 54、`sim::combat::base_defense_response::` 20、`app::presentation` 418（105 ignored）、`app::input` 704（26 ignored）、`render::radar` 149（6 ignored）全过；`check -p vera20k --lib --bins` Finished；全量 core lib **9455 passed / 0 failed / 255 ignored**。附注：`render::radar::current_cell::tests::gsi_04_01_snapshot_high_collapse_uses_cellclass_overlay_after_structural_flag_clear` 在默认测试线程栈（1 MiB）上会栈溢出，`RUST_MIN_STACK=33554432` 下通过——这是既有递归深度与测试线程栈的环境边界，与本条改动无关（该测试不碰 foot tube）。
- **落地（2026-11-29，E34：damage_fires 行搬进模块表）**：`GameEntity` 的 `damage_fires: Sparse<DamageFires>` 字段删除，换 `module_rows::ModuleRows::damage_fires: ModulePool<DamageFires>`（`BuildingClass+0x5E8`，槽表 `+0x5C8..+0x5E4`）。安装是**懒的**：首次受损才建行（`ObjectSubstrate::damage_fires_or_insert`，实体不存在返回 `None`；建行与 `note_module(DamageFires, true)` 在同一次调用里），只读视图 `damage_fires(id)`、写视图 `damage_fires_mut(id)` 与私有 `note_damage_fires_row`；`#[cfg(any(test, feature = "test-support"))] damage_fires_state(id)` 给夹具当值语义读。`forget_module_rows` 清行（行不活过实体），`renote_moved_module_bits` 读档重盖章后补位。哈希口径不变：`module_rows::hash_damage_fires(row)` 先 `is_active` 再 `anim_ids`，缺行等同字段默认，所以世界哈希字节序与搬家前一致。生产读写全部改走行：`src/sim/anim_class/damage_fire.rs` 六处（`prior_state` 改读行、槽读/槽写/active 写、`clear_building_damage_fire_slots`）、`anim_class/lifecycle.rs` 的 `clear_damage_fire_anim_reference` 直接持 `module_rows.damage_fires.get_mut(owner)`、`building_art.rs` 的槽索引重建改为遍历 `damage_fires.ids()`、`world/idle_sleep.rs` 的 `building_sleep` 读行、`snapshot/object_references.rs` 的槽链先取值再 `.chain`。探针 `BuiltinModule::DamageFires` 改读位，`debug_check_module_rows` 增「有 damage_fires 行 ⇒ 实体在且位 1」检查（消息含 `bit 0, row 1 is forbidden`）。回归 `a_damage_fire_row_carries_its_bit_and_leaves_with_its_entity`（`sim::module_rows::tests`：未受损无行无位 → `damage_fires_or_insert` 后行位同在、闸门通过 → `entities.remove` + `forget_module_rows` 后行消失）；把 `damage_fires_or_insert` 里的 `note_damage_fires_row` 注掉即失败（`modules.contains(index)` 断言，`module_rows_tests.rs:224`）。验证：`sim::module_rows::` 4 passed、`sim::anim_class::` 101 passed、`sim::world::world_hash::` 54 passed、`check -p vera20k --lib --bins` Finished、全量 core lib **9454 passed / 0 failed / 255 ignored**。
- **落地（2026-11-29，E33：更新顺序冻结）**：`plan_update_order` 的 builtin 段改为**显式按 `ModuleIndex` 编号排序**（不再依赖目录的迭代顺序），建链前 `debug_assert` builtin 段编号连续 `0..BUILTIN_MODULE_COUNT`；外部包仍只按 `Update.After=` 插到锚点阶段之后。契约写进函数 doc：链序一旦改变，replay 走的链与联机 rules digest 都变，所以改序是版本号动作、不是普通编辑。既有 `the_builtin_stage_vocabulary_is_frozen`（E21）管阶段**名**，本条管阶段**序**。回归 `the_builtin_stage_order_is_frozen_to_the_module_numbering`：把链读作 builtin 子序列，默认装配与两条带锚点声明都必须恒为 `0..19`；并断言链长 = builtin + 2、`shield` 紧跟 `miner`，即包是**插在**阶段之间、不是追加在末尾。起草时第一版断言「链的前 19 项是 `0..19`」当场失败（实测默认链为 `0,21,1,2,3,4,5,20,6..`），这正是「包插在锚点后」的证据，测试遂改为按 builtin 过滤取子序列。反向验证：把排序换成 `Reverse` 后，建链处的 `debug_assert`（`src/sim/module_assembly.rs:272`，消息 `builtin stages are numbered 0..BUILTIN_MODULE_COUNT, not ..`）触发、pin 同时失败；恢复后 `sim::module_assembly::` **14 passed**。
- **落地（2026-11-29，E32：voxel_recoil 行搬进模块表）**：`GameEntity` 的 `voxel_recoil: Option<Box<voxel_recoil::VoxelRecoil>>` 字段与 `game_entity/voxel_recoil.rs`（连同其测试）删除，搬进 `module_rows` 的 `ModulePool<VoxelRecoil>`：`Recoil` 私有（control/step/travel/state/left，逐行照抄 `RecoilData70ECE0` / `70ED10`），`VoxelRecoil { parts: [Recoil; 2] }` 提供 `new` / `fire` / `update` / `moves` / `pose`。行与位由**同一个**安装函数写下：`module_rows::install_voxel_recoil_row(rows, entity, config)`（`InitManagers6F4277..6F42E3`：`TurretRecoil=` 关的类型既无行也无位），store 侧的 `ObjectSubstrate::install_voxel_recoil(id, config)` 与构造期的 `InstallCtx::install_voxel_recoil(config)` 都调它，所以构造安装与运行期授予只有一条写路径（E29 的两个写入口不变：`sync_module_bits` 盖章，安装器 `note_module` 记位）。`InstallCtx` 因此新增 `module_rows` 字段，`install_techno_components` 增同名参数（5 个调用点）。读写调用点：`construction_phases::gunner_and_recoil`、`src/sim/combat/world_fire.rs`（先取 `has_turret`，再 `substrate.fire_voxel_recoil`）、`src/sim/world/techno_ai/common_body.rs`（`voxel_recoil_moves` 后才 `update_voxel_recoil`，Techno6FA4D1）、`techno_ai/building_missile.rs`、`quiet_units::rests` 新增 `recoil_moves` 参数；释放漏斗 `finalize_and_remove_common` 调 `forget_module_rows`，行不活过实体。app 侧改为读行：`RenderPose::read(entity, recoil, frame)` 的 `recoil` 参数由 `Capture` 传 `substrate().voxel_recoil_pose(...)`，诊断记录与延迟日志同改。探针改读位、闸门 `debug_check_module_rows` 增 recoil 行检查、`renote_moved_module_bits` 补 recoil 位（读档重建 bit）。回归 3 条（`sim::module_rows::tests`）：两条原生 `tools/voxel_oracle/recoil.json` 的历史/门断言（照抄原测试，含「禁用类型不装行」）与 `a_recoil_row_carries_its_bit_and_leaves_with_its_entity`（install 后行+位同在、`fire`/`update` 不 panic、禁用类型无行无位、闸门通过、`entities.remove` + `forget_module_rows` 后行消失）；把 `note_module` 注掉即失败（位断言）。验证：`sim::module_rows::` 3 passed、`sim::combat::fireat_launch` 7、`sim::world::world_hash` 54、`sim::world::techno_ai` 245（14 ignored）、`sim::anim_class` 101、`sim::world::world_spawn` 59、`app::diagnostics::tactical_capture` 64、`app::diagnostics::shell_capture` 77、`app::presentation` 418、`app::input` 704 全过；`check -p vera20k --lib --bins` Finished；全量 core lib **9452 passed / 0 failed / 255 ignored**。
- **落地（2026-11-29，E30：behind-anim 行搬进模块表）**：`GameEntity` 的 `behind_anim: Option<AnimId>` 字段与 `game_entity/behind_indicator.rs` 删除，改由新文件 `src/sim/module_rows.rs` 的 `ModuleRows { behind_anim: ModulePool<AnimId> }` 承载（`ObjectSubstrate::module_rows`，`#[serde(default)]`）。读/写只剩 substrate 的 owner：`behind_anim(id)`、`install_behind_anim(id, anim)`、`expire_behind_anim(id, anim)`（只有相等才清）、`take_behind_anim(id)`；每次安装/清除都经 `note_module` 记/清 `BehindAnim` 位，行与位同生同灭。`ModulePool` 手写 serde（写 id 序的 `(id, &T)`，不写槽/代数/空闲表；读档逐条 `insert`），所以池的槽位顺序不再是存档权威。调用点：`src/sim/world/techno_ai/common_body.rs::behind_indicator_step`、`src/sim/world/lifecycle/uninit.rs`、`src/sim/anim_class/lifecycle.rs` 的 `detach_anim_from_owner` 与 `anim_pointer_expired`；`idle_sleep` 与 `quiet_units` 把「有没有 behind anim」作为参数传进休眠判据。状态哈希改由 `hash_behind_anim(row)` 在实体字段处折叠。闸门 `debug_check_module_rows` 增 `module_rows` 参数并查「behind_anim 行→实体存在→位 1」。回归 `a_behind_anim_row_and_its_bit_move_together`（install 后行与位同在、另一 anim 的 expire 不清、相等 expire 清行清位；把 `note_behind_anim_row` 改空即失败于 `sim/substrate` 的位断言），`sim::world::techno_ai::` 221 passed、`sim::anim_class::` 101 passed、`sim::world::world_hash::` 54 passed。
- **落地（2026-11-29，E31：Ares 附着超武行搬进模块表）**：Ares 的 `TechnoExt::SuperWeapon`（+0xA0）与 `SuperTarget`（+0xA4，`SW_EMPulse::Activate` 10071245..1007126C）是一个安装，合并成 `module_rows::AresSuperRow { origin: Option<AttachedSuper>, target: Option<(u16, u16)> }`，一行的行池 `ModuleRows::ares_super`。`GameEntity` 的两个字段与四个访问器/写方法删除；owner 移到 substrate：`ares_super(id)`、`ares_super_weapon(id)`、`ares_super_target(id)`、`set_ares_super_weapon(id, origin)`（保留已有 target）、`attach_ares_super_target(id, origin, target)`，两处都记 `AresSuper` 位。调用点：`src/sim/superweapon/hunter_seeker.rs`（发射后 set）、`src/sim/hunter_seeker.rs`（取 origin）、`src/sim/superweapon/emp_pulse.rs`（attach target 后再设 `firing_super_weapon`）、`src/sim/world/techno_ai/building_missile.rs`（先读 row 再 `get_mut`，避开借用冲突）。`validate_ares_compatibility(&self, ares, attached_super)` 的第二个参数由 `simulation_restore` 从 row 读出；哈希走 `hash_ares_super(row)`；探针改读位、`debug_check_module_rows` 增 `ares_super` 行检查。**读档缺口**：位不进存档，`restamp_module_bits` 只按类型声明重算，会把已搬走的行留成「位 0 行 1」；新增 `ObjectSubstrate::renote_moved_module_bits()`（收 row id 再逐行 `note_*_row(id, true)`）并由 `restamp_module_bits` 在逐实体盖章后调用，E30 的 `behind_anim` 也一并修好。回归：`hunter_seeker_launch_uses_side_and_global_fallbacks_and_normal_lifecycle` 增「发射后有 `AresSuper` 位」「存档→读档→`install_module_assembly` 后位随 row 回来」「`debug_check_module_rows` 通过」三段（把 `renote_moved_module_bits` 注掉即失败于「the load rebuilds the bit from the row it restored」，`hunter_seeker_tests.rs:176`），`a_behind_anim_row_and_its_bit_move_together` 增「声明式盖章清位后 `renote` 让行重新报位」。验证：`sim::superweapon::hunter_seeker_tests::` 5、`sim::superweapon::emp_pulse_tests::` 7、`sim::world::techno_ai::` 221（14 ignored）、`sim::game_entity::` 93、`sim::world::world_hash::` 54、`sim::snapshot::` 113、`sim::world::world_spawn` 59、`sim::world::lifecycle` 179、`sim::game_entity::external_modules::` 19 全过；`check -p vera20k --lib --bins` Finished；全量 core lib **9451 passed / 0 failed / 255 ignored**——`GameEntity` 删掉这两个字段后掉到 1208 字节上限之下，HEAD 既有的尺寸基线（`object_turn_lookup_tests.rs:95`）随之通过。
- **审计修正（2026-11-29，E29，按终审报告）**：①位的写入收成两个入口：stamp 的 `sync_module_bits` 与新增的 `GameEntity::note_module(&mut self, module: BuiltinModule, installed: bool)`，cloak / AresSuper / BehindAnim / Invulnerability / LowBridgeTube 的安装器不再直接 `self.modules.insert/remove`；Phobos 的幕布拷贝（`world_spawn.rs` 的两个 `curtain_to_carry` 调用点）也改经 `install_invulnerability`。②`EntityStore::begin_release` 从 `bool` 改为 `enum ReleaseStart { Started, AlreadyReleasing, Absent }`：只有 `Started` 才跑 release 钩子，重入 `finalize_and_remove_common` 不再重跑（回归停在 `ReleaseStart` 契约层：`entity_store_release_tests.rs` 的多条断言；端到端「第二次 finalize 不增钩子计数」缺可注入的 release 表，记为残留）。③`ids_with_module` 只吐 `SlotState::Alive` 的槽，正在释放的行不再进模块行走。④`multiplayer_rules_digest` 的 `module chain` 段写小写 entry 名与锚点（`to_ascii_lowercase`）：只差大小写的两套规则玩同一条链，不再产生不同 digest 的假拒绝（rules parts 仍保留原大小写，digest 折叠，所以拒绝路径一致）。⑤`EntityStore::remove` 由 `pub` 收窄为 `pub(crate)`（E18 的可见性），app 侧四处测试改走新的 `remove_for_test`（`#[cfg(any(test, feature = "test-support"))]`）：`src/render/sprite_atlas_tests.rs:4002`、`src/app/diagnostics/tactical_capture/placement.rs:368`、`src/app/loading/init.rs:745`、`src/app/presentation/instances/foot_depth_tests.rs:26`。⑥文档真值：disguise 构造行 `src/sim/game_entity.rs:2006`（原写 1977、后又误写 1961）、`retain_behind_anim` `:19`、`miner_system.rs:201` / `:670`、`ModuleAssembly` 含 `update_order`、ApiSnapshot hash 已含释放钩子数与释放行。复核（只读 `doc-auditor-verify`）：8 条断言里 7 条 met、1 条 partial，只发现两处文档数字过期（`set_ares_super_weapon`/`attach_ares_super_target` 已改 `:860`/`:873`、`remove_for_test` 已补第四处），已修正；Drive 臂另加位断言（`a_large_map_tube_index_keeps_the_native_byte_at_entry`，索引 128/256 有位、越界 255 无位）。验证：`sim::entity_store` 20、`sim::world::lifecycle` 179、`sim::sdk_tests` 16、`sim::game_entity::` 93、`sim::superweapon::invulnerability` 7、`sim::movement::tube_movement` 10、`app::process_assets` 19、`app::presentation::instances` 169、`app::diagnostics::tactical_capture` 64、`render::sprite_atlas` 53 全过；`check -p vera20k --lib --bins` 与 `check -p vera20k-core --features phobos --lib` 都 Finished，全量 core lib 9450 passed / 1 基线（尺寸测试）。
- **审计修正（2026-11-29，E25，按 design-auditor-8 报告）**：①`ids_with_module` 的 doc 与 Plan 措辞改准——它今天是**按位过滤整张表**（O(全部实体)，每次一个 `Vec`），不是「行走源」：§2.5.1 的每模块稠密侧表没建之前，工作集不可能正比于模块实体数；§2.5.1「仍缺」②与 §2.5.4「仍缺」②同步这句。②`EntityStore::ids_with_module` 收成 `pub(crate)`——它暴露的事实（`entities.modules`）本来就是 `pub(crate)`，不该成为 crate 外 API。③`UpdateCtx` 的 `ids_with_module(module)` 换成 `own_entity_ids() -> Option<Vec<u64>>`：只能问自己这一行，步骤外 `None`，删掉了「模块可以传别人的号」的洞。④`run_update` 在钩子返回后 `leave_module()`，步骤外 `module() == None`——身份是步骤的，不是批的；测试 `an_update_hook_walks_exactly_the_entities_that_declare_it` 相应断言批前/批末都是 `None`。⑤`ReleaseCtx` 对称拿到 `module()`，`run_release` 在每个认领行进入/清空身份（§2.5.3 的链项与 §2.5.4 一样可问「这一行是谁」），新回归 `a_release_step_knows_its_module_and_forgets_it_after`（钩子内记 `(module.get(), stable_id)`，批外 `module() == None`）。⑥真值修正：`disguise` 的构造行 `src/sim/game_entity.rs:2006`（原写 1977，后又误写 1961）；`sync_bits` / `builtin_probe` / `debug_check_module_rows` 的 doc 不再笼统说「探针=installed」或「其余模块的行由盖章路径保证」，改为写清容器字段与盖章时机（cloak 授予、invulnerability、damage_fires、behind_anim、ares_super）两处缺口。验证：`sim::sdk_tests::` **16 passed**；`sim::world::lifecycle::` 14、`sim::module_assembly::` 13、`sim::game_entity::external_modules::` 18 全过；`check -p vera20k --lib --bins` Finished。
- **审计修正（2026-11-29，E20，按 design-auditor-6 报告）**：①`cloak` 门退回安装探针——只用 `Cloakable=` 的类型门会在 rank 武器 `Ability=Cloak` / 拾箱 `StealthAbility` / Ares attached effect 授予出的运行中 `CloakRuntime` 行上把位清成 0（违反「位 0 行 1 禁止」），声明与实例授予分开前不做；E19 因此只剩 `spawn` / `slave` / `bomb` 三个门。②`sync_bits` / `declared_bits` / `debug_check_module_rows` 收成 `pub(crate)`（只有同 crate 调用者）。③闸门措辞改准：侧表一半只走 miner store，其余模块的行在实体自己的 `Option` 字段里，由盖章路径保证。④`manager_modules_follow_their_type_keys` 去掉直查 `type_declared` 的镜像断言，只经生产盖章断言位，并补 `SMIN` 的 slave 位与 `CARRIER` 的「无 slave 位」。⑤文档真值：计数改为「已做 10 / 剩 10」、`ModuleTrail` 的四态改三态、`Plan` 里过时的「`ModuleRegistry::register` 按调用序分配」改为 `from_rows` 校验。验证：`sim::game_entity::external_modules::` 18 passed、全量 core lib 9445 passed / 1 基线、`check -p vera20k --lib --bins` Finished。
- **审计修正（2026-11-29，E18）**：`ModuleIndex::from_u8_unchecked` 改为 `from_u8`，const 内 `assert!(index < 64)`——公开构造不再能在 release 里造出移位越界的位；`ModuleRegistry::from_rows` 的两条不变量从 `debug_assert!` 升为 `assert!`，因为 `get` 按 index 取行，乱序注册必须在任何构建里被拒；external 名序与同优先级锚点都改走 `canonical_name_order`（大小写折叠优先、字节序仅作稳定 tie-break），与 §2.5.4 的「大小写折叠升序」一致。
- **仍缺（§2.5.4）**：①联机协议（`multiplayer_rules_digest` / `app::rules_parts`）只读 rules 根与选中模式 INI（E16）；地图自己 INI 里的声明经场景加载合进 `RuleSet`、因此会进**本局表**，但派生链名不会出现在 digest 的 `module chain` 段与 parts 的 `modules` 里（地图字节本身仍进 map additions digest，所以同图房间仍对得上，只是拒绝时点名不到那几个模块）；②每项 = {阶段, 模块, 回调, 该模块的实体池}：模块身份已由 `UpdateCtx::module()`（E25 起步骤外为 `None`）与 `ReleaseCtx::module()` 带进每个步骤，`own_entity_ids()` 能回答本步的对象（E23/E25），但它是 O(全部实体) 的过滤而不是每模块的池行走，缺的是每模块自己的池（§2.5.1）。

#### 2.5.5 模块身份与位宽：编号 = 位图位号（2026-11-28 定案）

一句话：**编号 = 位图位号 = 表下标**，一处定义、三处共用。编号只表达身份，不表达顺序。

- **builtin 就是 `#[repr(u8)]` 的 enum 判别值**：`Miner = 0`、`Capture = 1` … 字面量写死，只能追加；禁止插队，禁止复用已删除的编号。`ModuleIndex` 只由 `BuiltinModule` 的判别值生成：`entity_layout::ModuleRegistry::from_rows` 校验 builtin 与 enum 同序同数（旧的按调用序分配的 `register` 已删），中间插一行会在构造目录时被拒，不会让老存档静默错位。
- **external 用规范序，不用 INI 书写序**：`index = BUILTIN_COUNT + rank(entry 规范名)`。INI 只声明「装了哪些」，不决定编号。理由是联机：同一份 INI 换个书写顺序就换编号 → 位图不同 → `state_hash` 不同 → 直接判不同步。**编号与更新顺序解耦**：更新顺序仍由 §2.5.4 的 `Update.After` / `Priority` / entry 名序表达，两者互不影响。
- **位宽就是契约**：`ModuleBits(u64)` ⇒ 上限 64（今天 23 = 20 builtin + 3 pack，modder 剩 41）。超限在开局拒绝，不截断、不静默丢弃。扩宽成 `u128` 或 `[u64; 2]` 时存档不迁移，因为存档只存清单（下一条）。
- **存档与 manifest 存清单，不存位图**：存有序 entry 名清单 + 清单哈希；读档按同一套规则重建位图。缺 entry 拒开局并点名，**禁止「按位补 0」**——补 0 等于悄悄换了一套规则。
- **一致性闸门**：位 1 行 0 合法（声明了、本局没装）；位 0 行 1 **禁止**，有行必须有位。今天只有 miner 的行在侧表里，所以 debug 下每次盖章查「位 ⊆ 本局表」，帧末再查 miner 行必须有实体带位；其余模块的行是实体自己的 `Option` 字段：构造期装上的行由盖章本身保证，盖章之后才装的行由安装器一并记位——cloak 走 `GameEntity::install_cloak` / `install_cloak_if_absent`（E26），invulnerability / ares_super / behind_anim（E27）与 foot tube（E28）走 `GameEntity::note_module`。位的写入口因此只有两个：stamp 的 `sync_module_bits` 与安装器的 `note_module`（E29）。行搬进模块表后（E30 的 `behind_anim`、E31 的 `ares_super`、E32 的 `voxel_recoil`、E34 的 `damage_fires`、E35 的 `low_bridge_tube`）由行自己记位：安装/清除都经 `note_module`，读档先 `restamp_module_bits` 再 `ObjectSubstrate::renote_moved_module_bits` 让每行重新报位（位不进存档，§2.5.5）。这条闸门仍不查「行 ⊆ 位」的通用方向，因为容器字段不等于已安装：`disguise` 由 techno 构造无条件填 `Some(DisguiseRuntime::new(...))`（E24），而它的位来自 `CanDisguise=` 且 `PermaDisguise=`。这是抓住「运行期偷偷挂模块」的闸门——今天 `miner_system.rs:201` 与 `:670` 就在运行期写 `entity.miner = Some(...)`。
- 后果：编号与清单进 `multiplayer_rules_digest` 与 rules parts；外部模块增删或改序都改变 digest，老客户端被拒开局并说明差异。

- **落地（2026-11-28，E1）**：`entity_layout.rs` 新增 `BuiltinModule`（`#[repr(u8)]`，20 个显式判别值 + `ALL`/`name()`/`index()`）与 `BUILTIN_MODULE_COUNT`；`ModuleRegistry` 不再按注册调用序分配（`register` 已删），改由 `from_rows` 接收已定序、唯一的行。`external_modules.rs` 改两段式：builder 只收集声明，`finish()` 统一编号并校验（builtin 必须与 enum 同序同数、名字不得重复、总数 ≤ 64），错误汇总成 `CatalogErrors` 一次返回；只有 `table()` 这一处进程级单例在惰性初始化失败时 panic（没有调用方能接住），信息里列出全部条目。external 按入口名排序后 `index = BUILTIN_COUNT + rank`。builtin 的声明与探针由 `BuiltinModule::ALL` + 穷尽 `match` 生成，名字与编号只存在 enum 一处（漏写新变体的探针编译不过）；位图上限由 `const _: () = assert!(BUILTIN_MODULE_COUNT <= 64)` 在编译期保证，不靠运行期断言。回归测试 `src/sim/external_modules_tests.rs` 6 条：编号 = 判别值、external 规范序且连续、声明逆序仍按名编号、builtin 错序被拒、重名被拒、第 65 个模块被拒。
- **落地（2026-11-28，E2：位 = 声明 + 闸门）**：`GameEntity::sync_module_bits(&mut self, object: Option<&ObjectType>)` 改由 `external_modules::declared_bits(object, entity)` 计算——先取安装探针，再用类型级门覆盖已移植的模块；已移植 10 个类型门（E19 又加 spawn / slave / bomb）：`miner`（`Harvester=yes` / `Enslaves=`）、`locomotor`（`ObjectType::declares_locomotor`：`Speed>0`，或步兵，或 Unit/Aircraft 且 `Locomotor=` 为 Drive/Ship——原 0x004B0500 / 0x0069FC10 / 517A50 的判据）、`infantry`（分类）、`building`（分类）、`ammo`（四类技术单位）、`voxel_recoil`（`RecoilConfig::enabled`）、`disguise`（`CanDisguise=` 且 `PermaDisguise=`，0x006F41FE..0x006F4271）。其余 10 个（capture / cloak / building_art / damage_fires / animation / invulnerability / rocking / low_bridge_tube / ares_super / behind_anim）仍是安装探针：capture 的门缺 rules 输入，cloak 的安装含实体级授予（rank 武器 `Ability=Cloak`、拾箱 `StealthAbility`、Ares attached effect），其余多数要先把「构造时安装空状态」做出来、且缺原生安装判据，位才能改成声明。位在**构造末尾**（`construction.rs` 传 `ctx.obj`）与**类型转换**（`src/sim/game_entity/type_conversion.rs`，传 `destination`）两处盖章，因为那是声明集合会变的两个时刻。闸门 `debug_check_module_rows(&EntityStore, &MinerStore)` 在 `master_frame.rs` 帧末最后一次 store 写之后跑（debug only）：行必须有实体、实体必须带该位，违规直接 panic 并说明违反的是「位 0 行 1」；位 1 行 0 合法。回归测试 2 条（`a_miner_row_without_its_bit_is_refused`、`a_miner_row_for_a_gone_entity_is_refused`）。全量 `test -p vera20k-core --lib`：9402 通过 / 1 失败（基线 `GameEntity is 1216 bytes`）。
- **落地（2026-11-28，E3：存档只存清单 + 哈希）**：`GameEntity.modules` 改为 `#[serde(skip, default)]`——位不再上盘。快照信封（`GameSnapshot`）在 `compatibility` 之后新增 `modules: SavedModuleManifest { entries: Vec<String>, hash: u64 }`，写盘时取 `sdk_tables().snapshot()` 的模块名序与 hash（与 ApiSnapshot 同一口径，不另算一份）。读档在两处生效：①`deserialize_admitted` 先比对清单，不等则返回新的 `SnapshotError::ModuleManifestMismatch { expected_hash, found_hash, missing, extra }`，把缺的模块点名报给玩家，绝不按位补 0；`GameSnapshotHeader::is_compatible` 也带这条，读档列表能提前标红。②`rebuild_caches_after_load` 末尾新增 `restamp_module_bits(rules)`：逐实体用已绑定的 rules 解析 `type_ref`，重算 `sync_module_bits(object)`——位是「类型 + 每局表」的派生值，所以恢复点必须在这里（`restore_after_snapshot_load` 拿不到 RuleSet）。跨 interner 的测试夹具用 `try_resolve`，解析不到类型时保留安装探针位而不是 panic。线格式变了，`snapshot_layout` 由类型描述自动换号，旧存档按 `LayoutMismatch` 拒绝，无需手改常量。回归测试 3 条（`saved_manifest_equals_the_sdk_projection`、`a_missing_module_refuses_admission_by_name`、`module_bits_are_not_saved`）；`sim::snapshot::` 116 通过；全量 core lib 9409 通过 / 1 基线（`GameEntity is 1216 bytes`）。
- **落地（2026-11-28，E5：rules 侧的外部模块声明）**：`src/rules/external_module.rs` 新增 `ExternalModuleDecl { section, entry, label, after, priority }` 与 `ExternalModuleCatalog { decls, rejected }`；`parse_external_modules(ini)` 扫描**每个带 `Entry=` 的段**（段名只是 label），四个键都走原生 reader：`Entry=`（`read_name`，64）、`Name=`（可选，缺省用 entry 当 label）、`Update.After=`（可选，本局表里的模块名）、`Update.Priority=`（`read_int`，默认 0）。同一 entry 大小写折叠后由后出现的段覆盖（E17 起；当时是进 `rejected` 只留第一份）——**声明可以去重，但编号不在这里定**（§2.5.5：external = `BUILTIN_COUNT + 名序 rank`）。产物挂在 `RuleSet` 上（`RuleSet::external_modules()`，字段私有），因此声明随 rules 一起加载、随 rules 一起进 `rules_hash`。桥已就位：`catalog_for_rules(&RuleSet)` 把声明映射成 `build_catalog_with` 的 entry 集合——**没有声明段时保留全部已链接包**（今天的行为），有段时 external 段被声明集合替换；未链接的 entry 报 `CatalogError::UnknownDeclaredPack { section, entry }`（点名段与 entry），rules 层已拒绝的声明报 `RejectedDeclaration`，与 catalog 自身拒绝一起汇总。（`catalog_for_rules` 当时只被测试调用，E5b 接进每局实例、E7 接进 digest；`#[allow(dead_code)]` 已在 E11 删除。）当时 6 条回归测试：rules 侧 3 条经 `RuleSet::from_ini`（四键解析、无 `Entry=` 的段不声明、同名 entry 覆盖且只留一份），sim 侧 3 条（声明驱动的表只含被声明包、无声明保留全部已链接包、未链接 entry 点名拒绝）。
- **落地（2026-11-28，E5b：每局装配实例）**：新文件 `src/sim/module_assembly.rs` 的 `ModuleAssembly`（`catalog: ModuleCatalog` + `update_order: Vec<ModuleIndex>` + `sdk: SdkTables`）把「表」与「派生 SDK 表」捆成每局一份：`from_rules(&RuleSet)` 先 `catalog_for_rules` 再 `tables_for_catalog`，`Default` 用本构建默认包集（默认集构建失败即 panic，属构建错误而非玩家输入）。`SdkTables` 的构造从 `build_sdk_tables()` 拆出 `tables_for_catalog(catalog)`，进程单例 `table()`/`sdk_tables()` 退为测试辅助与惰性默认。`Simulation` 新增 `#[serde(skip)] module_assembly: OnceLock<Arc<ModuleAssembly>>`（不存盘：读档按本局 rules 重建）、`module_assembly()`（把 `Arc` 克隆出来，调用方持表的同时还能可变借 substrate）与 `install_module_assembly(&RuleSet)`（开局一次，`get_mut` 覆盖已有实例）。两个消费点已切到实例：帧末 update 批（`src/sim/world/master_frame.rs:779`）与 `Simulation::miner_status`。仍未切：构造期 `run_construction`、`SavedModuleManifest::current()`、`Update.After`/`Priority` 排序、digest/rules parts、app 侧开局调用 `install_module_assembly`。3 条回归测试（默认装配与进程表同名同 hash、声明收窄表、未链接声明点名拒绝）。
- **审计修正（2026-11-29，E11：位只认本局表）**：`sync_bits` / `declared_bits` / `debug_check_module_rows` 都改为接收本局 `ModuleCatalog`——external 包的位不再从进程单例 `table()` 取，收窄的局不会给实体盖上本局不存在的模块位；盖章的四处（运行时构造、类型转换、读档 `restamp_module_bits`、`install_module_assembly` 换表后）统一走本局 catalog。`install_module_assembly` 成功后对现有实体重盖章，因此读档「先恢复、后安装」的顺序不再留下位与表不一致的窗口。闸门扩到两个方向：`sync_module_bits`（唯一写点，debug）断言位 ⊆ 本局表（用此前零调用的 `ModuleBits::mask_to_registry`），帧末 `debug_check_module_rows` 再查「行有实体、实体有位、位在本局表内」。`GameEntity.modules` 收为 `pub(crate)`；写入口是 stamp 的 `sync_module_bits` 与安装器的 `GameEntity::note_module`（E29）。
- **仍缺（按此顺序）**：①其余 10 个模块的类型门（capture 缺 rules 输入；cloak 的安装含实体级授予、位已随安装记录（E26），invulnerability / ares_super / behind_anim（E27）、foot tube（E28）、damage_fires（E34）、rocking（E36）、invulnerability（E37）、bomb（E38）、capture（E39）、slave_manager（E40）、cloak（E41）、spawn_manager（E42）与 disguise（E43，改为安装探针：`type_declared` 返回 `None`，行由首次 disguise 写创建）以及 miner（E44，行随 `install_miner_row` 安装，`type_declared` 的 `Miner` 臂保留为类型门）的行也随安装记位，类型门仍需先把声明与授予分开；其余需先改成构造时安装空状态；11 个已做）②每局装配表：声明集合已可从 rules 读出、桥 `catalog_for_rules` 已能按声明建表（E5），每局实例已就绪（E5b），构造期与更新链也已切到实例（E6）；链已进 digest 与 rules parts（E7），app 已在开局与读档后安装（E8）。`SavedModuleManifest::current()` 有意留在「本构建能承载什么」这一层（见 `src/sim/snapshot.rs` 的说明），不随本局收窄。

#### 2.5.6 这套定案还缺什么（写在前面，别当已完成）

1. **builtin 阶段名清单（已定案，2026-11-29，E21）**：阶段就是 builtin 模块名，见 §2.5.4——`Update.After` 锚这些名字（大小写折叠），词表由 `the_builtin_stage_vocabulary_is_frozen` 冻结。原先设想的「20 个 `LOGIC_STEPS` 阶段名」不成立：`LOGIC_STEPS` 是帧步骤，模块更新是帧末一条批，两者没有映射证据；将来若把某个模块的更新挪进某个帧步骤，先补 golden trace，再改锚点词表（并留别名）。
2. **从属实体的上限与溢出**：一个父最多几个子、池满怎么办（拒绝还是扩容），未定。20 万子实体不是不可能。
3. **释放的顺序等价证明**：phase 表要能和今天 `uninit_with_context` 的手写序逐条对上，需要 golden trace（构造/释放各一条）。没有它，改顺序就是改行为。

#### 2.5.7 实体表簇化：池化单位是实体行（E46–E49，2026-12-01 定案）

一句话：**池化对象是 `GameEntity` 表，不是模块。** 一个实体行 = 核心态 + 该原型固定装上的模块态；cell 分 `core`（定长）与类尾巴（分段）两段（见下「索引与段结构」），同原型的 cell 连续成 slab，slab 与 slab 连续。模块行走仍按 §2.5.1 ② 的稠密侧表，但一次访问只碰该实体自己的簇。

**为什么是实体表**（修正 §2.5.1 原先只按模块分池的读法）：

- 模块不一定有子模块：从属实体（`ParentIndex`）今天没有合格对象，而实体表的每一行都满足四条门槛（可单独选中 / 打死 / 存读 / 按编号查）。
- 热路径是「一次模块 update 同时读实体的位置、阵营、生命与它自己的状态」。状态离实体越远，这次访问多一条缓存流。
- 20k 单位 × 30 房是硬指标，分配次数与局部性直接吃在这上面。

**现状（E45 之后）**：

| 项 | 今天 |
|--|--|
| 实体 | `EntityStore.entities: Vec<Option<Box<GameEntity>>>`（`src/sim/entity_store.rs:93`）：每实体一次堆分配；主状态上限 1208 B、`Seldom` 另一次分配且上限 824 B（`src/sim/world/object_turn_lookup_tests.rs:96`，`pub seldom: Box<Seldom>` 在 `src/sim/game_entity.rs:267`） |
| 槽位 | `ids: Vec<u64>` 升序 + `slot_of: LookupMap<u64, u32>`；删除留洞到 `compact`，期间遍历要跳过空槽 |
| 模块 | 14 个条件模块在 `ModuleRows` 各自的 `ModulePool<T>`（`src/sim/module_rows.rs`），池之间、池与实体之间互不相邻 |
| 行走 | `ObjectSubstrate::ids_with_module`（E45 的稠密表 + `is_walkable`），每次 `substrate.miner(id)` 先查 `slot_of` 再解 Box |

**目标布局**：

```text
EntitySlabs
  InfantrySlab  [cell][cell][cell] …   cell = 核心态 + 步兵固定模块（locomotor/infantry/ammo/…）
  UnitSlab      [cell][cell] …         cell = 核心态 + 载具固定模块（locomotor/ammo/…）
  BuildingSlab  [cell][cell][cell] …   cell = 核心态 + 建筑固定模块（building/building_art/animation/…）
  AircraftSlab  …
ModuleRows（条件模块仍留行池）
  miner cloak disguise invulnerability bomb capture_manager slave_manager
  spawn_manager damage_fires rocking low_bridge_tube behind_anim ares_super voxel_recoil
```

- **核心定长、尾巴分段**：`core` 的宽度由原型一次算定（地址只由槽位决定），固定模块按类分段存在**类尾巴**里；两者都不需要变长分配或整表搬移。
- **条件模块先走旁路池**：它们不是每个实体都有，内联等于给所有实体加宽；先留行池，量化出安装率与 walk 收益后再决定是否升进类尾巴（见下「索引与段结构」的 scatter 成本）。
- **槽位**：id 仍权威；cell 下标是槽位，`slot_of` 记 `(原型, 槽位)`；槽位复用带代数，过期句柄解析为 `None`；删除立即回收到空闲表，不再留洞到 `compact`。
- **批次连续**：同一次构造（一队、一批生产线产物、一次 reinforcements）向原型池一次预留 N 个相邻槽位，父批次行走是顺序的。
- **存档与哈希不变**：布局不是语义。`ModulePool` 的手写 serde、`hash_*`、`ModuleMembers` 重建都不受影响，读档按 id 重建槽位。

**索引与段结构（2026-12-01 认可）**：cell 分两段——`core` 定长（位置、阵营、生命、句柄目标，地址只由槽位决定），固定模块在**类尾巴**里，每类一张变长段表；不在类里的模块不进表。不是二维稠密数组，也不是链表。

```text
slot_of:  id → (class, local_slot)             唯一一层映射
class_desc[class] → core: { base, stride, blocks }
                    segments: [ { module, base, stride, blocks }, … ]   ≤6 条，按模块号排序
访问实体:        core.base + slot * core.stride
访问它的模块:    扫段表 0–6 条 → seg.base + slot * seg.stride
```

- **段基址每类每模块记一次**，不是每实体记一次；变长段表只列真有段的模块，模块增减不重排旧段。
- **段内定长块**（chunked vector）：`blocks[slot >> 8] + (slot & 255) * stride`；满了追加一块，不搬旧块，类内增长没有 realloc 拷贝。类内空闲槽用 per-class free list，删除即回收。
- **不加链表、不加 per-entity 指针或映射**：多一层 `slot_of` 就够；链表每访问一个实体多一次指针追逐，正好是要消灭的那条 cache miss。
- **merge 的成本是按模块一次 scatter**：把该模块已装的行按类分发写入各段，总字节 = n_installed × size（20k × ≤100 B ≈ 2 MB ≈ 0.2–0.5 ms），只在装载边界做一次；追加新类变体、类内增长都不拷贝旧段。量化后若开局直接按最终类表构建，这次 scatter 也省掉。
- **扩展上限不是内存上限**：布局不进存档（按字段名 serde），加一个模块 = 多几个类变体 + 一条布局描述，core 宽度不变。

**分阶段（每阶段一个提交、独立验收）**：

| 阶段 | 内容 | 验收 | 估时 |
|--|--|--|--|
| E46 | 槽位池化硬化：`entities` 换成分块 slab（每块固定 N 个 cell），`Seldom` 暂时仍 Box；槽位代数字段 + `EntityHandle { slot, generation }`；删除即回收进 `free`；`new_batch(n)` 连续预留 | 全量 core lib 与 `app::` 不变；`state_hash` 前后一致；20k 的插入/删除/遍历不慢于今天 | 3–4 天 |
| E47 | 原型分类 + 每原型 slab：`EntityLayoutClass` 由 `ObjectType` 的分类与固定模块集派生（construction 一次算定），每类一张变长段表（每段一个 base，段内定长块）；`GameEntity` 主状态成为 cell 的 core 段，六个仍内联的模块（locomotor / infantry / building / building_art / animation / ammo）随 cell 留在簇内；`Seldom` 是否内联在此决定 | 模块行走改为按原型 slab 步进；`sim::` 与 `app::` 全绿；20k 帧时间不高于 E46 | 4–6 天（主工程） |
| E48（**搁置**，2026-12-01 用户定） | 条件模块升进类尾巴（或按批预留连续槽位）：把该模块已装的行按类一次 scatter 进目标类的段；追加新段与类内增长都不拷贝旧段。做不做由 E47 的 profile 决定 | 做：条件模块主序 walk 的 LLC miss 下降；不做：把数字记进本节 | 1–2 天 |
| E49 | 行走收口：`ids_with_module` 返回 `EntityHandle`（或 `(原型, 槽位)`），模块 update 不再每次查 `slot_of`；`UpdateCtx::own_entity_ids` 同 | 行走少一次哈希查找；测试不变 | 1 天 |

合计约 **9–13 个工作日**。

**进度（2026-12-01）**：

- **E46 第一期已落地**（`43cee06b6`）：`EntityStore.entities` 从 `Vec<Option<Box<GameEntity>>>` 改为 `Vec<Option<GameEntity>>`。E46 的其余三项——分块 slab、槽位代数与 `free`、`new_batch` 连续预留——与 E47 的存储形态同一份代码，随 E47-B 一并落地（见下），剩下没接的只有「批次预留接到构造路径」与 `Seldom` 去 `Box`。
- **E47 契约已冻结**（`277ed7ba0`）：`EntityLayoutClass` / `SegmentLayout` / `ClassLayout` / `SlotRef` / `EntityHandle` 与 `EntityStore` 的 `slot_ref_of` / `handle_of` / `row` / `row_mut`；三路各占一个 worktree，文件所有权互斥，契约只由集成者改。
- **E47 三路已合并且全量转绿**（引擎 9481 passed）：A 类表推导 `install_tables`（进程级 `OnceLock`；`TAIL_ROW_STRIDES` 为空，是 E48 的接缝，故生产段表此刻仍为空）；B 每类分块 slab（256 cell 一块、代数字段、LIFO free list）+ `new_batch` / `place_reserved`；C 成员表按 `(class, slot)` 排序 + `adopt_module_slots` / `check_module_members`。集成点：`install_module_assembly` 装表、两处 spawn `insert` 后 `adopt`、帧末 `debug_check_members`。
- **E49 已落地**：行走收口。`ObjectSubstrate::module_rows_in_storage_order` 从成员表已记的槽位直接构造 `(EntityHandle, u64)`（新增 `EntityStore::handle_at(slot)`，只读该 cell 的代数），`handles_with_module` 复用同一次行走，`UpdateCtx::own_rows()` 一次给出「要读的行句柄 + 该模块 store 的键」；残留只有 `Alive` 过滤的一次 id→pos 查找（`states` 按紧凑 pos 存，不按 `SlotRef`）。20k / 30 房：1800 帧 checksum 与末帧 `state_hash` 与 E47 逐帧相同，帧时间不升（mean 39.08→38.58 ms）。**E48 未开始**：标签尾巴段（把六个常驻模块或条件模块升进类尾巴）仍等 profile 决定。

**已记录在案的取舍（2026-12-01，用户定）**：模块主序从「一条紧凑池顺序读」变成「按簇步进」，每个对象多跳一次，换来单实体 update 少一条流。判断是先实现，事后用 20k profile 复核；若实测反向，E47 的 slab 形态可退回「每模块一条紧凑数组」（即今天的池），E46 的池化硬化不受影响。

**度量**：每阶段结束跑一次 20k / 30 房 `sim-bench`，记帧时间与最终 `state_hash`（模拟改动必须 hash 相同）；不按步计时。E46 前后各一次，E47 后一次。

**不做**：`ParentIndex` 与从属实体（§2.5.2 四条门槛今天没有对象，留档不排期）；不改模块编号、位图与更新链序；不为布局改存档格式。

**搁置（2026-12-01，用户定）**：E48 类尾巴段。`TAIL_ROW_STRIDES` 保持为空，生产段表继续为空，六个常驻模块留在 core 字段；重启条件是 cache-miss 计数器能拿到数（本机 `xperf` / `wpr` 需要管理员终端）并且 profile 显示条件模块 walk 的 LLC miss 值得这层复杂度。在那之前不再为布局局部性加基建。

## 3. 建议工作切片（实施顺序，可改）

| 阶段 | 内容 | 完成标准 | 状态 |
|------|------|----------|------|
| P0 | 冻结「核心态 vs 模块」清单；标出所有 `Option<Box<…>>` / Sparse 模块所有者 | 清单进本文或附录，评审通过 | **已建 catalog（§7 附录）** |
| P1 | 选 **一个** 模块做试点（建议 `Miner`：边界清晰、系统文件已在 `sim/miner`） | `Miner` 状态进 store；实体只留 bit（不再留字段）；Harvest 路径可走系统扫表（可双轨） | **进行中（切片 1 已落地）** |
| P2 | Constructor：试点模块安装迁到宣称/lifecycle.construction（不再靠 phase 内硬装为唯一扩展） | 矿车创建走注册面；驱动仍零点名 | 骨架就绪（catalog hook） |
| P3 | 推广到 Spawn/Capture/Cloak 等；缩短 install 瀑布；各模块升格 Manager | 瀑布行数显著下降；启用表可查询 | 待 P1 |
| P4 | EntityStore 存储形态：按原型 slab 的实体簇（§2.5.7） | E46 槽位池化（去 Box、代数句柄、批次分配）→ E47 原型 slab；20k 前后 `state_hash` 不变、帧时间不升 | **E46 起（§2.5.7 已定案）** |
| P5 | 全量 Logic 与系统表序的双轨/切换策略（parity 门禁） | sim-bench / frame-hash / 相关 oracle 策略明确 | 未开始 |
| P6 | 可扩展 SDK：INI `[external_module]` + Entry 宣称 + CallTable；去 `external_entries` 手列 | 加包不改引擎业务源码；list/重名可测 | 提案已定（§2.4） |
| P7 | Manager 主语：update 批进帧；薄 destroy + 死亡 phase 表卸装；收口 L8 | Simulation 只编排；级联不堆单入口 | 与 §2.4.2 对齐，未开工 |

---

## 4. 风险与硬约束

1. **确定性（本引擎）**：同一实现双端可复现；RNG/命令序不可无故打乱。不要求与 gamemd 逐步同序（§0.1）。  
2. **存档 / `state_hash` / snapshot-layout**：字段搬家要有版本或迁移策略；hash 门禁改为**本引擎语义快照**，除非子系统声明 retail parity。  
3. **模块化后的副作用序**：系统表序下，跨模块副作用要显式排队或文档化；目标是语义稳定，不是复刻「同一对象栈帧内」的原生交织。  
4. **Oracle / 地址注释**：默认不阻塞语义等价改造；若保留，必须标为可选 parity 门禁。  
5. **表现层 `ObjectRecord`**：捕获路径依赖 `GameEntity` 字段名；模块外迁后要改 capture 边界。  
6. **生命周期主语**：优先收成 state+bitmap + **Manager 卸装 / 模块级联**（§2.4.2）；若过渡期仍留 Limbo，须显式处理半死窗口，避免逻辑 UAF。  
7. **扩展发现**：冷路径只加载已编译工件 + Entry；禁止运行时 JIT 源码（§2.4.1 / ModuleTrail-proposal）。
8. **从属实体膨胀与编号确定性**：附着效果若一律升成子实体，20k 单位可能变 20 万实体；子编号必须可推导或按确定的创建序分配，否则联机错位（§2.5.2）。

---

## 5. 成功标准（验收意向）

- [ ] 新功能模块默认 **不** 往 `GameEntity` 加 `Option<Box<T>>` 字段。  
- [ ] 至少 1 个原 `Option<Box>` 模块完成表驱动拥有 + 系统更新（或双轨可关旧路径）。
- [ ] 实体表按原型成簇：无每实体堆分配，槽位带代数、删除即回收，同批构造落在相邻槽位；布局改动前后 `state_hash` 不变。  
- [ ] Constructor 有单一入口文档化；`install_techno_components` 不再是唯一扩展点。  
- [ ] 文档与代码头注释不再谎称 ECS（或真做成表驱动后更新表述）。  
- [ ] 有基准：同场景下实体分配次数、模块工作集、Harvest 热路径是否从「全对象 match」变为「矿车集合」。  
- [ ] 加外部包无需改引擎 `external_entries` / 驱动业务源码（P6）。  
- [ ] 更新与释放主语落在 entity 根管理器 / 系统表序，而非单上帝 `uninit`（P7 / L8）；死亡顺序由 phase 表表达，模块的 release 钩子只撤自己模块的状态、不驱动死亡顺序（§2.5.3）。
- [ ] 模块清单进 digest / 存档 manifest；缺模块时拒绝开局或明确报错。
- [ ] 模块 release 不允许失败：模块内部只记错误，外部插件 release 走隔离层；漏释放由槽位状态机在 debug 下断言抓住，不靠 `Drop` 兜底。
- [ ] 更新顺序 = 启动时构造的命名回调链（builtin 阶段名 + external `Update.After` / `Priority` 插入），且进 digest。

---

## 6. 明确不接受的借口（记录在案）

1. 「现代堆很大，碎片没事」  
2. 「少一次 Manager O(1) 所以必须挂在实体上」  
3. 「生命周期只能跟对象字段走」（级联销毁可做）  
4. 「先 Default 再 if 挂肉是 Rust 只能这样」（是选型，不是语言强迫）  
5. 「有 InLimbo/lifecycle 事务所以单位存在态就有主了」（更新主语与寿命/参与态主语分裂，见 L2–L5）  
6. 「Rust 没炸说明生命周期没问题」（挡的是内存，不是半死逻辑窗口）  
7. 「改 health=0 / 死亡态就算死了」（不过约定 destroy/UnInit 入口 = 释放错位，见 L6）  
8. 「级联只能写在上帝 UnInit 里」（按 store 拆成死亡 phase 表；见 L7）  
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
| 组件安装驱动 | `world_spawn/construction.rs` → phases + catalog hooks |
| 原生 phase 表 | `world_spawn/construction_phases.rs` |
| 模块目录 / 启用位 | `sim/external_modules.rs` · `sim/entity_layout.rs` |
| 扩展 SDK 提案 | `docs/zh-CN/ModuleTrail-proposal.md` |
| Init_Managers | `world_spawn.rs` → `commit_constructor_owned_techno_children` |
| 矿车状态 / 表试点 | `sim/miner/mod.rs` · `sim/miner/store.rs`（Manager 雏形） |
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
| 2026-12-01 | **E51 落地（§2.5.2 D 释放主语）**：表序 golden（`RemovalStep { name, run }` + 可选水龙头 `record_removal_phases_for_test`；`removal_order_tests` Unit/Infantry 全表序；反向验证对调两条 → 2 失败）；`Presence` 四态读模型由两个原生字节派生、不加存储，`presence_tests` 钉住「UnInit 一律经 `DeadLimbo` 退出」（反向验证错标 `DeadLimbo` → 1 失败）。引擎 9488 passed / 0 failed / 255 ignored、`check -p vera20k --lib --bins` Finished、20k 1800 帧 checksum 与末帧 hash 不变。残留：`CapabilityBits`/`destroy_contract` 未立；死亡入口仍三条（已汇同一张表）；L3/L4 未动。 |
| 2026-12-01 | **E50 落地（生命周期 L8，§2.5.2 D 死亡 phase 表）**：`uninit_with_context` 的析构体拆成 `src/sim/world/lifecycle/removal_phases.rs` 的 24 条 phase（`RemovalPhase = fn(&mut Simulation, &mut RemovalCtx<'_>)`，`REMOVAL_PHASES` 按原语句序），`finalize_and_remove_common` 变成薄驱动（classify → Spotlight 先走 `destroy_spotlight` → 建 ctx → 逐条跑表）。每条 phase 是 `fn removal_xxx(&mut self, ctx: &mut RemovalCtx<'_>)`，函数体逐字搬自原函数体，前置别名把 `ctx.id` / `kind` / `game_state` / `foot` / `infantry` / `&mut ctx.context` 还原为原本的局部名；`RemovalCtx` 只持调用方上下文，不借 `Simulation`。行为不变：引擎 9483 passed / 0 failed / 255 ignored（与 E49 同基线）、`check -p vera20k --lib --bins` Finished；20k / 30 房 march 1800 帧末帧 `state_hash=95b2fec11b767331`、逐帧 checksum 与 E49 相同（mean 39.83 ms，属运行间噪声）。反向验证：把 `removal_module_release` 挪到表尾，`sim::world::lifecycle::` 3 条测试失败（11 passed / 3 failed），恢复后 14 passed。残留：`Presence`/`CapabilityBits`/`destroy_contract` 与 Limbo 总闸（L3）未收口；`scalar_delete_building_cargo`、`detach_all*`、`process_pending_delete_with` 仍是独立入口。 |
| 2026-12-01 | **E49 落地（§2.5.7 行走收口）**：`ObjectSubstrate::module_rows_in_storage_order` 把成员表已经记着的槽位直接变成 `(EntityHandle, u64)`（新 `EntityStore::handle_at(slot)` 只读该 cell 的代数），行走不再经 `handle_of(id)` 的 id→槽查找；`handles_with_module` 复用同一次行走；`UpdateCtx::own_rows()` 一次交出「要读的行句柄 + 该模块 store 的键」（`own_entity_ids` / `own_handles` 同一入口）。残留：`Alive` 过滤仍是 id→pos 的一次查找（`states` 按紧凑 pos 存，不按 `SlotRef`）。回归：`sim::world::substrate::tests::a_module_walk_hands_out_the_handles_its_rows_read_through`、`sim::mod_api_tests::an_update_step_reads_its_rows_by_handle`；反向验证两次（反接未落位成员的 walkable 检查 → 两条 substrate 测试失败；令 `own_rows` 返回空 → mod_api 那条失败）。验收：引擎 9483 passed / 0 failed / 255 ignored、`check -p vera20k --lib --bins` Finished、`app::` 2645 passed、`--release` 构建 Finished；20k / 30 房 march 1800 帧末帧 `state_hash=95b2fec11b767331`、1800 帧 checksum 逐帧相同，mean 39.08→38.58 ms、p50 37.25→36.87、p95 46.20→44.72。附：release 构建此前一直是坏的（E47 集成在 `master_frame.rs` 无条件调用 `debug_check_members`，其定义是 `#[cfg(debug_assertions)]`），本次单独一提交补同款 cfg。 |
| 2026-12-01 | **E47 落地（§2.5.7 实体表簇化第一期，三路并行）**：A 类表推导（`src/sim/entity_layout_class.rs`）——`install_tables(catalog, types, declares)` 用 `external_modules::type_declared` 按「该类每个类型都声明」派生 `ClassLayout { core_stride, segments }`，写进程级 `OnceLock`；`TAIL_ROW_STRIDES` 为空是 E48 的接缝，故生产段表此刻为空，六个常驻模块仍是 core 字段。B 存储（`src/sim/entity_store.rs`）——`classes: [ClassSlab; 4]`，每类 256 cell 一块的 `Vec<Box<[Option<GameEntity>]>>`、`generations`、LIFO `free`；`SlotRef`/`EntityHandle` 的 `slot_ref_of`/`handle_of`/`row`/`row_mut`；`new_batch`+`place_reserved`（批次预留已实现，尚未接到构造路径）；升序 `ids` + 并行 `slots` 让行走与 compact 不碰 slab，serde 仍按 id→entity map。C 访问层——`ModuleMembers` 桶改 `(SlotRef, id)` 并按 `(class, slot)` 排序，`masks` 记每个 id 的位；`ObjectSubstrate::slots_with_module`/`handles_with_module`/`adopt_module_slots`/`check_module_members`；`ids_with_module` 走存储序再过滤 `Alive`；`note_module_index` 与 13 个 installer 先 `adopt`；`mod_api` 增 `own_handles()`。集成：`type_declared` 开 `pub(crate)`、`tables_installed()`、`install_module_assembly` 后 `install_tables(...)`、两处 spawn `insert` 后 `adopt_module_slots`、帧末 `substrate.debug_check_members()`。收口：两个排序测试改从 store 的 `slot_ref_of` 现算期望（每类自分配 local，写死槽位不再成立）；`EntityStore::row`/`row_mut` 去掉「类不符」断言并写明契约（类的记录只在 insert 定，生产不改 `category`）；`tools/cargo_run.py` 给测试线程默认 `RUST_MIN_STACK=16 MiB`（行内联后深栈测试贴边，`tools/README.md` 同步）。验收：引擎 9481 passed / 0 failed、`check -p vera20k --lib --bins` Finished、`app::` 2645 passed。 |
| 2026-12-01 | **E46 第一期与 E47 契约冻结**：`EntityStore.entities` 从 `Vec<Option<Box<GameEntity>>>` 改为 `Vec<Option<GameEntity>>`，每个实体不再单独占一块堆，遍历一列 row 落在同一段内存里（引擎 9468 全绿，含 bridge/slice6 的 `state_hash` 基线）。E47 三路的共享契约落在 `src/sim/entity_layout_class.rs`（`EntityLayoutClass` / `SegmentLayout` / `ClassLayout` / `SlotRef` / `EntityHandle`）与 `EntityStore` 的 `slot_ref_of` / `handle_of` / `row` / `row_mut`；三路文件所有权互斥——A 类表推导（`entity_layout_class.rs`、`entity_layout.rs`）、B 存储（`entity_store.rs`）、C 访问层（`module_members.rs`、`module_rows.rs`、`world/substrate.rs`、`mod_api/mod.rs`），契约只由集成者修改，三路各在一个 worktree（`e47-a`/`e47-b`/`e47-c`，基线 277ed7ba0）。 |
| 2026-12-01 | **E46–E49 计划（§2.5.7 实体表簇化）**：池化单位定为实体行（不是模块）。目标布局：同原型的 cell 连续成 slab，cell 内是核心态 + 该原型固定模块；14 个条件模块仍留行池（它们不是每个实体都有）。E46 槽位池化硬化（分块 slab 去 `Box`、槽位代数字段 + `EntityHandle`、删除即回收、`new_batch(n)` 连续预留），E47 原型分类 `EntityLayoutClass` + 每原型 slab，E48（可选）条件模块的簇邻分配，E49 行走返回 `(原型, 槽位)` 句柄。布局细则（2026-12-01 认可）：core 定长 + 类尾巴分段、类描述符 + 变长段表（每段一个 base）、段内定长块、`id → (class, slot)` 一层映射；merge 是按模块一次 scatter（≤2 MB），追加新段/类内增长不拷贝旧段。记录在案：模块主序从「紧凑池顺序读」改为「按簇步进」，先实现、事后 20k profile 复核；`ParentIndex` 与从属实体退出路线图。 |
| 2026-12-01 | **E45 落地（§2.5.1 稠密侧表）**：新增 `src/sim/module_members.rs` 的 `ModuleMembers`——64 个 `ModuleIndex` 各一条升序 id 列表 + `masks: HashMap<u64,u64>` 反向索引，写入口 `note` / `restamp` / `forget` / `rebuild`；表挂 `ModuleRows::members`（`#[serde(skip)]`，不进存档与哈希，读档在 `renote_moved_module_bits` 末尾 `rebuild`）。写点收束到 `ObjectSubstrate::note_module_index`（12 个 `note_*_row` 共用）、10 个自由 `install_*_row`、`sync_module_bits` 的新第三参 `rows`（`restamp`）与 `forget_module_rows`。行走改 `ObjectSubstrate::ids_with_module`（读该模块的稠密表，再过滤 `EntityStore::is_walkable`），`EntityStore::ids_with_module` 的整表过滤删除，`UpdateCtx::own_entity_ids` 同入口；`debug_check_module_rows` 增两条一致性断言（`members.mask` == `entity.modules.bits()`、每个成员有实体且带位）。回归 `module_rows_tests.rs` 第 15 条（逆序安装后仍按 id 升序、卸载与删除后仍稠密）；反向验证注掉 `install_miner_row` 的 `rows.members.note` 即失败；core lib 9468、app 2645。 |
| 2026-11-30 | **E44 落地（§2.5.1 行搬家）**：`miner` 从 `GameEntity::miner: Option<Box<Miner>>` 搬进 `module_rows::ModuleRows::miner: ModulePool<Miner>`，`MinerStore` 类型、`ObjectSubstrate::miner_store` 字段与每帧 `sync_miner_store` 双轨退役（行随 substrate 存档，读档 renote 补位）；owner `miner` / `miner_mut` / `install_miner` / `install_miner_for_test`（app 经 `substrate_mut_for_test`）；`install_miner_row`（`src/sim/module_rows.rs:1416`）唯一写行+位，`hash_miner`（`:1436`）无行折叠 `0u8`、有行 `1u8` + kind/cargo/reserved/unload/harvesting；`BuiltinModule::Miner` 探针改位探测，`type_declared` 的 Miner 臂保留为类型门；SDK `miner.status` 与 `ReleaseCtx::remove_miner` 走行；sprite atlas 的 harvest-overlay 谓词加 `miner_of` 闭包（render 侧传入）；回归 `module_rows_tests.rs` 第 14 条（反向验证注掉 `note_module` 必失败）；core lib 9463、app 2645。 |
| 2026-11-30 | **E43 落地（§2.5.1 行搬家）**：`disguise` 从 `GameEntity::Seldom` 搬进 `module_rows::ModuleRows::disguise: ModulePool<DisguiseRuntime>`（`+0x1D8` flag、`+0x1EC/+0x1F4` reveal 对、worn type/house、blink timer）；owner `disguise`/`disguise_mut(id, frame)`（无行时建 `DisguiseRuntime::new(frame)`）/`install_disguise`/`install_disguise_for_test`/`disguise_row_mut`（构造期 perma_disguise 与 Ares sides_disguise）；`install_disguise_row`（`src/sim/module_rows.rs:1377`）唯一写行+位，`hash_disguise`（:1395）None→`0u8`；`BuiltinModule::Disguise` 改安装探针（`type_declared`→`None`，行由首次 disguise 写创建）；基线 bridge `0xE0EC_0381_62D7_CC39`、slice6 `0xAC86_83B1_CED2_01A8`（旧 `0x0D31_C373_DA29_2EB6`/`0x3A0E_D950_8413_8E77`）；回归 `module_rows_tests.rs` 第 13 条（反向验证 :673）；core lib 9463、app 2645。 |
| 2026-11-30 | **E42 落地（§2.5.1 行搬家）**：`spawn_manager` 从 `GameEntity` 的 `Option<Box<SpawnManagerState>>` 搬进 `module_rows::ModulePool<SpawnManagerState>`；owner 移进 `ObjectSubstrate`（`spawn_manager` / `spawn_manager_mut`（写前记 touch）/ `install_spawn_manager` / `entity_and_spawn_manager_mut`（Assign_Target 的跨实体写集）与测试门），`install_spawn_manager_row` 是唯一「写行 + 写位」路径；`hash_spawn_manager` 用旧折叠的 `1u8` tag 保持世界哈希字节序；`init_spawn_manager` 改返回 `Option<SpawnManagerState>`（去 `Box`），构造期经行函数安装；伤害夹具加 `FixtureInstall::Spawn`，静息、过期监听器、Assign_Target 与 app 观测参数化；闸门查行，回归含反向验证；全量 core lib 9462 passed / 0 failed |
| 2026-11-30 | **E41 落地（§2.5.1 行搬家）**：`cloak` 从 `GameEntity` 的 `Option<Box<CloakRuntime>>` 搬进 `module_rows::ModulePool<CloakRuntime>`；owner 移进 `ObjectSubstrate`（`cloak` / `cloak_mut` / `install_cloak` / `install_cloak_if_absent` 与测试门），`install_cloak_row` 是唯一「写行 + 写位」路径；`hash_cloak` 用旧折叠的 `1u8` tag 保持世界哈希字节序；`FixtureInstall::Cloak` 与跟踪变体夹具，静息、PIE、威胁链与拾取参数化；闸门查行，回归含反向验证；全量 core lib 9461 passed / 0 failed |
| 2026-11-30 | **E40 落地（§2.5.1 行搬家）**：`slave_manager` 从 `GameEntity` 的 `Option<Box<SlaveManager>>` 搬进 `module_rows::ModulePool<SlaveManager>`；owner 移进 `ObjectSubstrate`（`slave_manager` / `slave_manager_mut` / `take_slave_manager` / `install_slave_manager` 与测试门），`install_slave_manager_row` 是唯一「写行 + 写位」路径；`hash_slave_manager` 用旧折叠的 `b"slave-manager-v209"` 保持世界哈希字节序；伤害夹具加 `FixtureInstall::Slave`，静息、采掘查询与寻路适配器参数化；闸门查行，回归含反向验证；全量 core lib 9460 passed / 0 failed |
| 2026-11-30 | **E39 落地（§2.5.1 行搬家）**：`capture_manager` 从 `GameEntity` 的 `Option<Box<CaptureManagerState>>` 搬进 `module_rows::ModulePool<CaptureManagerState>`；owner 移进 `ObjectSubstrate`（`capture_manager` / `capture_manager_mut`（写前记 touch）/ `install_capture_manager` 与测试门），`install_capture_manager_row` 是唯一「写行 + 写位」路径；`hash_capture_manager` 用旧折叠的 `3u8` tag 保持世界哈希字节序；伤害夹具末参改 `&[FixtureInstall]`（9 处 `&[]` 零改动），静息、PIP 与过期监听器参数化；闸门查行，回归含反向验证；全量 core lib 9459 passed / 0 failed |
| 2026-11-30 | **E38 落地（§2.5.1 行搬家）**：`bomb` 从 `GameEntity` 的 `Option<Box<Bomb>>` 搬进 `module_rows::ModulePool<Bomb>`；owner 移进 `ObjectSubstrate`（`bomb` / `bomb_ids` / `bomb_mut` / `install_bomb` / `take_bomb` / 测试门），`install_bomb_row` 是唯一「写行 + 写位」路径；`carried_bombs` 由槽位序改回编号序，静息判据、DETONATE 主语与 Ivan 拒绝参数化；`hash_bomb` 保持世界哈希字节序，闸门查行，回归含反向验证；全量 core lib 9458 passed / 0 failed |
| 2026-11-29 | **E37 落地（§2.5.1 行搬家）**：`invulnerability` 从 `GameEntity` 字段搬进 `module_rows::ModulePool<InvulnerabilityState>`；owner 移进 `ObjectSubstrate`（`invulnerability` / `_mut` / `install` / `invulnerability_or_insert` / 测试门），`install_invulnerability_row` 是唯一「写行 + 写位」路径且 `install_invulnerability` 拆借用委托它；伤害门与超武改读行，`commit_damage_events` 增第 17 参 `curtains`（`with_world` 搬家坑）；`hash_invulnerability` 保持世界哈希字节序，闸门查行，回归含反向验证；全量 core lib 9457 passed / 0 failed |
| 2026-11-29 | **E36 落地（§2.5.1 行搬家）**：`rocking` 从 `GameEntity` 字段搬进 `module_rows::ModulePool<RockingState>`；懒物化 `rocking_or_insert` 建行即记位，`update_rocking` 是 `RockingUpdate70B570` 一访的宿主（调用方不再持状态副本），`restore_after_snapshot_load` 读档后 `renote_moved_module_bits` 补位；app 侧 `RenderPose::read` 增 rocking 参、`ObjectRecord::of_test_in_with_rocking` 先装行再让 frame 算 record（事后盖章会漏算 `hover_draw_slope`）；`hash_rocking` 保持世界哈希字节序，闸门查行，回归含反向验证；全量 core lib 9456 passed / 0 failed |
| 2026-11-29 | **E35 落地（§2.5.1 行搬家）**：`low_bridge_tube_state` 从 `GameEntity` 字段搬进 `module_rows::ModulePool<LowBridgeTubeMovementState>`；owner 移进 `ObjectSubstrate`（`low_bridge_tube` / 带符号门的 `active_tube` / `install` / `retire`，另有 app 测试门 `install_..._for_test`），`install_low_bridge_tube_row` 是唯一「写行 + 写位」路径；纯函数与布尔判据改为显式传 `tube` / `in_tube`，`defer_path_search` 收 `&ObjectSubstrate`；`hash_low_bridge_tube` 保持世界哈希字节序，闸门查行，回归含反向验证；全量 core lib 9455 passed / 0 failed |
| 2026-11-29 | **E34 落地（§2.5.1 行搬家）**：`damage_fires` 从 `GameEntity` 的 `Sparse<DamageFires>` 搬进 `module_rows::ModulePool<DamageFires>`；懒安装 `damage_fires_or_insert` 在同一次调用里建行 + 记位，`forget_module_rows` 清行、`renote_moved_module_bits` 读档补位；`hash_damage_fires` 保持世界哈希字节序，闸门查行，回归含反向验证；全量 core lib 9454 passed / 0 failed |
| 2026-11-29 | **E33 落地（§2.5.4 更新顺序冻结）**：`plan_update_order` 的 builtin 段显式按编号排序 + 编号连续性 `debug_assert`（`module_assembly.rs:272`），外部包只按锚点插入；契约「改序 = 改 replay 链与联机 digest」入 doc；pin 回归读作 builtin 子序列恒为 `0..19` 且包插在锚点后，反向改序触发断言；`sim::module_assembly::` 14 passed |
| 2026-11-29 | **E32 落地（§2.5.1 行搬家）**：`voxel_recoil` 从 `GameEntity` 字段 / `game_entity/voxel_recoil.rs` 搬进 `module_rows::ModulePool<VoxelRecoil>`；`install_voxel_recoil_row` 是构造期与 store 共用的唯一「写行 + 写位」路径，`InstallCtx` 与 `install_techno_components` 增 `module_rows`；`world_fire` / `common_body` / `building_missile` / `quiet_units` / app pose 改读行，释放漏斗 `forget_module_rows`；回归 3 条（含反向验证），全量 core lib 9452 passed / 0 failed，check Finished |
| 2026-11-29 | **E31 落地（§2.5.1 行搬家）**：Ares 的 SuperWeapon(+0xA0)/SuperTarget(+0xA4) 合并成 `module_rows::AresSuperRow`，`GameEntity` 字段与四个方法删除、owner 移进 `ObjectSubstrate`；`validate_ares_compatibility` 改读 row；哈希/探针/闸门同改；新增 `renote_moved_module_bits` 修「读档重盖章只用类型声明」的位 0 行 1 缺口（E30 同步受益）；回归四段断言，全量 core lib 9451 passed / 0 failed（尺寸基线随字段删除通过），check Finished |
| 2026-11-29 | **E30 落地（§2.5.1 行搬家）**：`behind_anim` 从 `GameEntity` 字段搬进 `module_rows::ModuleRows` 的 `ModulePool<AnimId>`（`ModulePool` 手写 serde，只写 id 序），读写经 substrate owner 并记 `BehindAnim` 位；`behind_indicator.rs` 删除；回归 `a_behind_anim_row_and_its_bit_move_together`，techno_ai 221 / anim_class 101 / world_hash 54 passed |
| 2026-11-29 | **E28 落地（§2.5.5 授予即记位）**：foot tube 的两条安装路径与两处清零点改走 `GameEntity::install_low_bridge_tube` / `retire_low_bridge_tube`（`src/sim/movement/tube_movement.rs`），装行记 `LowBridgeTube` 位、清行清位；回归 `a_tube_entry_records_the_low_bridge_tube_module_bit`（撤回修复即失败），tube_movement 10 passed |
| 2026-11-29 | **E29 落地（按终审报告修正）**：位写入收成 stamp 的 `sync_module_bits` 与安装器的 `GameEntity::note_module`（Phobos 幕布拷贝同路）；`begin_release` 返回 `ReleaseStart` 三值，重入不再重跑钩子；`ids_with_module` 只认 `Alive`；digest 折叠大小写（parts 保留原名）并新增折叠用例；`remove` 收窄后 app 侧四处测试改走 `remove_for_test`；修正 disguise / behind_anim / miner 行号与 `ModuleAssembly` / hash 口径 |
| 2026-11-29 | **E27 落地（§2.5.5 授予即记位）**：`apply_invulnerability` 改走 `GameEntity::install_invulnerability`（记 `Invulnerability` 位，curtain 行随实体存活）、`set_ares_super_weapon` / `attach_ares_super_target` 记 `AresSuper` 位、`retain_behind_anim` / `expire_behind_anim` / `take_behind_anim` 记/清 `BehindAnim` 位；回归 3 条，invulnerability 7 passed、game_entity 93 passed、check Finished、全量 9448 passed / 1 基线 |
| 2026-11-29 | **E26 落地（§2.5.5 授予即记位）**：cloak 的两个安装点改走 `GameEntity::install_cloak` / `install_cloak_if_absent`，装行同时记 `Cloak` 位；回归 `a_constructor_cloak_row_carries_its_module_bit`（撤回修复即失败），world_spawn 59 passed、全量 9451 passed / 1 基线、check Finished |
| 2026-11-29 | **E25 审计修正（§2.5.1/§2.5.3/§2.5.4，按 design-auditor-8 报告）**：`ids_with_module` 的 doc 改准为「按位过滤整张表，O(全部实体)」并收 `pub(crate)`；`UpdateCtx::ids_with_module(module)` 换成 `own_entity_ids() -> Option<Vec<u64>>`（只能问自己，步外 `None`）；`run_update` 钩子后 `leave_module()`（身份属步骤，批末为 `None`）；`ReleaseCtx` 对称获得 `module()` 与进入/清空（新回归 `a_release_step_knows_its_module_and_forgets_it_after`）；`disguise` 构造行修正为 `src/sim/game_entity.rs:2006`，探针/闸门 doc 写清容器字段与盖章时机两处缺口。验证：`sim::sdk_tests::` 16 passed、`sim::world::lifecycle::` 14 passed、`check -p vera20k --lib --bins` Finished、全量 core lib 9450 passed / 1 基线 |
| 2026-11-29 | **E24 审计发现（§2.5.5 安装探针不统一）**：`disguise` 的容器字段由构造无条件填充，探针答「字段在不在」而非「装没装」；尝试在 `sync_module_bits` 加通用「探针 ⊆ 声明」断言，42 个 `world_spawn` 测试以 `entity 1 carries disguise state without its declaration bit` 失败后撤回；闸门仍是「位 ⊆ 本局表」+ miner 行方向，`sync_bits` doc 与 §2.5.4 记录结论 |
| 2026-11-29 | **E23 落地（§2.5.1 位图行走）**：`EntityStore::ids_with_module`（升序、只看声明）与 `UpdateCtx` 的链行身份（`module()` / `ids_with_module`，由 `run_update` 在每行钩子前设好）；模块一次 update 只走自己的对象，行不参与判断；回归 1 条，`sim::sdk_tests::` 15 passed；全量 core lib 9449 passed / 1 基线（`GameEntity is 1216 bytes` 上限 1208），`check -p vera20k --lib --bins` Finished |
| 2026-11-29 | **E22 落地（审计修正，按 design-auditor-7）**：`install_techno_components` 改收 `&ModuleAssembly`（表与目录必须是同一份装配，5 个调用点）；`declared_chain` 遇到链上缺行时返回 `UpdatePlanError::MissingCatalogRow`，不再在 release 下静默丢包；新增 `an_external_entry_is_a_legal_anchor`（外部 entry 当 `Update.After` 走 `from_rules`）；`sdk` 三处「registration order」注释改链序、`rules/external_module.rs` 的 `after` 说明改「本局表里的模块名」；`docs/spawn.md` 的 `modules` 段改为「只带名字、顺序由锚点/优先级决定」；Plan §2.4.1d 的 hash 顺序改为 release 行在 update 行之前（与代码一致）、§2.5.4 的锚点措辞与测试名/计数、§2.5.3 的 `begin_release` 与 `release_entity` 分工；`sim::module_assembly::` 13 passed、全量 core lib 9448 passed / 1 基线、`check` Finished |
| 2026-11-29 | **E21 落地（§2.5.4 阶段名词表冻结）**：阶段 = builtin 模块名，`Update.After` 锚本局表的模块名（大小写折叠）；三个回归钉住 20 个名字、大小写折叠与「外部 entry 也是合法锚点」，`sim::module_assembly::` 13 passed；顺带清掉两处过期 `#[allow(dead_code)]`（`CatalogModule::kind` 已被更新链读取、`ObjectSubstrate::miner_store_mut` 无调用者已删）；§2.5.6 第 1 条按此定案 |
| 2026-11-29 | **E20 落地（审计修正）**：cloak 门退回探针（实体级授予）、位 API 收 `pub(crate)`、闸门措辞限定 miner 侧表、E19 测试改为只经生产盖章、文档计数与三态修正；18 passed / 全量 9445 / check Finished |
| 2026-11-29 | **E19 落地（§2.5.5 三个管理器的类型门）**：`spawn` ← `Spawns=`+`SpawnsNumber>0`、`slave` ← `Enslaves=`、`bomb` ← 四类 Techno；`capture`（缺 rules）与 `cloak`（安装含实体级授予）留在安装探针；回归 1 条，`sim::game_entity::external_modules::` 18 通过 |
| 2026-11-29 | **E18 落地（审计修正）**：模块索引构造加界、注册表不变量升为 release 断言、名序大小写折叠、`remove` 收可见性并收紧释放回落、释放中槽位拒绝复活、同名不同 claims 的读档拒绝单独命名、shield 的 claims 跨构建一致 |
| 2026-11-29 | **E17 落地（审计修正）**：声明合并只剩 `upsert` 一个 owner（重复 entry 改为后层覆盖，模式改锚在对局里生效）、合成 INI 的文档、`api_snapshot` 注释改链序、init 安装去掉静默默认、`PoolHandle` 仅测试可见、Plan 状态图去掉 Vacant |
| 2026-11-29 | **E16 落地（§2.5.4 模式 INI 分层）**：`ExternalModuleCatalog::layered_over` 按 entry 名叠加（后层改锚、新 entry 追加），`ProcessAssets::match_module_chain` 把选中模式 INI 叠在 rules 根之上，digest 与每个 mode 的 parts 都走它；回归 2 条，全量 9441 通过 / 1 基线 |
| 2026-11-29 | **E15 落地（审计修正）**：begin_release 的返回值成为跑钩子的前提（Released 不重跑）、miner 行只由钩子删除、删除不可达的 `SlotState::Vacant`、`ApiSnapshot` 混 release 行而非计数、`ModulePool` 句柄 API 仅测试可见、miner 回归改走真实删除漏斗 |
| 2026-11-29 | **E14 落地（§2.5.3 首个 release 钩子消费者）**：miner 的 `register_miner_sdk` 认领 `LifecycleCaps::release(release_miner)`，钩子在实体仍 `Releasing` 时删掉 `MinerStore` 行，每帧 `sync_miner_store` 退为读档兜底；回归 `the_miner_module_releases_its_row_through_the_sdk_hook`，`sim::miner::` 29 通过 |
| 2026-11-29 | **E13 落地（§2.5.3 上下文收窄）**：`UpdateCtx` / `ReleaseCtx` 的 substrate 私有化，模块只能经 `new` 构造与 `frame()` / `stable_id()` / `miner_store()` 访问器取值，不再整块拿到 `&mut ObjectSubstrate` |
| 2026-11-29 | **E12 落地（§2.5.3 模块 release 钩子）**：SDK 新增 `ReleaseHook` / `ReleaseCtx` / `LifecycleCaps::release`，`LifecycleTable.release` 行与 update 行同链序排序，`SdkTables::run_release` 逐行经 `isolate_extension` 调用（panic 不中断、返回尝试数），生产调用点在 `finalize_and_remove_common` 的 `begin_release` 之后；`ApiSnapshot::release_hooks` 进 hash。2 条回归，`sim::sdk_tests::` 14 通过 |
| 2026-11-29 | **E11 落地（审计修正）**：位只认本局 catalog（构造 / 类型转换 / 读档 / 换表四处盖章，换表后重盖章）、闸门双向（写点 subset + 帧末行与位）、`GameEntity.modules` 收 `pub(crate)`、`release_entity` 只接受 `Releasing`；链序测试改走 `merge_claims_in_order` 并新增锚点顺序测试；修正「注册序」与 `Update.After=BombList` 的失真表述 |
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
| 2026-11-28 | §2.4 / ModuleTrail-proposal v2：MCP 式宣称；硬钩子仅 construction+update；CallTable+Manager；受控注册非任意反射 |
| 2026-11-28 | §2.4 扩写为共识目标态：INI 冷路径+Entry；Any 热路由；**Manager 接替更新/寿命主语**（收口 L8）；相对远端 main 取舍；切片 P6/P7 |
| 2026-11-28 | SDK 冷注册/热路由核心落地（`sim/sdk.rs`）：`ModuleRegistrar` + `LifecycleTable`/`CallTable`/`ManagerTable`（M0）；Ares/Phobos 构造钩子迁 `lifecycle.construction`；master_frame update 批占位（M3）；Miner Manager 入 ManagerTable（M4 起步） |
| 2026-11-28 | P1 切片 2 落地：读取方全量迁 `MinerStore`（miner_system/ore 交付、refinery dock、pip/damage、world_hash、presentation/telemetry、mission/commands）；测试 fixture 补 store 镜像；core 9385/9386、client 4449/4451 通过（余 2 失败均为基线预存：GameEntity 尺寸上限、csf panic pin / ui→render 依赖边） |
| 2026-11-28 | 定案更正：callee=名字+函数指针（不涉 Any/downcast）；管理器无状态、状态在 store；死亡改为引擎死亡 phase 表，取消 `Module::on_uninit`；Ares 暂留 builtin；builtin 固定编号 + external 由 INI 定序并进 digest/存档；调度主权定为 module-major（逐帧等价不再作验收） |
| 2026-11-28 | **M1 落地**：删 `external_entries()` 手写 fn 表 → `register_packs` 单一汇聚入口；Ares / `phobos_attach_effect` / `shield` 三个 pack 在所有构建里都声明自己的行（`shield` 无 `phobos` 时为探针恒 false 的空行），构建分支只在 pack 自己的文件里；模块是否 live 只由游戏数据决定；新增回归测试 `every_linked_pack_is_declared_in_every_build`（无 phobos 时该测试在旧代码上失败） |
| 2026-11-28 | **M2 落地**：`sim/sdk/` 目录化（`mod` + 只读 `reflection` + `store_set`）；`CallEntry = 名字 + 函数指针`，`CallArgs { entity }`；注册错误全走 `Result`；试点 `miner.status`（`Simulation::miner_status` 供 app 取数）；删 `ManagerTable`/`ManagerPayload`/`CallAbi`/`MinerManagerHandle`；`sim::sdk_tests` 6 项通过 |
| 2026-11-28 | **M3 占位落地**：`LifecycleTable.update` 改为每模块一行 `UpdateSlot { module, name, hook: Option<UpdateHook> }`（23 行，按 catalog 序）；`run_update` 跳过未认领行；批移到 `commit_native_frame` 之前、pending-delete 之前；`sdk_tests` 新增 2 项（9 项通过） |
| 2026-11-28 | **模块身份定案（§2.5.5）**：编号 = 位图位号 = 表下标；builtin 用 `#[repr(u8)]` 判别值（只能追加、不复用）；external = `BUILTIN_COUNT + 规范序`（INI 只声明集合，编号与更新顺序解耦）；位宽 `u64` 上限 64、超限拒开局；存档只存 entry 清单 + 哈希，缺模块拒开局、禁止按位补 0；位 1 行 0 合法、位 0 行 1 禁止 |
| 2026-11-28 | **E2 落地（§2.5.5 位 = 声明 + 闸门）**：`declared_bits(object, entity)`；位在构造末尾（`ctx.obj`）与类型转换（`destination`）盖章；7 个模块走类型门（miner / locomotor / infantry / building / ammo / voxel_recoil / disguise），`locomotor` 判据收进 `ObjectType::declares_locomotor`；`debug_check_module_rows` 帧末查「行有实体、实体有位」，4 条回归测试；全量 core lib 9404 通过 / 1 基线 |
| 2026-11-28 | **E3 落地（§2.5.5 存档只存清单 + 哈希）**：`GameEntity.modules` 改 `#[serde(skip, default)]`，位不上盘；信封新增 `SavedModuleManifest { entries, hash }`（取自 `ApiSnapshot` 同名序与 hash）；`deserialize_admitted` 不等即 `SnapshotError::ModuleManifestMismatch { missing, extra, .. }` 点名拒绝，`GameSnapshotHeader::is_compatible` 同步；`rebuild_caches_after_load` 末尾 `restamp_module_bits(rules)` 按已绑定 rules 重算位（跨 interner 夹具走 `try_resolve`）；线格式变化由 `snapshot_layout` 自动换号；3 条回归测试，`sim::snapshot::` 116 通过，全量 core lib 9409 通过 / 1 基线 |
| 2026-11-29 | **E10 落地（§2.5.1 稠密模块池）**：`ModulePool<T>`（稠密槽位 + 编号→(槽位,代数) 表 + 空闲表）、`PoolHandle` 过期即 `None`；`MinerStore` 迁入池，对外 API 与存档权威不变；3 条池回归 + miner 28 + snapshot 116，全量 9435 通过 / 1 基线 |
| 2026-11-29 | **E9 落地（§2.5.3 释放状态机 + 消费式句柄 + 隔离层）**：`EntityStore` 的 `SlotState`/`states` 与 `EntityRelease` 消费式句柄（唯一终点 `into_entity`，Drop 只断言与记日志）；`finalize_and_remove_common` 开头 `begin_release`、删除尾走句柄；`src/sim/world/release.rs` 的 `isolate_extension` 用 `catch_unwind` 隔离 phobos 两步；5 条回归测试，全量 9432 通过 / 1 基线 |
| 2026-11-29 | **E8 落地（app 安装每局装配）**：`install_module_assembly` 返回公开 `sim::world::ModuleAssemblyRefusal`（结构化错误仍 pub(crate)）；`src/app/loading/init.rs` 交付 `MapLoadResult` 前安装、拒绝即加载失败；`src/app/persistence/mod.rs` 在 `restore_player_world` 后安装、新变体 `PreparedLoadError::ModuleAssembly(String)`，`src/app/persistence/commands.rs` 日志收录；sim 9 passed、app persistence 137 passed、check Finished |
| 2026-11-29 | **E7 落地（§2.5.4 链进 rules 协议）**：`multiplayer_rules_digest` 读选中的 rules 根 `[ExternalModules]` 声明，经 `declared_module_chain` 得链名序，非空时写 `"module chain\0"` 段（entry + 0 + 锚点 + 0），无声明不写字节；`RulesParts` 新增 `modules`（空则省略，`VERSION` 仍 1，受 8192 上限裁剪）；3 条回归测试；锚点词表仍是模块名、app 尚无安装调用点 |
| 2026-11-29 | **E6 落地（§2.5.4 更新链 + 构造走每局表）**：`plan_update_order` 按锚点/priority 生成链（未知锚点与成环各有错误并一次报全），`tables_for_catalog_ordered` 据此重排 update 行，`run_update` 行序 = 链序；构造期 `install_techno_components` 收 `&SdkTables`，5 处调用点传本局实例；4 条回归测试；锚点词表仍是模块名、digest 未接 |
| 2026-11-28 | **E5b 落地（§2.5.4 每局装配实例）**：`ModuleAssembly`（catalog + SDK 表）随 rules 构建，`tables_for_catalog` 从进程单例拆出；`Simulation.module_assembly` 用 `OnceLock<Arc<_>>` 不存盘，`install_module_assembly` 开局一次；帧末 update 批与 `miner_status` 改用实例；3 条回归测试 |
| 2026-11-28 | **E5 落地（§2.5.5 rules 侧外部模块声明）**：`src/rules/external_module.rs` 读每个带 `Entry=` 的段（`Entry` / `Name` / `Update.After` / `Update.Priority`，全走原生 reader），`ExternalModuleCatalog { decls, rejected }` 挂在 `RuleSet::external_modules()`；重复 entry 折叠大小写后拒绝并保留第一份；编号仍归 catalog（external = `BUILTIN_COUNT + 名序 rank`）；3 条经 `RuleSet::from_ini` 的回归测试；接进每局表与 digest 未做 |
| 2026-11-28 | **E4 落地（§2.5.5 表按声明集合构建）**：`EXTERNAL_PACKS`（entry → 注册函数，编译期闭集）与 `build_catalog_with(&[entry])`；未链接 / 重复 entry 报 `CatalogError::UnknownPack` / `DuplicatePack` 并汇总；`build_catalog()` 用 `default_external_declarations()`；3 条回归测试（子集装配、未知包点名、重复包），catalog 测试 13 通过；INI 读取与每局实例未做 |
| 2026-11-28 | **E1 落地（§2.5.5 编号契约）**：`BuiltinModule`（`#[repr(u8)]` + 显式判别值 + `ALL`/`name`/`index`）与 `BUILTIN_MODULE_COUNT`；`ModuleRegistry::register`（按调用序分配）删除 → `from_rows`；catalog 两段式（声明收集 → `finish` 编号+校验），错误汇总 `CatalogErrors`，external = `BUILTIN_COUNT + 名序 rank`；`external_modules_tests` 5 条通过 |
| 2026-11-28 | **ApiSnapshot 落地（§2.4.1d）**：`sim/sdk/api_snapshot.rs` 冻结投影（`modules` / `capabilities` / `update_rows` / `hash`），hash 口径写死为 FNV-1a 64（模块行 → 能力行 → 构造钩子数 → 更新行）；`SdkTables::snapshot()` 只读；`sdk_tests` 11 项通过 |
| 2026-11-28 | **设计定案（§2.5）**：一个模块一个池（否决「一实体一簇」）；从属实体是关系不是新种类（附庸 vs 从属，四条升级门槛，编号必须确定）；释放自实现且不允许失败（状态机 + 消费式句柄，`Drop` 只回收内存 + debug 断言，级联后序/迭代/幂等）；builtin 按原版阶段显式化、external 用 `Update.After`/`Priority` 插入并进 digest |
