---
layout: default
title: 提案 — 模块能力宣称与调用表（MCP 式）
lang: zh-CN
---

# 提案：模块能力宣称（MCP 式）与双生命周期钩子

> 状态：提案 v2（2026-11-28）——相对 v1「钉死 ModuleTrail 槽位」的修正  
> 相关：[Plan.md](Plan.md) §2.4 · 现行：`sim/external_modules.rs`  
> 动机：引擎只冻结**注册入口 + 调用约定**；具体 API 由模块宣称后进入与 builtin 等价的 callee 表。

## 0. 对 v1 的修正

v1 把 `on_construct` / `on_uninit` / … 做成结构体固定字段 → **每加一种引擎可调能力都要改 SDK 布局**。这和「不改引擎可扩展」冲突。

v2 效法 MCP：

| MCP | 本引擎 |
|-----|--------|
| 固定 `initialize` / `tools/list` | 固定 **注册入口** |
| 服务端通告 tools 名与 schema | 模块通告 **能力清单**（名、约定、callee） |
| 客户端按名 `tools/call` | 引擎按名查 **调用表**，与 builtin 同级调度 |

**不**钉死业务 API 列表；**只**钉死：怎么注册、怎么调、生命周期最少要什么。

## 1. 引擎强制的只有两件事

相对原生周期，external 与引擎的**硬接口**仅：

| 钩子 | 何时 | 是否必须 |
|------|------|----------|
| **construction** | Techno 装配批（零售 phase 之后） | 参与构造则必须宣称；纯逻辑包可省略 |
| **update** | 帧内模块批（系统表序，Plan 目标态） | 有每帧逻辑则必须宣称；可省略 |

**死亡不是钩子。** 模块不接管生命周期：`World::destroy` 之后由引擎死亡 phase 表逐 store 卸行（与构造表对称），模块是函数式系统，随 entity 一起消失。所以本表不需要 `on_uninit`，v2 早期「生命周期硬钩子」的说法也不含死亡。

其余能力：

- 不进「引擎周期硬钩子」；
- 通过 **能力宣称** 进入调用表，供其它模块 / 日后脚本 / 宿主按名调用；
- 或不宣称——原生没人调你也无所谓。

查询与可变状态：走各模块自带的 **Manager**（见 §3），而不是引擎反射你的内部字段。

## 2. 固定注册入口（唯一要「发现」的符号）

```text
vera_module_register(reg: &mut ModuleRegistrar) -> Result<(), RegisterError>
```

或链接期等价：`inventory::submit` 一份「请调用我的 register」。

模块在 `register` **内部**通告：

```text
reg.lifecycle(LifecycleCaps {
    construction: Some(Hook { … }),  // 可选
    update:       Some(Hook { … }),  // 可选
});

reg.provide("shield.apply", callee, schema);   // 可选具名能力
reg.provide("ae.attach", …);

reg.manager(ManagerDesc { name: "shield", query_api: … });
```

引擎侧效果：

```text
LifecycleTable   construction[] / update[]     // 按宣称合并，定序
CallTable        name → Callee                 // 与 builtin 提供的名同一张表或并行域
ManagerTable     name → store 访问 + 查询/命令 fn   // 状态查询入口
```

之后驱动：

```text
零售 INSTALL_PHASES
→ LifecycleTable.construction（宣称序）
→ sync_module_bits

帧：
→ LifecycleTable.update（系统表序）
→ （其它系统照旧）

任意调用方：
→ CallTable.call("shield.apply", args)   // 约定好的 ABI，不是反射任意 pub fn
→ ManagerTable.query("shield.q", args)   // 登记的查询函数指针，不是管理器对象
```

## 3. 状态 store 与管理器（ManagerTable 登记什么）

**管理器无状态（定案）。** 状态在 `stable_id → State` 的 store 里；管理器是连续池化 entity 池上方的管理模块，负责按 entity 调度与生命周期，提供查询与命令。`MinerStore` 就是雏形：表是状态；`MinerManagerHandle` 这类「管理器句柄」不该存状态，也不该靠 downcast 取回类型。

