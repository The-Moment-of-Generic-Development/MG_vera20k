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

今日尚未拆 `uninit_with_context`；`entity_layout` 里也只有 `ModuleIndex`/`ModuleRegistry`/`ModuleBits`，没有 `destroy_contract`/`Presence`/`CapabilityBits`（Plan 早前称「骨架占位」不实）。这张表必须等各 store 就位后才写。释放不允许失败、状态机、消费式句柄与级联顺序见 §2.5.3。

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

`LifecycleTable.update` 从「被认领的钩子列表」改成「每个 catalog 模块一行」：`UpdateSlot { module, name, hook: Option<UpdateHook> }`，按 catalog 注册序排列。模块在自己的 `sdk_register` 里用 `reg.lifecycle(LifecycleCaps::update(hook))` 认领本行；没认领的模块保留 `hook: None` 的占位行。

- **位置**：批从 pending-delete 之后移到 `commit_native_frame` 之前。钩子看到的是本帧活集，不会碰到帧末死亡清扫已移除的实体；帧序仍是 N 之内（提交前）。
- **驱动**：`run_update` 只跑认领过的行并返回实际条数；占位行不产生间接调用。没有模块认领时整批只付一次 `claimed_updates()` 检查。
- **顺序**：模块的位置只由 catalog 序决定，不取决于它今天有没有 claim；把占位换成真钩子不改注册顺序。
- **回归测试**：`sdk_tests::every_catalog_module_owns_an_update_slot`（23 行、同序、当前全部未认领）；`run_update_runs_claimed_slots_and_skips_placeholders`（两个认领夹一个占位 → 只跑 2 条，序为注册序）。
- **边界**：`UpdateCtx` 仍把整个 `&mut ObjectSubstrate` 交给钩子（审计 A3 未解）；收窄视图随 M4 的管理器边界一起做。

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

- **不采用「一个实体一簇、所有字段挤在一起」**：那等于把今天的胖实体按块切，遍历时仍把用不到的字段拉进缓存。按模块分池后，一次 update 只扫装了这个模块的实体，工作集正比于该模块的实体数，不是 2 万。
- 池的形态固定为「稠密数组 + 编号→槽位的代数表」：槽位复用带代数（generation），过期句柄能被抓住；**不用裸指针、不做链表**。模块位集用位图 + 稠密侧表（装了的编号连续排一份），比链表少一次指针追逐。
- 从属实体的行按父**连续追加**分配：一身附着效果的子行落在相邻槽位，父遍历子时是顺序访问。
- 存档按编号写；槽位顺序不是权威，读档后重建。

#### 2.5.2 从属实体是关系，不是新种类

- 实体只有一种。**不新增 `EntityKind::Child`**，只新增「父 + 槽位」这条关系。所有系统只判断「有没有父」，不判断「是什么种类」——否则每个系统都要多一个分支。
- 两类子对象按门槛分：**附庸**（无独立编号、不能被选中/打死/单独存档，就是父模块里的一个小数组）与**从属实体**（有独立编号、进模块池、由父驱动更新与释放）。
- **升级门槛（四条全满足才升）**：能被单独选中 / 能被单独打死 / 要单独存读 / 会被别的系统按编号查到。缺一条就留成附庸。理由是成本：子实体要占编号、占池行、占存档、占同步；20k 单位各挂十个附着效果就是 20 万实体。
- 父子链接归**实体图**（`ParentIndex`），模块只读。子可以读父，**父不读子的内部字段**；要改父的状态走父的模块接口。
- 编号确定性：子编号要么由「父编号 + 槽位」推导，要么由确定的创建顺序分配；不能来自随机或哈希序。否则联机两边同场战斗编号错位，存档也读不回。
- 子更新的数据来源：父在自己的 update 里把必要数据（位置、朝向、目标）写进子行，子模块的 update 只扫子池，不回头扫父池——避免一个系统里跨两级池同时可变借用。

#### 2.5.3 释放协议：自实现、不允许失败

```text
槽位状态： Vacant → Alive → Releasing → Released → Vacant
```

