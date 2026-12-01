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
- 落地（2026-11-29，E23）：位图已是可行走源——`EntityStore::ids_with_module` 升序交出声明了某模块的编号；更新批在调用每个认领钩子前把链行的模块号设进 `UpdateCtx`，模块用 `ctx.module()` + `ctx.ids_with_module(module)` 只走自己的对象。行不参与判断：声明了没行合法，有行没位由帧末闸门抓。回归 1 条（三个实体、两个模块，各步只看到自己的编号）。

### 3.2 从属实体是关系，不是新种类（定案）

RA2 的大量「附加」（附着效果、子机、奴隶、乘客、炮塔）统一成**从属实体**：同一套实体类型，多一条「父 + 槽位」关系，不新增 `EntityKind::Child`。

- 两类：**附庸**（无独立编号、不能选中/打死/单存，就是父模块里的小数组）与**从属实体**（独立编号、进模块池、由父驱动更新与释放）。
- 升级门槛四条全满足：能单独选中 / 能单独打死 / 要单独存读 / 会被别的系统按编号查到。
- 父子链接归实体图（`ParentIndex`），模块只读；子读父可以，父不读子的内部字段。
- 子编号必须可推导（父编号 + 槽位）或按确定的创建序分配，否则联机错位、存档读不回。
- 状态（2026-11-29）：`ParentIndex` 尚未落地，且**不应**先建空索引——附着效果按门槛仍是附庸（父模块内数组），spawn / slave 子对象用原生 `SpawnOwner` / `Slave owner` 并由 `pointer_expiry` 清链；等第一个满足四条门槛的子对象出现时再引入索引（BTreeMap 保证确定性）并改写清链。
- 更新数据由父写进子行，子模块只扫子池，不跨两级池同时可变借用。

### 3.3 释放协议（定案：自实现、不允许失败）