| 规则 | 说明 |
|------|------|
| 有状态的模块 | **必须**有 store（id→状态）+ 查询函数；管理器描述登记进 `ManagerTable` |
| 无状态、纯函数 | 可以没有 store；也可以不 `provide` 任何具名 API |
| 管理器对象 | **不存在**。`ManagerTable` 存「名字 + store 访问 + 查询/命令函数指针」，不存 `Box<dyn Any>` |
| 引擎公开的查询面 | 后期 Manager 查询 API（Plan 中的表/系统）；v1 优先把 function API 的注册做对 |
| 身份 | builtin 固定编号（`#[repr(u8)]` 判别值；Ares 暂留 builtin）；external = `BUILTIN_COUNT + 规范序`，见 §3.4；进 digest 与存档 manifest |

将来若真要异构、有状态的管理器对象，正确做法是在注册点（`T` 已知）把它包成不透明函数指针，让类型恢复只发生在冷路径一次——而不是让热路径每次 downcast。

### 3.1 一个模块一个池（定案）

状态按模块分池：`MinerStore: id → MinerState`、`ShieldStore: id → ShieldState`……实体只留小核心与位集。**否决「一个实体一簇、所有字段挤在一起」**——那是把胖实体按块切，遍历时仍拉进用不到的字段。

- 池 = 稠密数组 + 编号→槽位的代数表（generation 抓过期句柄），不用裸指针、不做链表；模块位集用位图 + 稠密侧表。
- 从属实体的行按父连续追加，父遍历子时顺序访问。存档按编号写，槽位顺序不是权威。
- 一次 update 只扫装了这个模块的实体，工作集正比于该模块实体数。

### 3.2 从属实体是关系，不是新种类（定案）

RA2 的大量「附加」（附着效果、子机、奴隶、乘客、炮塔）统一成**从属实体**：同一套实体类型，多一条「父 + 槽位」关系，不新增 `EntityKind::Child`。

- 两类：**附庸**（无独立编号、不能选中/打死/单存，就是父模块里的小数组）与**从属实体**（独立编号、进模块池、由父驱动更新与释放）。
- 升级门槛四条全满足：能单独选中 / 能单独打死 / 要单独存读 / 会被别的系统按编号查到。
- 父子链接归实体图（`ParentIndex`），模块只读；子读父可以，父不读子的内部字段。
- 子编号必须可推导（父编号 + 槽位）或按确定的创建序分配，否则联机错位、存档读不回。
- 更新数据由父写进子行，子模块只扫子池，不跨两级池同时可变借用。

### 3.3 释放协议（定案：自实现、不允许失败）

```text
槽位状态： Vacant → Alive → Releasing → Released → Vacant
```

- 释放**不是** `Drop`：`Drop` 拿不到世界、不能失败、不能等待。取实体返回消费式句柄，唯一出路是 `release()`；漏释放由状态机在 debug 下断言抓住。
- `Drop` 只回收内存 + debug 断言；生产构建最多记日志，不做世界操作。封装只在实体仓库边界一层。
- **不允许失败**：模块 release 只记错误、不 panic；外部插件 release 走隔离层（catch 后继续）。整条链必然跑完，槽位落到 `Released`；不做分步收尾。
- 级联：后序（先解链 → 释放子 → 释放父，父数据留到子释放完）、迭代（队列，不递归）、幂等（父子同帧进待删队列是常态）。
- 死亡 phase 表是**顺序**，本协议是**机制**；两者都要 golden trace 才能改顺序。完整文本见 Plan §2.5。
### 3.4 模块编号与位宽（定案）

**编号 = 位图位号 = 表下标**，一处定义、三处共用；编号只表达身份，不表达顺序。

- builtin：`#[repr(u8)]` enum 判别值 + 显式字面量，只能追加；禁止插队，禁止复用已删除的编号。
- external：`index = BUILTIN_COUNT + rank(entry 规范名)`；INI 只声明集合，书写顺序不影响编号——否则同一份 INI 换个顺序就换 `state_hash`。编号与更新顺序（§2.5.4 的 `Update.After`/`Priority`）解耦。
- 位宽：`ModuleBits(u64)` ⇒ 上限 64；超限开局拒绝，不截断。扩宽（`u128` / `[u64; 2]`）时存档不迁移。
- 存档/manifest 只存有序 entry 清单 + 哈希，位图读档重建；缺 entry 拒开局并点名，不按位补 0。
- 闸门：位 1 行 0 合法（声明了、本局没装）；位 0 行 1 禁止（store 有行必须有位）。

## 4. 「可用 API」如何被发现

分清两层（v1 混淆点）：

### 4.1 发现「模块」——固定入口

引擎只检索注册入口（inventory / `dlsym("vera_module_register")` / Wasm 约定导出）。  
**不**扫对方 crate 里全部 `pub fn`。