- **释放不是 `Drop`。** `Drop` 拿不到世界、不能失败、不能等待、字段顺序由编译器定；把世界语义写进去，最后一定靠全局状态或 `unsafe` 取上下文。
- 取实体返回**消费式句柄**（`EntityMut`），唯一出路是 `release()`；漏调则借用结束后再也拿不到，下一次访问撞状态机报错。漏释放由状态机抓，不由 `Drop` 兜底。
- **`Drop` 只做两件事**：回收内存；debug 下断言「这个槽位确实已 release」。生产构建最多记一条日志，绝不做世界操作。
- **释放不允许失败（定案）**：每个模块的 release 内部只记错误、不 panic；外部插件的 release 用隔离层包住，炸了记下来继续下一个。整条链必然跑完，槽位落到 `Released`。不做「部分完成、下一帧收尾」的分步协议——RA2 的释放都是同步的，分步只会拉长半死窗口。
- **级联三条硬规则**：后序（先解链，再释放子，最后释放父；父的数据留到子释放完，因为子解挂要读父）；迭代（队列一层层来，不递归，防子生孙爆栈）；幂等（父子同帧进待删队列是常态，第二次进来什么都不做）。
- 封装只在**实体仓库边界**一层：模块内部的小结构照常用 `Drop`。判断标准一句话：这个东西的消失，外面有没有人需要知道？需要就走协议，不需要就交给 `Drop`。
- 与死亡 phase 表的关系：phase 表是**顺序**，释放协议是**机制**。每个 phase = 某个 store 的逆操作（从池里删行），phase 之间用队列串起级联；两者都要 golden trace 才能改顺序。

#### 2.5.4 调度顺序：builtin 按原版阶段显式化，external 按名插入

- **builtin 的顺序就是原版顺序**，不需 modder 理解，也不可配：构造侧已是 `INSTALL_PHASES` 的 17 条（每条带原生地址），更新侧以 `LOGIC_STEPS` 的 20 个阶段名为锚。第一件事是给这 20 个阶段**起稳定的名字**（今天只有枚举/函数名），名字进文档、进日志、进 golden trace。
- **external 用 INI 声明插入点**：

```ini
[external_module]
Name=MyShieldPack
Entry=vera_module_register
Update.After=BombList        ; 插在某个 builtin 阶段之后
Update.Priority=100          ; 同一锚点内的排序，小的先
```

  规则：先按锚点插进 builtin 链，锚点内按 priority，priority 相同按注册序（注册序 = INI 出现序，启动时定死；这决定的是**更新顺序**，模块编号另见 §2.5.5 的规范序）。没有 `Update.After` 的外部模块默认排在所有 builtin 之后。
- **启动时构造一条有序回调链**：每项 = {阶段名, 模块, 函数指针, 该模块的实体池}。帧内只走这条链，不再在驱动里点名任何模块。
- **每个模块只遍历装了自己的实体**（走位图/稠密侧表），不是「遍历全实体再问有没有这个模块」。
- 这条链进 `multiplayer_rules_digest`（顺序不同 = 结果不同）；存档只存模块清单，不存链——链在启动时按同一份 INI 重建。
- **跨模块依赖**仍走声明边 + 根管理器拓扑序（§2.4.2），不重入对方 update：同一 store 的 `&mut` 会撞。

#### 2.5.5 模块身份与位宽：编号 = 位图位号（2026-11-28 定案）

一句话：**编号 = 位图位号 = 表下标**，一处定义、三处共用。编号只表达身份，不表达顺序。