```text
槽位状态： Alive → Releasing → Released（槽位不在数组里就是空；复用槽位回 Alive）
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
  落地（2026-11-28，E2）：`declared_bits(object, entity)` 先在构造末尾与类型转换两处盖章，7 个模块已按类型门声明（miner / locomotor / infantry / building / ammo / voxel_recoil / disguise，见 `external_modules::type_declared`；E19 又加 spawn / slave / bomb），其余 10 个安装由运行期事件触发（capture 缺 rules 输入、cloak 的安装含实体级授予），仍需先改成「构造时安装空状态」；`debug_check_module_rows` 在帧末最后一次 store 写之后检查「miner 行必须有实体带位」（其余模块的行是实体自己的字段，由盖章路径保证），debug only。其余 10 个模块的位仍来自安装探针。
- 落地（2026-11-28，E4）：表由「声明集合」构建——`EXTERNAL_PACKS`（entry → 注册函数）是编译期目录，`build_catalog_with(&[entry])` 只装声明了的包、未知 entry 与重复 entry 分别报 `CatalogError::UnknownPack` / `DuplicatePack`，与其它 catalog 拒绝一起汇总返回；`build_catalog()` 今天用 `default_external_declarations()`（全部已链接包）。读 INI 与每局实例分别由 E5 / E5b 接上。
- 落地（2026-11-28，E5）：rules 侧已能读出声明——`src/rules/external_module.rs` 扫描每个带 `Entry=` 的段，`ExternalModuleCatalog { decls, rejected }` 挂到 `RuleSet::external_modules()`，四个键（`Entry` / `Name` / `Update.After` / `Update.Priority`）都走原生 reader，重复 entry 折叠大小写后拒绝并保留第一份；编号不在 rules 层定（仍归 catalog 的 `BUILTIN_COUNT + 名序 rank`）。桥 `catalog_for_rules(&RuleSet)` 把声明喂给 `build_catalog_with`：无声明段保留全部已链接包，未链接 entry 报 `UnknownDeclaredPack { section, entry }`。
- 审计修正（2026-11-29，E17）：声明合并统一为 `ExternalModuleCatalog::upsert`（同名后层覆盖），`parse_external_modules` 对合成后的场景根也按这一条解释，因此模式/地图改锚在对局中生效且不再因重复声明拒绝整局；新增 `an_overridden_declaration_installs_and_reanchors` 走 `install_module_assembly`。
- 落地（2026-11-29，E16）：链的输入分层——`ExternalModuleCatalog::layered_over` 按 entry 名叠后层（同名改锚点/优先级、新 entry 追加），`ProcessAssets::match_module_chain` 先读 rules 根再用 `select_mode_ini` 叠模式层，`multiplayer_rules_digest` 与每个 mode 的 `multiplayer_rules_parts` 共用这一份链；回归 `a_later_layer_overrides_one_entry_and_appends_the_rest` 与 `a_mode_ini_reanchors_a_declared_module`。
- 落地（2026-11-29，E6）：更新链有唯一规划器 `plan_update_order(catalog, decls)`（`src/sim/module_assembly.rs`）——builtin 按目录序、外部按 `Update.After` 锚点深度优先插入、同锚点按 `Update.Priority` 再按 entry 名、无锚点排最后；未知锚点与 `Update.After` 成环各自拒绝并一次报全。`tables_for_catalog_ordered` 按链重排 `lifecycle.update` 行，`run_update` 行序即链序，编号与位图不动。构造期 `install_techno_components` 现在收本局 `&SdkTables`（5 处调用点）。4 条回归测试。锚点词表当时仍是模块名而非 20 个「阶段名」，E21 已把它定案为模块名本身（不再另造映射）。
- 审计修正（2026-11-29，E11）：位只认本局 catalog——`sync_bits` / `declared_bits` / `debug_check_module_rows` 收 `&ModuleCatalog`，构造、类型转换、读档、换表四处盖章；`install_module_assembly` 换表后对现有实体重盖章；`sync_module_bits` 写点 debug 断言位 ⊆ 本局表（`mask_to_registry`），帧末闸门同时查「位在本局表内」；`GameEntity.modules` 收 `pub(crate)`。
- 落地（2026-11-29，E10）：`src/sim/module_pool.rs` 的 `ModulePool<T>` 是「稠密槽位数组 + 编号→(槽位, 代数) 表 + 空闲槽表」；`PoolHandle` 记录代数，槽位被复用后旧句柄解析为 `None`。`MinerStore` 从 `BTreeMap` 迁入该池，对外 API 不变、存档权威仍是实体字段（读档 `sync_miner_store` 重建）。`ids()` 是槽位序，文档写明槽位序不是权威。回归 3 条；全量 9435 通过 / 1 基线。
- 审计修正（2026-11-29，E11）：`release_entity` 只对 `Releasing` 槽发句柄，`Alive` 槽必须先 `begin_release`，中间态不可跳过；新增回归 `an_alive_slot_does_not_hand_out_a_release_handle`。
- 审计修正（2026-11-29，E13）：`UpdateCtx` / `ReleaseCtx` 的 substrate 收成私有，只能经 `new` 构造，模块侧只剩 `frame()` / `stable_id()` / `miner_store()` 访问器，不再整块交出 `&mut ObjectSubstrate`。
- 审计修正（2026-11-29，E15）：`begin_release` 的返回值成为跑钩子的前提（`Released` 槽不重跑）；删除漏斗不再直接删 miner 行，行只归模块钩子，末尾改为 debug 断言；删除不可达的 `SlotState::Vacant`；`ApiSnapshot` 混入 release 行（index/claimed/name）而非只混计数；`ModulePool` 句柄 API 收成 `#[cfg(test)]`；miner 回归改走真实删除漏斗。
- 落地（2026-11-29，E14）：miner 成为 release 钩子的第一个 builtin 消费者——`register_miner_sdk` 认领 `LifecycleCaps::release(release_miner)`，钩子在实体仍 `Releasing` 时 `ctx.miner_store().remove(ctx.stable_id())`，删除漏斗不再自己动这张表（每帧末 `sync_miner_store` 仍是双轨重建，权威迁移后才退为读档兜底）；回归 `the_miner_module_releases_its_row_through_the_sdk_hook`，`sim::miner::` 29 通过。
- 落地（2026-11-29，E12）：模块 release 钩子成为 SDK 的一部分——`ReleaseHook = fn(&mut ReleaseCtx)`、`LifecycleCaps::release(hook)`、`ReleaseCtx { substrate, stable_id }`；`LifecycleTable.release` 与 update 行同链序（`merge_claims_in_order` 共用 `order_chain`），`SdkTables::run_release` 逐行经隔离层调用，panic 只记账不中断，返回尝试过的钩子数。生产调用点在 `finalize_and_remove_common` 的 `begin_release` 之后（行仍在、状态 `Releasing`），模块只撤自己的状态，级联归引擎；`ApiSnapshot` 增加 `release_hooks()` 并进 hash。仍缺：其余 builtin 尚无钩子（miner 已由 E14 认领），死亡 phase 表与统一级联队列未抽。
- 落地（2026-11-29，E19）：又移植 3 个类型门，都有原生依据——`spawn` ← `Spawns=` 且有 `SpawnsNumber>0`（`TechnoClass::Init_Managers @ 0x006F3F40` 的 spawn 描述符，`SpawnManagerClass` 构造 0x006B6C90）、`slave` ← `Enslaves=`（`TechnoClass+0x2D8` 的 `SlaveManagerClass`）、`bomb` ← 四个 Techno 分类（`BombListClass::Attach @ 0x00438E70` 只检查目标没有炸弹，不测联盟/`Bombable=`/血量）。`capture`（要读 `GetWeapon(0)` 的 warhead，缺 rules）与 `cloak` 留在安装探针：cloak 的安装除类型种子 `Cloakable=` 外还有实体级授予（rank 武器的 `Ability=Cloak`、拾箱的 `StealthAbility`、Ares attached effect），类型门会在运行中的行上清位，等声明与授予分开再做。回归 1 条经生产盖章 `sync_module_bits`，`sim::game_entity::external_modules::` 18 通过。
- 审计修正（2026-11-29，E22，按 design-auditor-7）：`install_techno_components` 改收 `&ModuleAssembly`，表与目录来自同一份装配（5 个调用点）；`declared_chain` 遇到链上缺行返回 `UpdatePlanError::MissingCatalogRow`，release 下不再静默丢包；补 `an_external_entry_is_a_legal_anchor`；`sdk` 与 `rules/external_module.rs` 的「registration order / builtin 阶段」注释改链序与「本局表里的模块名」；`docs/spawn.md` 的 `modules` 段改为只带名字。
- 落地（2026-11-29，E21：阶段名词表冻结）：§2.5.4 的「阶段」定案为 builtin 模块名本身——模块 update 由帧末一条批走链，`LOGIC_STEPS` 是 20 个帧步骤、与模块阶段不同层，故不另造映射。`Update.After=` 的合法锚点 = 本局表的模块名（builtin 名 + external entry，大小写折叠）；`the_builtin_stage_vocabulary_is_frozen` 按枚举序钉住 20 个名字，`an_anchor_matches_a_stage_name_in_any_case` 钉住 `Update.After=MineR` 等价于 `miner`，`an_external_entry_is_a_legal_anchor` 钉住外部 entry 也能当锚点（后两条走 `ModuleAssembly::from_rules`）。
- 审计修正（2026-11-29，E20）：`cloak` 退回安装探针（rank 武器 / 拾箱 / Ares attached effect 都是实体级授予，类型门会清掉运行中的位）；`sync_bits` / `declared_bits` / `debug_check_module_rows` 收 `pub(crate)`；闸门只承诺 miner 侧表；E19 测试改为只经 `sync_module_bits` 断言；计数改「10 已做 / 10 剩余」，状态图三态。
- 落地（2026-11-29，E26）：cloak 的安装点改由实体 owner 记位——`GameEntity::install_cloak` / `install_cloak_if_absent` 在装好 `CloakRuntime` 行后写入 `Cloak` 位，分别替换 `initialize_cloak_after_unlimbo` 与 `techno_ai_cloak` 的直接 `CloakRuntime::install*` 调用（未修时该行的位为 0，违反「位 0 行 1 禁止」）。E19/E20 的结论不变：类型门写不出实体级授予，cloak 仍用安装探针，但「安装即记位」把行与位重新绑在一起；回归 `a_constructor_cloak_row_carries_its_module_bit`（撤回修复即失败），`sim::world::world_spawn::` 59 passed、全量 9451 passed / 1 基线。
- 落地（2026-11-29，E27）：与 E26 同一模式的另外三处授予——`apply_invulnerability` 经 `GameEntity::install_invulnerability` 记 `Invulnerability` 位（curtain 行随实体存活，位只增不清），`set_ares_super_weapon` / `attach_ares_super_target` 记 `AresSuper` 位，`retain_behind_anim` 记 `BehindAnim` 位并在 `expire` / `take` 时清掉；回归 3 条，`sim::superweapon::invulnerability::` 7 passed、`sim::game_entity::` 93 passed、全量 9448 passed / 1 基线。
- 落地（2026-11-29，E28）：foot tube 也按 E26/E27 记位——`GameEntity::install_low_bridge_tube` / `retire_low_bridge_tube`（`src/sim/movement/tube_movement.rs`）在写 `low_bridge_tube_state` 的同时加/清 `LowBridgeTube` 位，替换进入管道与两处出口的直接赋值；回归 `a_tube_entry_records_the_low_bridge_tube_module_bit`（撤回修复即失败），`sim::movement::tube_movement` 10 passed。
- 审计修正（2026-11-29，E29，按终审报告）：①位的写入收成两个入口——stamp 的 `sync_module_bits` 与新增的 `GameEntity::note_module(module, installed)`，五个安装器不再直接写 `modules`；②`begin_release` 返回 `ReleaseStart { Started, AlreadyReleasing, Absent }`，只有 `Started` 跑 release 钩子；③`ids_with_module` 只吐 `Alive` 槽；④digest 的 `module chain` 段写小写 entry 名与锚点，只差大小写的两套规则不再假拒绝；⑤`EntityStore::remove` 收窄为 `pub(crate)`（E18 的可见性），app 侧四处测试改走 `remove_for_test`（`foot_depth_tests.rs:26` 是第四处）；digest 折叠大小写而 rules parts 保留原名，Phobos 幕布拷贝也经 `install_invulnerability`；⑥修正 disguise / behind_anim / miner 的行号与 `ModuleAssembly` / hash 口径。
- 落地（2026-12-01，E51 释放主语）：① 表序 golden——`REMOVAL_PHASES` 改为 `RemovalStep { name, run }`，`record_removal_phases_for_test` 是单独一条可选的顺序水龙头（既有逐字节 trace 不动），`removal_order_tests` 用 Unit/Infantry 跑全表并比对原语句序；② `Presence` 四态读模型（`Limbo`/`Placed`/`Dying`/`DeadLimbo`）由 `ObjectLifecycle` 两个原生字节派生、不加存储，`every_uninit_exits_through_dead_limbo` 钉住每条死亡都经 UnInit 落到 `DeadLimbo`。引擎 9488 passed、20k checksum 不变。残留：`CapabilityBits` 未立，死亡入口仍三条，L3/L4 未动。
- 落地（2026-12-01，E50 死亡 phase 表）：`uninit_with_context` 的析构体拆成 `src/sim/world/lifecycle/removal_phases.rs` 里的 24 条 phase（`RemovalPhase = fn(&mut Simulation, &mut RemovalCtx<'_>)`，`REMOVAL_PHASES` 保持原语句序）；`finalize_and_remove_common` 只剩薄驱动（classify → Spotlight 先走 `destroy_spotlight` → 建 ctx → 逐条跑表）。每条 phase 是 `fn removal_xxx(&mut self, ctx: &mut RemovalCtx<'_>)`，函数体逐字取自原函数体，前置别名把 `ctx.id` / `kind` / `game_state` / `foot` / `infantry` / `&mut ctx.context` 还原为原局部名；`RemovalCtx` 只持调用方上下文，不借 `Simulation`。结构与构造侧 `INSTALL_PHASES` 对称，仍不设模块级 `on_uninit`。验收：引擎 9483 passed / 0 failed / 255 ignored、`check -p vera20k --lib --bins` Finished、20k 1800 帧 checksum 与末帧 hash（95b2fec11b767331）不变；反向验证把 `removal_module_release` 挪到表尾 → lifecycle 3 条失败。
- 落地（2026-12-01，E49）：行走收口（§2.5.7）——`ObjectSubstrate::module_rows_in_storage_order` 用成员表已记的 `SlotRef` 直接取句柄（新增 `EntityStore::handle_at(slot)`，只读该 cell 的代数），模块行走不再为每个对象走一次 `handle_of(id)` 的 id→槽查找；`handles_with_module` / `slots_with_module` 复用同一次行走；`UpdateCtx::own_rows()` 一次交出「要读的行句柄 + 该模块 store 的键」，与 `own_entity_ids` / `own_handles` 同一成员表入口。残留：`Alive` 过滤仍是 id→pos 的一次查找（`states` 按紧凑 pos 存，不按 `SlotRef`）。回归两条（`a_module_walk_hands_out_the_handles_its_rows_read_through`、`an_update_step_reads_its_rows_by_handle`），反向验证各自失败一次；引擎 9483 passed、`app::` 2645 passed、release 构建 Finished、20k 1800 帧 checksum 与末帧 hash 不变（mean 39.08→38.58 ms）。
- 落地（2026-12-01，E47）：实体表簇化第一期（§2.5.7），三路并行合成一次落地。A 类表推导：`src/sim/entity_layout_class.rs` 的 `install_tables(catalog, types, declares)` 用 `external_modules::type_declared` 按「该类每个类型都声明」派生 `ClassLayout { core_stride, segments }`，写进程级 `OnceLock`；`TAIL_ROW_STRIDES` 为空，是 E48 的接缝（生产段表此刻仍为空）。B 存储：`EntityStore.classes: [ClassSlab; 4]`，每类 256 cell 一块、代数字段与 LIFO `free`，`SlotRef`/`EntityHandle` 的 `slot_ref_of`/`handle_of`/`row`/`row_mut`，`new_batch`+`place_reserved`（尚未接到构造路径），升序 `ids` + 并行 `slots` 让行走与 compact 不碰 slab。C 访问层：`ModuleMembers` 每模块桶改 `(SlotRef, id)` 并按 `(class, slot)` 排序，`ObjectSubstrate::slots_with_module`/`handles_with_module`/`adopt_module_slots`/`check_module_members`，`ids_with_module` 走存储序过滤 `Alive`，`note_module_index` 与 13 个 installer 先 `adopt`。集成点：`install_module_assembly` 装表、两处 spawn `insert` 后 `adopt_module_slots`、帧末 `debug_check_members`。收口：排序测试改从存储现算期望槽位、`row`/`row_mut` 写明「类的记录只在 insert 定」、`cargo_run` 默认 16 MiB 测试线程栈。引擎 9481 passed / 0 failed、`app::` 2645 passed。
- 落地（2026-12-01，E46 第一期）：`EntityStore.entities` 从 `Vec<Option<Box<GameEntity>>>` 改为 `Vec<Option<GameEntity>>`，每个实体不再单独占一块堆，遍历一列 row 落在同一段内存里；分块 slab、槽位代数与 `free`、`new_batch` 连续预留随后与 E47-B 同一份代码落地。引擎 9468 全绿（含 bridge/slice6 的 `state_hash` 基线）。
- 落地（2026-12-01，E45）：按模块的稠密侧表落地（§2.5.1 ②）——`src/sim/module_members.rs` 的 `ModuleMembers` 给 64 个 `ModuleIndex` 各一条升序 id 列表（桶内按 id 升序，二分插入/删除），`masks: HashMap<u64, u64>` 反向记每个编号已索引的位，写入口 `note` / `restamp`（old^new 逐位）/ `forget` / `rebuild`；表挂 `ModuleRows::members` 并 `#[serde(skip)]`（不进存档、不进哈希，读档在 `renote_moved_module_bits` 末尾按位图 `rebuild` 一次）。写点：`ObjectSubstrate::note_module_index`（12 个 `note_*_row` 共用）、10 个自由 `install_*_row`、`GameEntity::sync_module_bits` 加 `rows` 第三参走 `restamp`、`forget_module_rows` 清。行走：`ObjectSubstrate::ids_with_module` 读该模块自己的稠密表再过滤 `EntityStore::is_walkable`（只吐 `Alive`），成本是该模块的对象数；`EntityStore::ids_with_module` 与它的整表过滤删除，`UpdateCtx::own_entity_ids` 走同一入口。闸门：`debug_check_module_rows` 加「每个编号的 `members.mask` 等于 `entity.modules.bits()`」与「每个成员有实体且带位」两条断言。回归 `the_module_walk_reads_a_dense_list_in_id_order`（逆序安装 23/22/21 后行走为 21/22/23，卸载与删除后仍稠密升序；反向验证注掉 `install_miner_row` 的 `rows.members.note` 即失败）；`sim::module_members::` 4 passed、`sim::module_rows::` 15 passed、全量 core lib 9468 passed / 0 failed、app 2645 passed。
- 落地（2026-11-30，E44）：miner 搬进模块表——`GameEntity::miner: Option<Box<Miner>>` 删除，`MinerStore` 类型、`ObjectSubstrate::miner_store` 字段与每帧 `sync_miner_store` 双轨退役，`module_rows::ModulePool<Miner>` 成为唯一 owner（行随 substrate 存档，读档 renote 补位）；owner `miner` / `miner_mut` / `install_miner` / `install_miner_for_test`（app 侧只能经 `substrate_mut_for_test`）；`install_miner_row`（`src/sim/module_rows.rs:1416`）是唯一写行+位的地方，`hash_miner`（`:1436`）对无行折叠 `0u8`、有行写 `1u8` + kind/cargo/reserved/unload/harvesting；`BuiltinModule::Miner` 改为位探针，`type_declared` 的 Miner 臂保留为类型门（`miner_kind_for_object`）；SDK 的 `miner.status` 与 `ReleaseCtx::remove_miner` 都读/写行；sprite atlas 的 harvest-overlay 谓词加 `miner_of` 闭包，由 render 侧传 `sim.substrate().miner(id).is_some()`；回归 `a_miner_row_carries_its_bit_and_leaves_with_its_entity`（反向验证：注掉 `install_miner_row` 的 `note_module` 后该测试失败）；core lib 9463 passed、app 2645 passed。
- 落地（2026-11-30，E43）：disguise 搬进模块表——`GameEntity::Seldom` 的 `disguise` 字段删除（`+0x1D8` flag、`+0x1EC/+0x1F4` reveal 对、worn type/house、blink timer），换 `module_rows::ModulePool<DisguiseRuntime>`；owner `disguise` / `disguise_mut(id, frame)`（无行时 `install_disguise_row(... DisguiseRuntime::new(frame))`）/ `install_disguise` / `disguise_row_mut`（构造期 `perma_disguise` 与 Ares `sides_disguise` 共用）；`install_disguise_row`（`src/sim/module_rows.rs:1377`）是唯一写行+位的地方，`hash_disguise`（:1395）对无行折叠 `0u8`（旧内联 `Some(default)` 写 `1u8`+state，故 bridge/slice6 non-Ares 基线改为 `0xE0EC_0381_62D7_CC39` / `0xAC86_83B1_CED2_01A8`）；`BuiltinModule::Disguise` 不再是类型门：`type_declared` 返回 `None`，行由首次 disguise 写创建（授予仍按实体 CanDisguise / DisguiseWhenStill / 间谍渗透）；回归 `a_disguise_row_carries_its_bit_and_leaves_with_its_entity`（反向验证 `module_rows_tests.rs:673`）；core lib 9463 passed、app 2645 passed。
- 落地（2026-11-30，E42）：spawn manager 搬进模块表——`GameEntity` 的 `spawn_manager` 字段删除（`TechnoClass+0x2D8` 区域），换 `module_rows::ModulePool<SpawnManagerState>`（行就是管理器：spawn_type、导弹族、regen/reload、kamikaze 等待、slots、update/spawn 计时器、当前与排队目标、mode）；owner 移到 `ObjectSubstrate`（`spawn_manager`、`spawn_manager_mut`（写入前 `entities.note_row_touch`，让 pointer-expiry 索引重读该行）、`install_spawn_manager`（`None` 清行清位）、`entity_and_spawn_manager_mut`（Assign_Target 要同时写实体与行，拆成一次借用）、app 测试门），`ModuleRows::spawn_manager` 给只持表的过期索引；`install_spawn_manager_row`（`src/sim/module_rows.rs:1285`）是唯一「写行 + 写位」路径并由 `install_spawn_manager` 拆借用委托；`hash_spawn_manager`（`src/sim/module_rows.rs:1303`）= `1u8` tag + `manager.hash`（缺行不写字节），世界哈希字节序不变；`init_spawn_manager` 改返回 `Option<SpawnManagerState>`（去 `Box`），构造期 `manager_descriptors` 经行函数安装；读档 `renote_moved_module_bits` 按行补位；静息 `rests`/`infantry_rests`、过期监听 `entity_expiry_holds`/`entity_expiry_listener_acts` 与 `ListenerStores`、`represented_assign_target` 都收 spawn 参；伤害夹具加 `FixtureInstall::Spawn`；app 侧 `spawn_observation` 收 manager 参，`ObjectRecord`、opening 观测、`ui_overlays`、`spawn_pip` 与工厂存档测试改读 `substrate().spawn_manager`；探针改读位、闸门查行；回归 `a_spawn_manager_row_carries_its_bit_and_leaves_with_its_entity` + 反向验证（`module_rows_tests.rs:630`），全量 core lib 9462 passed / 0 failed、`app::` 2645 passed。
- 落地（2026-11-30，E41）：cloak 搬进模块表——`GameEntity` 的 `cloak` 字段删除（`CloakProgress +0x224`、re-cloak `+0x240/+0x248`、Building 淡出 `+0x6ED`），换 `module_rows::ModulePool<CloakRuntime>`（行就是运行态：state、depth、step_delta、step_timer、recloak_delay、building_stage）；owner 移到 `ObjectSubstrate`（`cloak`、`cloak_mut`（无派生索引读该行，不记 touch）、`install_cloak`（Unlimbo 漏斗，`fully_cloaked` 走 `establish_unlimbo_fully_cloaked`）、`install_cloak_if_absent`（`techno_ai_cloak` 每帧授予）、app 测试门），`ModuleRows::cloak` 给只持表的威胁扫描；`install_cloak_row`（`src/sim/module_rows.rs:1126`）是唯一「写行 + 写位」路径并由两个 install 拆借用委托；`hash_cloak` = `1u8` tag + 行字段（缺行 `0u8`），世界哈希字节序不变；读档 `renote_moved_module_bits` 按行补位；行活到实体死，`start_uncloaking` 只改行不删行；静息 `rests`/`infantry_rests`、`cloak_producer_ticks`、`BlockerFacts::of`、`visual_character`/`building_cloak_stage`、`techno_target_facts` 都收 cloak 参，威胁链 `ScanContext`/`greatest_threat`/`calculate_threat_score`/`threat_score`/`greatest_threat_for_entity`/`calculate_ai_threat_score` 显式带 `module_rows`；伤害夹具加 `FixtureInstall::Cloak` 与 `commit_damage_events_tracking_cloak`/`resolve_attacker_fire_tracking_cloak`（临时世界丢弃行表），拾取 `PickSource::cloak`，app 侧 `ObjectRecord`/`Answers::of` 改读 `substrate().cloak`；探针改读位、闸门查行；回归 `a_cloak_row_carries_its_bit_and_leaves_with_its_entity` + 反向验证（`module_rows_tests.rs:581`），全量 core lib 9461 passed / 0 failed、`app::` 2645 passed。
- 落地（2026-11-30，E40）：slave manager 搬进模块表——`GameEntity` 的 `slave_manager` 字段删除（`TechnoClass+0x2D8`），换 `module_rows::ModulePool<SlaveManager>`（行就是管理器：按行走序的节点、AI 状态与 reload/regen）；owner 移到 `ObjectSubstrate`（`slave_manager`、`slave_manager_mut`（无派生索引读该行，不记 touch）、`take_slave_manager`（部署交接取出）、`install_slave_manager`（`None` 清行清位）、app 测试门），`ModuleRows::slave_manager` 给只持表的 `SlaveDepositQuery`；`install_slave_manager_row`（`src/sim/module_rows.rs:1034`）是唯一「写行 + 写位」路径并由 `install_slave_manager` 拆借用委托；`hash_slave_manager` = `b"slave-manager-v209"` + `manager.hash`，世界哈希字节序不变；读档 `renote_moved_module_bits` 按行补位；伤害夹具加 `FixtureInstall::Slave`（`commit_hits_with_installs`），静息 `enslaves` 参、`SlaveDepositQuery.slave_managers` 与 `prepare_step_head` 的 `slave_managers` 参、app 工厂存档测试都改走行；探针改读位、闸门查行；回归 + 反向验证（`module_rows_tests.rs:524`），全量 core lib 9460 passed / 0 failed。
- 落地（2026-11-30，E39）：capture 搬进模块表——`GameEntity` 的 `capture_manager` 字段删除，换 `module_rows::ModulePool<CaptureManagerState>`（行就是管理器：控制链、俘获槽与过载计时器）；owner 移到 `ObjectSubstrate`（`capture_manager`、`capture_manager_mut`（写入前 `entities.note_row_touch`，让 pointer-expiry 索引重读该行）、`install_capture_manager`（`None` 清行清位）、app 测试门），`install_capture_manager_row`（`src/sim/module_rows.rs:929`）是唯一「写行 + 写位」路径并由 `install_capture_manager` 拆借用委托；`hash_capture_manager` = `3u8` tag + `manager.hash`，与旧字段折叠逐字节一致；读档 `renote_moved_module_bits` 按行补位；伤害夹具末参改 `installs: &[FixtureInstall]`（9 个 `&[]` 调用点零改动）；静息判据、PIP 与过期监听器都参数化读行。修掉搬家暴露的两个错误：`unit_can_enter_radio` 查乘客而非运输车（`0x00737616`）、行写入必须记 touch。回归 `a_capture_row_carries_its_bit_and_leaves_with_its_entity`（撤回修复即失败于 `module_rows_tests.rs:474`），全量 core lib 9459 passed / 0 failed。
- 落地（2026-11-30，E38）：bomb 搬进模块表——`GameEntity` 的 `bomb` 字段删除，换 `module_rows::ModulePool<Bomb>`（行就是炸弹）；owner 移到 `ObjectSubstrate`（`bomb`、`bomb_ids`、`bomb_mut`、`install_bomb`（`None` 清行清位）、`take_bomb`（起爆取出）、app 测试门），`install_bomb_row` 是唯一「写行 + 写位」路径并由 `install_bomb` 拆借用委托（默认构建也用它）；`hash_bomb` = `0x38_u32` tag + `Bomb::hash`，世界哈希字节序不变；读档 `renote_moved_module_bits` 补位。`carried_bombs` 的 cache 是编号序而池是 slot 序，故先 `sort_unstable()`；引信 / 爆炸 / 拆除 / 目标事实（`fire_error_world`）/ 静息（`infantry_rests`、`rests` 各增 `bomb` 参）/ DETONATE 主语 / planter 引用 / app 的 Ivan 拒绝与 HUD 全部改走行；`Bomb` 无 `Default`，测试用 `Bomb::for_test`；探针改读位、闸门查行；回归 + 反向验证（`module_rows_tests.rs:418`），全量 9458 passed / 0 failed。
- 落地（2026-11-29，E37）：invulnerability 搬进模块表——`GameEntity` 的 `invulnerability` 字段删除，换 `module_rows::ModulePool<InvulnerabilityState>`；owner 移到 `ObjectSubstrate`（`invulnerability`、`invulnerability_mut`、`install_invulnerability`、懒物化 `invulnerability_or_insert`、app 测试门 `install_invulnerability_for_test`，**无卸载语义**：行活到实体死，计时器只说明是否仍保护），`install_invulnerability_row` 是唯一「写行 + 写位」路径并由 `install_invulnerability` 拆借用委托（默认构建也用它，避免只在 phobos 分支被引用而 dead_code）；`hash_invulnerability` = 0/1 tag + `hash_state`，世界哈希字节序不变；读档 `renote_moved_module_bits` 补位。伤害门（`receiver_call` 四个判据收 `&ObjectSubstrate`、`world_receiver`、`shield`、crush 的 `from_entity` / `crushes`、`quiet_units::rests`、`entry_facts`）、超武（`iron_curtain`、`force_shield`、`ares_warhead_effects`、`world_spawn` 搬运、`teleport_chrono`）、tint 呈现（`capture_building_tint_sample` 增参、`building_art` 先取副本避开借用、app frame / smart_command）全部改走行；伤害夹具 `commit_damage_events` 增第 17 参 `curtains`（`with_world` 会把 EntityStore 搬进新 Simulation，行必须在 world 内装），app 侧新增 `ObjectRecord::of_test_with_invulnerability`；探针改读位、闸门查行；回归 + 反向验证（`module_rows_tests.rs:377`），全量 9457 passed / 0 failed。
- 落地（2026-11-29，E36）：rocking 搬进模块表——`GameEntity` 的 `rocking` 字段删除，换 `module_rows::ModulePool<RockingState>`（行就是状态本身）；懒物化 `rocking_or_insert`（首个生产者的写就是安装，建行即 `note_rocking_row`）、`install_rocking`（`None` 清行清位）、`update_rocking(id, rules_obj, coeff, frame)` 是 `RockingUpdate70B570` 一访的宿主——调用方不再持状态副本（持副本调用 update 只改副本不写回，track_host 测试当场失败）；`hash_rocking` = 0/1 tag + `native_bits()`，世界哈希字节序不变；读档 `restore_after_snapshot_load` 末尾 `renote_moved_module_bits()`（`GameEntity::modules` 是 serde skip，位由行补名）；app 侧 `RenderPose::read` 增 `rocking` 参，测试构造器 `ObjectRecord::of_test_in_with_rocking` 先把行装进世界再让 frame 算 record（事后在 terrain=None 产物上盖章会漏算 `hover_draw_slope`）；回归 + 反向验证（`module_rows_tests.rs:331`），全量 9456 passed / 0 failed。
- 落地（2026-11-29，E35）：foot tube 搬进模块表——`GameEntity` 的 `low_bridge_tube_state` 字段与三个方法删除，换 `module_rows::ModulePool<LowBridgeTubeMovementState>`（行即状态）；owner 移到 `ObjectSubstrate`（`low_bridge_tube`、带符号门 `tube_id().0 <= i8::MAX as u16` 的 `active_tube`、`install_low_bridge_tube`、`retire_low_bridge_tube`，外加 app 测试门 `install_low_bridge_tube_for_test`），`install_low_bridge_tube_row` 是唯一「写行 + 写位」路径，`forget_module_rows` / `renote_moved_module_bits` 覆盖它，`hash_low_bridge_tube` 与旧 `Option` 字段逐字节一致。生产读点（deploy、ore_scan、hover_process、radio、move_cell_input、reveal、techno_ai 三处、follow_friendlies、trigger dispatch、command_schedule、smoke、object_turn、sim_frame_upkeep、idle_sleep、quiet_units、app frame、radar visibility）全部改走行；只拿 `&GameEntity` 的纯函数改为显式传 `tube`（`navigation_coordinate` / `core_search_cells` / `object_navigation_coordinate` / `entity_navigation_cell_identity` / `heads_for_own_cell`）或 `&ObjectSubstrate`（`defer_path_search`），`PathfindingContext` 增 `tube`，布尔判据（`tube_active` / `wake_anchor_for` / `infantry_rests` / `rests` / `enemy_sensed_prefilter`）同样显式传 `in_tube`；探针改读位、闸门查行。原生夹具补 `install_candidate_tube(sim, id, input)`（`candidate` 拿不到 substrate），否则 base_defense_response / ore_scan 三个 oracle 测试失败。回归 `a_low_bridge_tube_row_carries_its_bit_and_leaves_with_its_entity`（注掉 `note_module` 即失败，`module_rows_tests.rs:270`）；全量 core lib 9455 passed / 0 failed，`render::radar` 149 passed（默认 1 MiB 测试栈上 `current_cell` 的既有递归会溢出，`RUST_MIN_STACK` 放大后通过，与本次无关）。
- 落地（2026-11-29，E34）：`damage_fires` 搬进模块表——`GameEntity` 的 `Sparse<DamageFires>` 字段删除，换 `module_rows::ModulePool<DamageFires>`；安装是懒的（首次受损才建行），`damage_fires_or_insert` 在同一次调用里建行并 `note_module(DamageFires, true)`，`damage_fires` / `damage_fires_mut` 是读写视图，`forget_module_rows` 清行、`renote_moved_module_bits` 读档补位；`hash_damage_fires` 先 `is_active` 再 `anim_ids`，缺行等同字段默认，世界哈希字节序不变。`anim_class/damage_fire.rs` 六处、`anim_class/lifecycle.rs`、`building_art.rs` 的槽索引重建、`world/idle_sleep.rs`、`snapshot/object_references.rs` 改读行；探针改读位、闸门增「有行 ⇒ 位 1」。回归 `a_damage_fire_row_carries_its_bit_and_leaves_with_its_entity`（注掉 `note_damage_fires_row` 即失败），`sim::module_rows::` 4 passed、`sim::anim_class::` 101、`sim::world::world_hash::` 54、全量 core lib 9454 passed / 0 failed。
- 落地（2026-11-29，E33）：更新顺序冻结——`plan_update_order` 的 builtin 段按 `ModuleIndex` 编号显式排序，建链前 `debug_assert` 编号连续 `0..BUILTIN_MODULE_COUNT`，外部包只按 `Update.After=` 插到锚点阶段之后；函数 doc 记明「改序 = 改 replay 链与联机 rules digest，需版本号」。回归 `the_builtin_stage_order_is_frozen_to_the_module_numbering` 断言 builtin 子序列恒为 `0..19`（默认装配 + 两条带锚点声明）且 `shield` 紧跟 `miner`（包插入而非追加）；把排序改为 `Reverse` 即便 `debug_assert` 触发（`src/sim/module_assembly.rs:272`），恢复后组内 14 passed。
- 落地（2026-11-29，E32）：`voxel_recoil` 搬进模块表——`GameEntity` 字段与 `game_entity/voxel_recoil.rs` 删除，换 `module_rows::ModulePool<VoxelRecoil>`（`Recoil` 私有，`VoxelRecoil::new/fire/update/moves/pose` 照抄 `RecoilData70ECE0`/`70ED10`）；行与位由一个安装函数写下（`install_voxel_recoil_row`，`TurretRecoil=` 关的类型无行无位），store 的 `install_voxel_recoil` 与构造期 `InstallCtx::install_voxel_recoil` 共用它，所以构造安装与运行期授予只有一条写路径；`InstallCtx`/`install_techno_components` 增 `module_rows`；`world_fire` 先算 `has_turret` 再 `fire_voxel_recoil`，`common_body` 以 `voxel_recoil_moves` 为前提更新（Techno6FA4D1），`building_missile`、`quiet_units::rests`（新增 `recoil_moves` 参数）、app 的 `RenderPose::read`（新增 `recoil` 参数）与诊断记录改读行；释放漏斗 `forget_module_rows`，探针读位、闸门查行、`renote_moved_module_bits` 读档补位。回归 3 条（原生 recoil oracle 历史/门 + 行位同生同灭），注掉 `note_module` 即失败；全量 core lib 9452 passed / 0 failed。
- 落地（2026-11-29，E31）：Ares 的 `TechnoExt::SuperWeapon`(+0xA0) 与 `SuperTarget`(+0xA4) 合并成 `module_rows::AresSuperRow { origin, target }` 进 `ObjectSubstrate::module_rows`；`GameEntity` 的两个字段与四个方法删除，owner 改为 substrate 的 `ares_super_weapon` / `ares_super_target` / `set_ares_super_weapon` / `attach_ares_super_target`（都记 `AresSuper` 位）；`validate_ares_compatibility(ares, attached_super)` 由读档侧从 row 取第二参；哈希走 `hash_ares_super`，探针改读位。读档时位不进存档、`restamp_module_bits` 只按类型声明重算，会让搬走的行留成「位 0 行 1」，故新增 `ObjectSubstrate::renote_moved_module_bits()` 并在重盖章后调用（E30 的 behind_anim 一并修好）。回归覆盖「发射后有行有位」「存档→读档→装装配后位随行回来」「闸门通过」，注掉 renote 即失败；全量 core lib 9451 passed / 0 failed（字段删除后 `GameEntity` 尺寸基线也通过）。
- 落地（2026-11-29，E30）：`behind_anim` 从 `GameEntity` 字段搬进 `src/sim/module_rows.rs` 的 `ModuleRows { behind_anim: ModulePool<AnimId> }`（`ObjectSubstrate::module_rows`）；`behind_indicator.rs` 删除，读写经 substrate 的 `behind_anim` / `install_behind_anim` / `expire_behind_anim` / `take_behind_anim`，每次安装/清除记/清 `BehindAnim` 位。`ModulePool` 手写 serde：只写 id 序的 `(id, 值)`，不写槽/代数/空闲表，读档逐条 `insert` 重建，槽位顺序不再是存档权威。调用点 techno_ai、lifecycle、anim_class；`idle_sleep` / `quiet_units` 把「有没有 behind anim」作为参数。`debug_check_module_rows` 增 `module_rows` 参数与「behind_anim 行→实体→位」检查。回归 `a_behind_anim_row_and_its_bit_move_together`（install 后行位同在、他 anim expire 不清、相等 expire 清行清位；把 `note_behind_anim_row` 改空即失败）。
- 落地（2026-11-29，E9）：状态机与消费式句柄。`EntityStore` 现在并列一份 `states: Vec<SlotState>`（`Alive` / `Releasing` / `Released`，不存档、读档一律 `Alive`）；`insert` 置 `Alive`、`remove` 只接受 `Alive|Releasing` 并落 `Released`、`compact` 随槽位走。生产删除只剩 `release_entity(id)` 交出的消费式句柄，`EntityRelease::into_entity(self)` 是唯一终点；漏调时 `Drop` 只做 debug 断言与一条日志。`finalize_and_remove_common` 开头 `begin_release`，删除尾走句柄。失败隔离层 `src/sim/world/release.rs::isolate_extension` 用 `catch_unwind` 包住扩展步骤（今天接 phobos 的 begin/end uninit），炸了记录后链继续。5 条回归测试；`sim::entity_store::` 18、`sim::world::lifecycle::` 14、全量 9432 通过 / 1 基线。
- 落地（2026-11-29，E8）：app 两侧都装**本局**装配。`Simulation::install_module_assembly` 返回公开的 `sim::world::ModuleAssemblyRefusal`（结构化 SDK 错误仍 `pub(crate)`）；新鲜加载在 `src/app/loading/init.rs` 交付 `MapLoadResult` 之前调用，读档在 `src/app/persistence/mod.rs` 的 `PreparedLoad::prepare` 里 `restore_player_world` 之后调用并走新变体 `PreparedLoadError::ModuleAssembly(String)`；`src/app/persistence/commands.rs` 日志收录。sim 9 passed、app persistence 137 passed。
- 落地（2026-11-29，E7）：模块链进 rules 协议。`multiplayer_rules_digest` 读选中 rules 根的 `[ExternalModules]` 声明（`parse_external_modules`），经 `external_modules::declared_module_chain` 得链名序，非空时写 `"module chain\0"` 段（entry + 0 + 锚点 + 0），无声明一个字节都不写，纯原版数据的房间与旧构建仍对得上；`RulesParts` 新增 `modules`（空则省略、`VERSION` 仍为 1、受 8192 字节上限裁剪），玩家看到的是模块名。链以声明目录为输入而不是 `RuleSet`：digest 在 `ProcessAssets` 里算，那里拿不到本局 `RuleSet`。3 条回归测试（链名序、parts 命名、无声明旧形态）。仍缺：模式 INI 与地图层声明未进链、锚点仍是模块名。
- 落地（2026-11-28，E5b）：每局实例就位——`src/sim/module_assembly.rs` 的 `ModuleAssembly { catalog, sdk }` 由 `from_rules(&RuleSet)` 构建（`catalog_for_rules` → `tables_for_catalog`），`SdkTables` 的构造已从进程单例拆出；`Simulation` 用 `#[serde(skip)] OnceLock<Arc<ModuleAssembly>>` 持有本局实例，`install_module_assembly` 开局一次，帧末 update 批与 `miner_status` 已改用实例。排 `Update.After`/`Priority`、digest 与 rules parts、app 侧调用分别由 E6 / E7 / E8 接上。
- 落地（2026-11-28，E3）：位不再上盘（`GameEntity.modules` 是 `#[serde(skip)]`）；快照信封存 `SavedModuleManifest { entries, hash }`，hash 与 `ApiSnapshot` 同口径；`deserialize_admitted` 比对失败即点名缺哪些模块并拒绝读档（`SnapshotError::ModuleManifestMismatch`）；位在 `rebuild_caches_after_load` 里按已绑定的 rules 重算（`restamp_module_bits`），因为 `restore_after_snapshot_load` 拿不到 RuleSet。每局 `[ExternalModules]` 装配表仍在。
- 落地（2026-11-28，E1）：`BuiltinModule`（`#[repr(u8)]` 显式判别值 + `ALL`/`name()`/`index()`）；`ModuleRegistry` 只接收已定序行（不再按调用序分配）；catalog 两段式（声明 → `finish()` 编号 + 校验，错误汇总 `CatalogErrors`）；external = `BUILTIN_COUNT + 名序 rank`。位 = 声明、闸门、存档清单仍未落。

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