### 4.2 发现「该模块有哪些 API」——宣称清单

入口执行时模块 **主动通告**；引擎写入 CallTable / LifecycleTable。  
查询「有哪些 API」= 读表（MCP `tools/list`），例如：

```text
CallTable.list() -> [
  { name: "shield.apply", schema: …, source: "phobos_shield" },
  { name: "miner.kind",   schema: …, source: "miner" },
]
```

新 API = 模块多一次 `provide`，**不必**改引擎结构体字段。  
引擎若要**自己调用**某能力：要么走生命周期钩子，要么走已文档化的稳定名（像 MCP 客户端只调它认识的 tool）——第三方互调靠名+schema。

### 4.3 两段式扩展（共识）：发现用宣称，调用用名字 + 函数指针

这是刻意的薄封装：冷路径把「谁提供什么」变成一张表，热路径只做按名取指针 + 直接调用。**不经过 `Any`，不做 downcast。**

```text
【冷路径 · 一次】INI 发现 → 加载工件 → 调入口拿宣称
  rules/mod 中 [external_module]（或等价节）
    name=…
    wasm=… / native=…          ; 工件路径，不是源码即时编译
    entry=vera_module_register ; 约定导出符号名
  → 加载 Wasm 或 cdylib（或链接期 inventory）
  → 调用入口函数，对方通告 lifecycle / provide / manager
  → 写入 CallTable / LifecycleTable / ManagerTable
  （麻烦集中在加载期；开局前完成）

【热路径 · 每帧/互调】
  update：LifecycleTable 调已登记的 update callee
  模块 ↔ Manager / 外部 ↔ 底层：
  → CallTable 按名取出纯函数指针，固定签名直调
  → 签名形如 fn(&mut StoreSet, &mut CallArgs)，不携带 dyn Any
  → 跨模块依赖走声明边 + 根管理器拓扑序，不重入对方 update
```

#### 冷路径与 INI（推荐）

复用现有 INI 层叠，例如：

```ini
[external_module]
Name=MyShieldPack
Wasm=modules/my_shield.wasm
; 或 Native=modules/my_shield.dll
Entry=vera_module_register
```

开发者侧：引用 SDK 提供的模板 `.rs`，实现入口、声明 API，**编译成 wasm/cdylib**（或静态链入）；运行时引擎只加载工件，不解析/JIT Rust 源码。

#### 不需要 JIT

| 做法 | 态度 |
|------|------|
| 加载已编译 Wasm，调用导出 `entry` | **要做**（wasmtime/wasmi：解释或 AOT，开局一次） |
| `dlopen` + `dlsym(Entry)` | **要做**（原生闭源包） |
| 对 `.rs` 做运行时 JIT 再 call 入口 | **不做**（确定性、安全、工具链、联机均不合适） |

「从对方获取声明」= **call 已加载模块的约定导出**，不是即时编译源码。

#### 热路径与函数指针

- 表项就是「名字 → `fn` 指针」；调用是一层间接跳转，可被分支预测，也不妨碍被调方内部内联。
- `Any`/`TypeId`/`downcast` 在这里没有位置：它们唯一的用处是「表里放异构且有状态的对象」，而管理器无状态、状态在 store，类型在注册期就已确定。
- 若某个调用点确实需要单态化，就在注册期生成具体类型的 `fn` 指针（`T` 已知），热路径仍只拿到指针。

| 手段 | 用在哪 |
|------|--------|
| INI `[external_module]` + 加载工件 + 入口 call | **冷路径发现与宣称** |
| CallTable 名字 → `fn` 指针 | **热路径** 模块互调与查询 |
| `Any` / `TypeId` / 每调用 downcast | **不做**（管理器无状态，无此需求） |
| 运行时 JIT `.rs` / 扫未宣称 `pub fn` | **不做** |

闭源：交付 wasm/dll + INI 节；只保证 Entry 与 API 规范。

结论：INI 发现 + 入口宣称解决冷路径；名字 + 函数指针解决热路径——完整 SDK，且开发者其余逻辑可直调引擎公开 API（经 store/规范面）。

## 5. Callee 约定（调用表项）

每条宣称至少含：

```text
name:        稳定字符串（建议 "module.op"）
source:      模块 id
kind:        Lifecycle | Provide
callee:      纯函数指针，固定签名（如 fn(&mut StoreSet, &mut CallArgs)）
abi:         （可选）元数据；v1 不冻结族
schema:      （可选）参数/返回描述，测试与 Wasm 对齐用
```