- **builtin 就是 `#[repr(u8)]` 的 enum 判别值**：`Miner = 0`、`Capture = 1` … 字面量写死，只能追加；禁止插队，禁止复用已删除的编号。今天 `ModuleIndex` 由 `BuiltinModules` 结构体字面量的书写顺序生成（`entity_layout::ModuleRegistry::register` 按调用序分配），中间插一行后面全体平移、老存档立刻错位——这是要消掉的第一处。
- **external 用规范序，不用 INI 书写序**：`index = BUILTIN_COUNT + rank(entry 规范名)`。INI 只声明「装了哪些」，不决定编号。理由是联机：同一份 INI 换个书写顺序就换编号 → 位图不同 → `state_hash` 不同 → 直接判不同步。**编号与更新顺序解耦**：更新顺序仍由 §2.5.4 的 `Update.After` / `Priority` / 注册序表达，两者互不影响。
- **位宽就是契约**：`ModuleBits(u64)` ⇒ 上限 64（今天 23 = 20 builtin + 3 pack，modder 剩 41）。超限在开局拒绝，不截断、不静默丢弃。扩宽成 `u128` 或 `[u64; 2]` 时存档不迁移，因为存档只存清单（下一条）。
- **存档与 manifest 存清单，不存位图**：存有序 entry 名清单 + 清单哈希；读档按同一套规则重建位图。缺 entry 拒开局并点名，**禁止「按位补 0」**——补 0 等于悄悄换了一套规则。
- **一致性闸门**：位 1 行 0 合法（声明了、本局没装）；位 0 行 1 **禁止**，store 有行必须有位，debug 下每次写与每帧各查一次。这是抓住「运行期偷偷挂模块」的唯一闸门——今天 `miner_system.rs:199` 与 `:668` 就在运行期写 `entity.miner = Some(...)`。
- 后果：编号与清单进 `multiplayer_rules_digest` 与 rules parts；外部模块增删或改序都改变 digest，老客户端被拒开局并说明差异。

#### 2.5.6 这套定案还缺什么（写在前面，别当已完成）

1. **builtin 阶段名清单**：20 个更新阶段的名字与「哪个模块接管哪一段」的映射表还没冻结。没有它，external 的 `Update.After` 只能锚在函数名上，改一次内核就废一批 mod。
2. **从属实体的上限与溢出**：一个父最多几个子、池满怎么办（拒绝还是扩容），未定。20 万子实体不是不可能。
3. **释放的顺序等价证明**：phase 表要能和今天 `uninit_with_context` 的手写序逐条对上，需要 golden trace（构造/释放各一条）。没有它，改顺序就是改行为。

## 3. 建议工作切片（实施顺序，可改）

| 阶段 | 内容 | 完成标准 | 状态 |
|------|------|----------|------|
| P0 | 冻结「核心态 vs 模块」清单；标出所有 `Option<Box<…>>` / Sparse 模块所有者 | 清单进本文或附录，评审通过 | **已建 catalog（§7 附录）** |
| P1 | 选 **一个** 模块做试点（建议 `Miner`：边界清晰、系统文件已在 `sim/miner`） | `Miner` 状态进 store；实体只留 bit（不再留字段）；Harvest 路径可走系统扫表（可双轨） | **进行中（切片 1 已落地）** |
| P2 | Constructor：试点模块安装迁到宣称/lifecycle.construction（不再靠 phase 内硬装为唯一扩展） | 矿车创建走注册面；驱动仍零点名 | 骨架就绪（catalog hook） |
| P3 | 推广到 Spawn/Capture/Cloak 等；缩短 install 瀑布；各模块升格 Manager | 瀑布行数显著下降；启用表可查询 | 待 P1 |
| P4 | EntityStore 存储形态 ADR（池化 / 稠密 / 仍 Box 的过渡） | 有书面取舍与基准 | 未开始 |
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
- [ ] Constructor 有单一入口文档化；`install_techno_components` 不再是唯一扩展点。  
- [ ] 文档与代码头注释不再谎称 ECS（或真做成表驱动后更新表述）。  
- [ ] 有基准：同场景下实体分配次数、模块工作集、Harvest 热路径是否从「全对象 match」变为「矿车集合」。  
- [ ] 加外部包无需改引擎 `external_entries` / 驱动业务源码（P6）。  
- [ ] 更新与释放主语落在 entity 根管理器 / 系统表序，而非单上帝 `uninit`（P7 / L8）；死亡由 phase 表表达，不引入模块级钩子。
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
| 2026-11-28 | **设计定案（§2.5）**：一个模块一个池（否决「一实体一簇」）；从属实体是关系不是新种类（附庸 vs 从属，四条升级门槛，编号必须确定）；释放自实现且不允许失败（状态机 + 消费式句柄，`Drop` 只回收内存 + debug 断言，级联后序/迭代/幂等）；builtin 按原版阶段显式化、external 用 `Update.After`/`Priority` 插入并进 digest |