当前进度（2026-11-28，M1 + M2 + M3 占位 + ApiSnapshot 落地后）：表之外多了一份冻结投影 `ApiSnapshot`（`sim/sdk/api_snapshot.rs`）：`modules()` / `capabilities()` / `update_rows()` / `hash()`，hash = FNV-1a 64，覆盖模块行、能力行、构造钩子数、释放钩子数、释放行与更新行（释放行在更新行之前）；它只含名字与数字，是存档 manifest / rules digest / modder 清单的读入口，不是第二份权威。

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
| 2026-11-28 | **E2 落地（§3.4）**：`declared_bits` 在构造与类型转换两处盖章，miner 按类型声明；`debug_check_module_rows` 帧末闸门（debug），2 条测试 |
| 2026-11-28 | **E1 落地（§3.4）**：`BuiltinModule` repr(u8) 显式编号 + `ModuleRegistry::from_rows` + catalog 两段式 `finish()`（规范序、`CatalogErrors`）；`external_modules_tests` 5 条 |
| 2026-11-28 | **M1 落地**：`external_entries()` 手写 fn 表删除，改 `register_packs` 单一汇聚；Ares / `phobos_attach_effect` / `shield` 在所有构建里同样 `declare_external_sdk`，注册面无 `cfg(feature = "phobos")`（构建分支只留在探针与 `on_construct` 内部）；模块是否 live 只由游戏数据决定 |
| 2026-11-28 | **M2 落地**：`sdk/` 目录（`mod`/只读 `reflection`/`store_set`）；`Callee::Query(QueryFn)` 单变体 + `QueryCtx{stores,args}` + `CallResult{Ok\|Value\|UnknownName\|Declined}`；注册错误走 `Result`；试点 `miner.status` 直达 `Simulation::miner_status` |
| 2026-11-28 | **v5 定案（§3.4）**：编号 = 位图位号 = 表下标；builtin `#[repr(u8)]` 判别值；external = `BUILTIN_COUNT + 规范序`（与更新顺序解耦）；位宽 `u64` 上限 64；存档只存 entry 清单 + 哈希，禁止按位补 0；位 1 行 0 合法、位 0 行 1 禁止 |
| 2026-11-29 | **v9 落地（§3.4，E6）**：更新链规划器 `plan_update_order`（锚点 + priority，未知锚点/成环拒绝）、`tables_for_catalog_ordered` 重排行、构造期收本局表；4 条测试 |
| 2026-12-01 | **v53 判定（§2.5.2 D / §2.5.7，E52 / E53）**：E52 合并死亡入口不做——三条入口对应三个原生调用点，GameState 各异，重复 Limbo 已有 AlreadyLimbo 早返回；E53 热模块接链不做——`unit_ai` 由约 20 个逐对象 step 组成，无一状态在模块池，VoxelRecoil 受 `quiet` 门控且搬动改同 visit 序。两者都记为「读过代码即定」，不开跑。 |
| 2026-12-01 | **v52 落地（§2.5.2 D，E51 释放主语）**：`RemovalStep { name, run }` + 可选顺序水龙头，`removal_order_tests` 钉住 24 条 phase 的原语句序；`Presence` 四态读模型由两个原生字节派生（不加存储），`presence_tests` 钉住 UnInit 一律经 `DeadLimbo` 退出；引擎 9488 passed。 |
| 2026-12-01 | **v51 落地（§2.5.2 D，E50 死亡 phase 表）**：`uninit_with_context` 的析构体拆成 `removal_phases.rs` 的 24 条 `RemovalPhase`，`REMOVAL_PHASES` 按原语句序；驱动只剩 classify → spotlight → 建 ctx → 跑表；行为不变（9483 passed、`check -p vera20k` Finished）。 |
| 2026-12-01 | **v50 落地（§2.5.7，E49 行走收口）**：`module_rows_in_storage_order` 由成员表槽位直接产出 `(EntityHandle, u64)`，`EntityStore::handle_at(slot)` 取代行走里的 id 查找；`UpdateCtx::own_rows()` 一次给出行句柄与 store 键；20k 1800 帧 checksum 与末帧 hash 不变。 |
| 2026-12-01 | **v49 落地（§2.5.7，E47 实体表簇化第一期）**：`EntityLayoutClass`/`SlotRef`/`EntityHandle` 契约 + 每类分块 slab（256 cell 一块、代数、LIFO free）+ 成员表按 `(class, slot)` 排序 + `adopt_module_slots` / `check_module_members`；类表推导 `install_tables` 用 `type_declared` 写进程级 `OnceLock`（`TAIL_ROW_STRIDES` 留 E48），生产段表此刻为空；集成装表/插入后 adopt/帧末闸门；引擎 9481 / app 2645。 |
| 2026-12-01 | **v48 落地（§2.5.7，E46 第一期）**：`EntityStore.entities` 去 `Box` 内联，遍历连续；分块 slab/代数/free/批次预留随 E47-B 落地；引擎 9468 全绿（`state_hash` 基线不变）。 |
| 2026-12-01 | **v47 落地（§3.4，E45 按模块稠密侧表）**：`ModuleMembers`（`src/sim/module_members.rs`）64 桶升序 id 表 + `masks` 反向索引，写入口 `note` / `restamp` / `forget` / `rebuild`；挂 `ModuleRows::members`（`#[serde(skip)]`，读档 `rebuild`）；写点 `note_module_index` / `install_*_row` / `sync_module_bits` 第三参 / `forget_module_rows`；行走 `ObjectSubstrate::ids_with_module` 过滤 `is_walkable`，`EntityStore::ids_with_module` 删除；闸门加 mask/成员一致性；回归第 15 条 + 反向验证；core 9468 / app 2645。 |
| 2026-11-30 | **v46 落地（§3.4，E44 miner 行进模块表）**：`ModulePool<Miner>` + substrate owner（`miner` / `miner_mut` / `install_miner` / `install_miner_for_test`），`install_miner_row`（`src/sim/module_rows.rs:1416`）唯一写行+位，`hash_miner`（`:1436`）无行折叠 `0u8`；`MinerStore` 与每帧 sync 双轨退役，SDK `miner.status` / `remove_miner` 走行；`BuiltinModule::Miner` 位探针（类型门保留）；回归 `module_rows_tests.rs` 第 14 条；core 9463 / app 2645。 |
| 2026-11-30 | **v45 落地（§3.4，E43 disguise 行进模块表）**：`ModulePool<DisguiseRuntime>` + substrate owner（`disguise` / `disguise_mut` / `install_disguise` / `install_disguise_for_test` / `disguise_row_mut`），`install_disguise_row`（`src/sim/module_rows.rs:1377`）唯一写行+位，`hash_disguise`（:1395）无行折叠 `0u8`；disguise 改安装探针（`type_declared`→`None`）；non-Ares 基线 bridge `0xE0EC_0381_62D7_CC39`、slice6 `0xAC86_83B1_CED2_01A8`；回归 `module_rows_tests.rs` 第 13 条；core 9463 / app 2645。 |
| 2026-11-30 | **v44 落地（§3.4，E42 spawn manager 行进模块表）**：`ModulePool<SpawnManagerState>` + substrate owner（`spawn_manager` / `spawn_manager_mut` 记 touch / `install_spawn_manager` / `entity_and_spawn_manager_mut`），`install_spawn_manager_row` 唯一写行 + 写位，`hash_spawn_manager` 的 `1u8` tag 保持字节序，`init_spawn_manager` 去 `Box`，`FixtureInstall::Spawn` 夹具，Assign_Target 与 app 观测参数化，读档 renote 补位，闸门查行，回归 + 反向验证，全量 9462 passed / 0 failed |
| 2026-11-30 | **v43 落地（§3.4，E41 cloak 行进模块表）**：`ModulePool<CloakRuntime>` + substrate owner（`cloak` / `cloak_mut` / `install_cloak` / `install_cloak_if_absent`），`install_cloak_row` 唯一写行 + 写位，`hash_cloak` 的 `1u8` tag 保持字节序，`FixtureInstall::Cloak` 与跟踪变体夹具，威胁链与拾取参数化，读档 renote 补位，闸门查行，回归 + 反向验证，全量 9461 passed / 0 failed |
| 2026-11-30 | **v42 落地（§3.4，E40 slave manager 行进模块表）**：`ModulePool<SlaveManager>` + substrate owner（`slave_manager` / `slave_manager_mut` / `take_slave_manager` / `install_slave_manager`），`install_slave_manager_row` 唯一写行 + 写位，`hash_slave_manager` 的 `b"slave-manager-v209"` 保持字节序，`FixtureInstall::Slave` 夹具，读档 renote 补位，闸门查行，回归 + 反向验证，全量 9460 passed / 0 failed |
| 2026-11-30 | **v41 落地（§3.4，E39 capture 行进模块表）**：`ModulePool<CaptureManagerState>` + substrate owner（`capture_manager` / `capture_manager_mut` 记 touch / `install_capture_manager`），`install_capture_manager_row` 唯一写行 + 写位，`hash_capture_manager` 的 `3u8` tag 保持字节序，`FixtureInstall` 夹具，读档 renote 补位，闸门查行，回归 + 反向验证，全量 9459 passed / 0 failed |
| 2026-11-30 | **v40 落地（§3.4，E38 bomb 行进模块表）**：`ModulePool<Bomb>` + substrate owner（`install_bomb` 的 `None` 清行清位、`take_bomb` 起爆取出），`install_bomb_row` 唯一写行 + 写位，`hash_bomb` 字节序不变，`carried_bombs` 改回编号序，读档 renote 补位，闸门查行，回归 + 反向验证，全量 9458 passed / 0 failed |
| 2026-11-29 | **v39 落地（§3.4，E37 invulnerability 行进模块表）**：`ModulePool<InvulnerabilityState>` + substrate owner（无卸载语义、`invulnerability_or_insert` 懒物化、`install_invulnerability` 委托 `install_invulnerability_row`），`hash_invulnerability` 字节序不变，读档 renote 补位，闸门查行，回归 + 反向验证，全量 9457 passed / 0 failed |
| 2026-11-29 | **v38 落地（§3.4，E36 rocking 行进模块表）**：`ModulePool<RockingState>` 懒物化（首个生产者的写就是安装 + 记位），`update_rocking` 宿主接管 `RockingUpdate70B570` 一访，`hash_rocking` 字节序不变，读档 renote 补位，app 侧 `RenderPose::read` 增 rocking 参、`of_test_in_with_rocking` 先装行再算 record，回归 + 反向验证，全量 9456 passed / 0 failed |
| 2026-11-29 | **v37 落地（§3.4，E35 foot tube 行进模块表）**：`ModulePool<LowBridgeTubeMovementState>` + substrate owner（`active_tube` 保留符号门、app 测试门），唯一的 `install_low_bridge_tube_row` 写行+写位；纯函数显式传 tube、`defer_path_search` 收 substrate，`hash_low_bridge_tube` 字节序不变，闸门查行，回归 + 反向验证，全量 9455 passed / 0 failed |
| 2026-11-29 | **v36 落地（§3.4，E34 damage_fires 行进模块表）**：`ModulePool<DamageFires>` 懒安装（首次受损建行 + 记位），`hash_damage_fires` 保持哈希字节序，闸门查行，回归含反向验证，全量 9454 passed / 0 failed |
| 2026-11-29 | **v35 落地（§3.4，E33 更新顺序冻结）**：builtin 段按编号排序 + 连续性断言，外部包只按锚点插入；契约入 doc；pin 回归 + 反向验证，14 passed |
| 2026-11-29 | **v34 落地（§3.4，E32 voxel_recoil 行进模块表）**：`ModulePool<VoxelRecoil>`，单一 `install_voxel_recoil_row` 写行+写位，构造期与运行期同路；`InstallCtx` 增 `module_rows`；app pose 改读行；回归 3 条（含反向验证），check Finished |
| 2026-11-29 | **v33 落地（§3.4，E31 Ares 附着超武行）**：`AresSuperRow` 进 `module_rows`，字段与方法删除、owner 移进 `ObjectSubstrate`，读档用 `renote_moved_module_bits` 补位（E30 同步受益），回归四段断言，全量 9451 passed / 0 failed |
| 2026-11-29 | **v32 落地（§3.4，E30 behind-anim 行进模块表）**：`ModuleRows` + `ModulePool<AnimId>` 手写 serde，`behind_indicator.rs` 删除，读写记 `BehindAnim` 位，闸门查行，回归 1 条 |
| 2026-11-29 | **v31 落地（§3.4，E29 按终审报告修正）**：位写入收成 `sync_module_bits` + `GameEntity::note_module`（Phobos 幕布拷贝同路）；`ReleaseStart` 三值取消重入；`ids_with_module` 只认 `Alive`；digest 小写化（parts 保留原名）并补折叠用例；app 侧四处测试走 `remove_for_test` |
| 2026-11-29 | **v30 落地（§3.4，E28 foot tube 授予即记位）**：`install_low_bridge_tube` / `retire_low_bridge_tube` 装行记位、清行清位；回归 1 条（撤回修复即失败） |
| 2026-11-29 | **v29 落地（§3.4，E27 授予即记位）**：invulnerability / ares_super / behind_anim 三处安装点由 `GameEntity` 的 owner 方法记位，behind_anim 在行消失时清位；回归 3 条 |
| 2026-11-29 | **v28 落地（§3.4，E26 授予即记位）**：cloak 的两个安装点改走 `GameEntity::install_cloak` / `install_cloak_if_absent`，装行同时记 `Cloak` 位；回归 1 条（撤回修复即失败），world_spawn 59 passed、全量 9451 passed / 1 基线 |
| 2026-11-29 | **v27 审计修正（§3.1/§3.3/§3.4，E25）**：行走入口收窄为「只能问自己这一行」（`own_entity_ids`），update 与 release 两批都在钩子后清空身份；`ids_with_module` 的 doc 改成 O(全部实体) 过滤并收 `pub(crate)`；探针/闸门 doc 与 `disguise` 行号真值修正 |
| 2026-11-29 | **v26 审计发现（§3.1/§3.4，E24）**：安装探针不统一——容器字段（`disguise`）让通用「有状态即有声明位」断言在 42 个 `world_spawn` 测试上失败；结论记入 `sync_bits` doc 与 Plan §2.5.4，闸门保持按模块 |
| 2026-11-29 | **v25 落地（§3.1，E23 位图行走）**：`EntityStore::ids_with_module` + `UpdateCtx::module()`/`ids_with_module`，批在每行前设模块号；回归 1 条，`sim::sdk_tests::` 15 passed |
| 2026-11-29 | **v24 落地（§3.4，E22 审计修正）**：装配作为单一参数传入构造、链缺行改为拒绝、外部 entry 锚点回归、注释与 spawn.md 口径修正；`sim::module_assembly::` 13 passed |
| 2026-11-29 | **v23 落地（§3.4，E21 阶段名词表冻结）**：阶段 = builtin 模块名，`Update.After` 走大小写折叠；三个回归钉词表、大小写与外部 entry 锚点，`sim::module_assembly::` 13 passed；清掉两处过期 `allow(dead_code)`（`CatalogModule::kind` 实际在用、`miner_store_mut` 无调用者）；§2.5.6 第 1 条定案 |
| 2026-11-29 | **v22 落地（§3.3/§3.4，E20 审计修正）**：cloak 退回探针、位 API 收窄、闸门措辞限定、测试去镜像、文档计数与三态修正；18 passed / 9445 / check Finished |
| 2026-11-29 | **v21 落地（§3.4，E19 三个管理器的类型门）**：`spawn` ← `Spawns=`+`SpawnsNumber>0`、`slave` ← `Enslaves=`、`bomb` ← 四类 Techno，全部有原生地址；`capture`（缺 rules）与 `cloak`（实体级授予）留在探针；回归 1 条 |
| 2026-11-29 | **v20 落地（§3.3/§3.4，E18 审计修正）**：模块索引与注册表不变量在 release 也成立，名序大小写折叠，释放中槽位拒绝复活，同名不同 claims 的存档拒绝单独命名，shield claims 跨构建一致 |
| 2026-11-29 | **v19 落地（§3.4，E17 审计修正）**：声明合并单一 owner `upsert`，重复 entry 为后层覆盖，模式改锚经 `install_module_assembly` 真正生效 |
| 2026-11-29 | **v18 落地（§3.4，E16 模式 INI 分层）**：`layered_over` 按 entry 名叠加规则根与选中模式 INI，改锚/追加都进同一条 `declared_module_chain`，digest 与每个模式的 parts 一致 |
| 2026-11-29 | **v17 落地（§3.3，E15 审计修正）**：release 钩子只在 `begin_release` 为真时跑、miner 行只由钩子删除、删除 `SlotState::Vacant`、release 行进 snapshot hash、句柄 API 仅测试、funnel 驱动回归 |
| 2026-11-29 | **v16 落地（§3.3，E14 首个 release 钩子消费者）**：miner 认领 `LifecycleCaps::release`，在实体仍 `Releasing` 时删除 `MinerStore` 行，每帧同步退为读档兜底。1 条回归 |
| 2026-11-29 | **v15 落地（§3.3，E12 模块 release 钩子）**：`ReleaseHook` / `ReleaseCtx` / `LifecycleCaps::release` 进 SDK，`LifecycleTable.release` 与 update 同链序，`run_release` 经隔离层逐行调用（panic 不中断），生产调用点在 `begin_release` 之后；`ApiSnapshot::release_hooks` 进 hash。2 条回归 |
| 2026-11-29 | **v14 落地（§3.3–§3.4，E11 审计修正）**：位只认本局 catalog（构造 / 类型转换 / 读档 / 换表四处盖章，换表后重盖章）、闸门双向（写点 subset + 帧末行与位）、`modules` 收 `pub(crate)`；`release_entity` 只接受 `Releasing`；链序测试改走 `merge_claims_in_order` 并新增锚点顺序断言 |
| 2026-11-29 | **v13 落地（§3.1，E10）**：`ModulePool<T>` 稠密池 + `PoolHandle` 代数校验，`MinerStore` 迁入；池的对外 API 与存档权威不变，3 条回归 |
| 2026-11-29 | **v12 落地（§3.3，E9）**：`SlotState` 状态机 + `EntityRelease` 消费式句柄（唯一终点 `into_entity`）+ `isolate_extension` 隔离层；生产删除漏斗走句柄，5 条回归测试，全量 9432 通过 / 1 基线 |
| 2026-11-29 | **v11 落地（§3.4，E8）**：app 开局与读档都调用 `install_module_assembly`，拒绝在加载期报出；公开 `ModuleAssemblyRefusal` 不扩大 SDK 公开面；sim 9 passed、app persistence 137 passed |
| 2026-11-29 | **v10 落地（§3.4，E7）**：模块链进 `rules_digest`（`module chain` 段，无声明不写字节）与 `RulesParts.modules`（空则省略、`VERSION` 仍 1）；`declared_module_chain` 以声明目录为输入；3 条回归测试 |
| 2026-11-28 | **v8 落地（§3.4，E5b）**：每局 `ModuleAssembly`（catalog + SDK 表）随 rules 构建，`tables_for_catalog` 与进程单例解耦；`Simulation` 持 `OnceLock<Arc<_>>`（不存盘），update 批与 `miner_status` 改用实例；3 条测试 |
| 2026-11-28 | **v7 落地（§3.4，E5）**：rules 侧外部模块声明（`Entry` / `Name` / `Update.After` / `Update.Priority`，走原生 reader），`RuleSet::external_modules()` 挂 `ExternalModuleCatalog`；重复 entry 拒绝保留第一份；编号仍归 catalog；3 条回归测试 |
| 2026-11-28 | **v6 落地（§3.4，E3）**：位不上盘；信封存 `SavedModuleManifest`（名序 + ApiSnapshot hash）；读档点名拒绝缺模块；`rebuild_caches_after_load` 重算位图 |
| 2026-11-28 | **ApiSnapshot 落地**：`sim/sdk/api_snapshot.rs` 从 `SdkTables` 派生只读投影（modules / capabilities / update rows / hash）；hash 口径冻结为 FNV-1a 64；`sdk_tests` 新增 2 项（11 项通过） |
| 2026-11-28 | **M3 占位落地**：`LifecycleTable.update` 每模块一行 `UpdateSlot`（`hook: Option<UpdateHook>`）；`run_update` 只跑已认领行；批位置由 pending-delete 之后移到 `commit_native_frame` 之前；`sdk_tests` 9 项通过 |