**abi 族暂时搁置（不作 v1 契约）：**

1. `LifecycleCtx` — `fn(&mut InstallCtx)` / `fn(&mut UpdateCtx)`（construction / update）  
2. `ManagerQuery` — 只读查询  
3. `ManagerCommand` — 有限命令（可选）  
4. （可选）`HostAction` — 与 Wasm Action 编号对齐的窄带

v1 只冻结 `kind` 与签名形状；`abi`/`schema` 是可选元数据，等真实第二个调用点再定族。加一个具体 `shield.apply` 不改引擎。

## 6. Builtin 如何等价

Builtin 也走同一套 CallTable / LifecycleTable（引擎启动时 `provide` 自己的名），或：

```text
Builtin 先注册 → External 宣称合并
同名：拒开局 / 分域（mod. / map.）——对齐 Wasm 来源规则
```

External 的 construction/update 与 builtin 的 miner 安装/每帧逻辑在调度器眼里都是 **表中的 callee**，不再是驱动里写死的函数名。

## 7. 分阶段

| 阶段 | 内容 |
|------|------|
| **M0** | 定 Registrar API + LifecycleCaps(construction, update) + CallTable 骨架；现有 `on_construct` 迁到 `lifecycle.construction` |
| **M1** | ✅ 已落地：删除 `external_entries` 匿名 fn 表，改 `register_packs` 单一汇聚入口；Ares / `phobos_attach_effect` / `shield` 三个 pack 都在所有构建里声明自己的行（`shield` 无 `phobos` 时是探针恒 false、无 SDK 声明的空行，索引与存档 bit 跨构建一致） |
| **M2** | ✅ 已落地：`provide` 具名能力 + `list`；试点 `miner.status`（`Callee::Query`） |
| **M3** | ✅ 占位落地：`LifecycleTable.update` 每模块一行 `UpdateSlot { module, name, hook: Option<UpdateHook> }`，`run_update` 跳过未认领行；批移到 `commit_native_frame` 之前、pending-delete 之前 |
| **M4** | Manager 契约文档化（无状态、状态在 store、`ManagerTable` 不存 `dyn Any`）；MinerStore 升格为正式 Manager；池布局与释放协议按 §3.1–§3.3，释放不允许失败 |
| **M5** | （可选）dylib 目录加载同一 `vera_module_register` |

当前进度（2026-11-28，M1 + M2 + M3 占位落地后）：

```mermaid
flowchart TD
    subgraph cold["冷路径（开局一次）"]
        CAT["catalog：builtin 20 + external 3"]
        REG["ModuleRegistrar<br/>lifecycle(caps) / provide(name, callee)"]
        CAT --> REG
        REG --> CLAIMS["ModuleClaims<br/>lifecycle / provides / errors"]
        CLAIMS --> MERGE["merge_claims → Result"]
    end
    subgraph tables["SdkTables（启动合并一次）"]
        LC["LifecycleTable<br/>construction: 3 条（Ares / attach_effect / shield，每个构建都登记）<br/>update: 23 行占位（每模块一行，全部未认领）"]
        CT["CallTable<br/>miner.status（Callee::Query）"]
    end
    MERGE --> LC
    MERGE --> CT
    CT --> Q["SdkTables::query(name, CallArgs, StoreSet)"]
    Q --> QF["fn(QueryCtx) -> CallResult<br/>QueryCtx = 只读 StoreSet + CallArgs"]
    QF --> RV["ReflectValue（只读；Any 只在 reflection.rs）"]
    RV --> API["Simulation::miner_status → app telemetry_capture"]
    LC --> FRAME["master_frame：run_update（23 行占位、0 认领；commit 之前）<br/>world_spawn：run_construction（17 原生 phase 之后）"]
    style CT fill:#cfe8cf
    style RV fill:#cfe8cf
    style FRAME fill:#f6e3b4
```

M1 已落地：catalog 的 pack 集合只剩 `register_packs` 一处，三个 pack 都声明自己的模块行——`phobos_attach_effect` 无条件声明（探针在无 `phobos` 时恒 false），`shield` 的实现随 `phobos` 编译、无该特性时声明空行（探针恒 false、无 SDK claim），所以模块索引与存档 bit 不随构建漂移；是否 live 只由游戏数据（`Shield.*` / `AttachEffect.AttachTypes`）决定。pack 本身是编译进二进制的 Rust 模块，所以「集合」由编译期决定；M5 的 dylib/工件加载才会让列表变成运行期自报。M4 未做：`ManagerTable` / `dyn Any` 已删除，待用 `reflection` 重建，并以 `MinerStore` 为第一个无状态管理器。

## 8. 明确拒绝

1. 钉死无限增长的 `ModuleTrail { on_foo, on_bar, … }` 字段表作为唯一扩展方式。  
2. 无宣称、靠扫符号/反射调用任意公开方法。  
3. 对局中热加载玩法模块。  
4. External 绕过 Manager 直接摸他模块私有存储（除非显式 provide）。

## 9. 与上游 Wasm

| | 本提案 | RFC 0001 |
|--|--------|----------|
| 角色 | 原生/动态模块 ↔ 引擎调度 | Guest 沙箱 ↔ 宿主 ABI |
| 相似点 | 宣称 → 按名调用 | tools/actions 按名 |
| 关系 | CallTable 可成为 Wasm `lookup` 的后端之一 | 不互相替代 |

## 10. 成功标准

- [ ] 新具名 API：只改模块内 `provide`，引擎 Registrar/CallTable **源码零改**。  
- [ ] 生命周期硬钩子仅 construction + update 两种；死亡由引擎 phase 表执行，不是钩子。  
- [x] `CallTable.list()` 可测；重名策略可测（`merge_claims` 返回 `DuplicateName`，不是 `assert!`）。  
- [ ] Builtin 与 External 在表中对称。  
- [ ] Miner/Shield 等状态经 Manager 可查。

## 11. 变更记录

| 日期 | 说明 |
|------|------|
| 2026-11-28 | v1：钉死 Trail 槽 + 唯一入口 |
| 2026-11-28 | **v2**：改 MCP 式宣称；硬钩子仅 construction/update；CallTable+Manager；拒任意反射，采受控注册 |
| 2026-11-28 | §4.3：两段式——冷路径宣称发现；热路径 Any/TypeId 薄路由 Manager；支撑闭源包与模块拆分解耦 |
| 2026-11-28 | 冷路径复用 INI `[external_module]`；明确不需要 JIT；Any 性能：一次 downcast 后直调 |
| 2026-11-28 | **v3 定案**：callee = 名字 + 纯函数指针，取消 Any/downcast；管理器无状态、状态在 store；死亡改为引擎 phase 表（无 `on_uninit`）；Ares 暂留 builtin；external 由 INI 定序并进 digest/manifest；调度 module-major |
| 2026-11-28 | **v4 定案（§3.1–§3.3）**：一个模块一个池（否决一实体一簇）；从属实体是关系不是新种类（附庸 vs 从属、四条升级门槛、编号确定性）；释放自实现且不允许失败（状态机 + 消费式句柄、`Drop` 只回收内存、级联后序/迭代/幂等）；builtin 阶段名显式化 + external `Update.After`/`Priority` 插入，链进 digest |
| 2026-11-28 | **M1 落地**：`external_entries()` 手写 fn 表删除，改 `register_packs` 单一汇聚；Ares / `phobos_attach_effect` / `shield` 在所有构建里同样 `declare_external_sdk`，注册面无 `cfg(feature = "phobos")`（构建分支只留在探针与 `on_construct` 内部）；模块是否 live 只由游戏数据决定 |
| 2026-11-28 | **M2 落地**：`sdk/` 目录（`mod`/只读 `reflection`/`store_set`）；`Callee::Query(QueryFn)` 单变体 + `QueryCtx{stores,args}` + `CallResult{Ok\|Value\|UnknownName\|Declined}`；注册错误走 `Result`；试点 `miner.status` 直达 `Simulation::miner_status` |
| 2026-11-28 | **v5 定案（§3.4）**：编号 = 位图位号 = 表下标；builtin `#[repr(u8)]` 判别值；external = `BUILTIN_COUNT + 规范序`（与更新顺序解耦）；位宽 `u64` 上限 64；存档只存 entry 清单 + 哈希，禁止按位补 0；位 1 行 0 合法、位 0 行 1 禁止 |
| 2026-11-28 | **M3 占位落地**：`LifecycleTable.update` 每模块一行 `UpdateSlot`（`hook: Option<UpdateHook>`）；`run_update` 只跑已认领行；批位置由 pending-delete 之后移到 `commit_native_frame` 之前；`sdk_tests` 9 项通过 |
