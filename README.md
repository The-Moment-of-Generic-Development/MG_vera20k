# VERA20K —— 引擎开发文档

VERA20K 是《命令与征服：尤里的复仇》引擎（`gamemd.exe`）的跨平台 Rust 重写，直接使用原版零售规则与
素材。默认不开任何选项时，它玩起来与原版一致；它同时是为大战设计的：**500×500 地图上 20,000 个单位、
30 名玩家**，老机器也能跑。

这份 README 是开发入口：源码怎么分、一帧模拟怎么跑、这次重构改了什么。玩家向的 README（下载与安装、
截图、各语言版本）已归档到
[docs/archive/readme-player-2026-12-01/README.md](docs/archive/readme-player-2026-12-01/README.md)。

**[AGENTS.md](AGENTS.md) 是每次改动的契约**：引擎的优先级、gamemd 行为的取证规则、零售数据与 INI 规则、
扩展与联机规则，以及验证方式。

## 构建与运行

需要 Rust 1.97 或更新（rustup 安装）、Git、原生依赖的 C/C++ 工具链（Windows：Visual Studio 的 C++
生成工具；macOS：`xcode-select --install`；Debian/Ubuntu：
`sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config`），以及仓库工具用的
Python 3.12 或更新。

VERA20K 不附带任何游戏文件，需要指向一份已安装的《红色警戒 2：尤里的复仇》：

```sh
git clone https://github.com/YuriPlanet/vera20k.git
cd vera20k
python -m tools.prepare_checkout          # 生成本机忽略的 ini/ 与 config.toml
# 编辑 config.toml：ra2_dir = "/path/to/Red Alert II"（或导出 RA2_DIR）
```

构建与运行一律走仓库的 Cargo runner，不要直接用裸 `cargo`：

```sh
python -m tools.cargo_run -- build --release --bin vera20k
python -m tools.cargo_run -- run --release --bin vera20k
```

`tools/cargo_run.py` 让协作的多个 worktree 串行编译（一次编译持锁，两个会话不会互相抢 `target/`）、
给测试线程 16 MiB 栈，并在编译期间源码发生变化时拒绝把结果当作 labeled validation。

常用检查：

```sh
# 定向测试组：写模块路径（从 crate 根起），只编译这一组
python -m tools.cargo_run -- test -p vera20k-core --lib sim::world::
python -m tools.cargo_run -- test -p vera20k --lib 'app::'
# 客户端仍能对着 core crate 构建
python -m tools.cargo_run -- check -p vera20k --lib --bins
```

一条没有匹配到任何测试的 run 视为失败。新测试模块用 `python -m tools.group_tests tag` 落组；可选能力
（`phobos`、`npatch`、诊断构建）用 `python -m tools.capability_tests build <name>` 编译、
`focus <name>` 跑它的测试。截图与试玩用 `--profile fast`，只有计时用 `--release`。其余工具索引在
[tools/README.md](tools/README.md)。

## 仓库结构

```
src/                      vera20k-core —— 无 GPU 的引擎
  core_lib.rs             crate 根：util、assets、rules、map、sim、net、场景入口
  sim/                    模拟：状态、帧、模块、锁步、快照
    world/                Simulation、主帧、生成、生命周期
    mod_api/              模块 SDK：注册面、调用表、UpdateCtx / ReleaseCtx
    module_rows.rs        每模块的行表（ModuleRows、ModulePool<T>）
    module_members.rs     位图之上的按模块稠密 id 表
    entity_store.rs       实体存储、槽位、句柄、释放状态
  rules/  map/  assets/  net/  util/
  bin/sim-bench.rs        无头 release 基准（20k / 30 房那一跑）
  bin/asset.rs            素材浏览与 INI 查询
app/  render/  ui/  audio/  asset_tools/   vera20k —— 客户端外壳
src/main.rs               游戏二进制
gui/                      设置启动器
services/relay/           中继服务器；services/relay-protocol/ 共享协议
android/                  Android 宿主
```

拆成两个 crate，是为了让一次改动的增量重编译只落在自己的依赖图里：`vera20k-core`
（`src/Cargo.toml`）装必须无头的东西，`vera20k` 装客户端。`sim/` 从不引用 `render/`、`ui/`、
`audio/` 或 `net/`；表现层读模拟状态，反过来不成立。

## 架构

```
                       +----------------------------+
  平台宿主         ---> |  app / ui / audio / render  |   vera20k（客户端）
  (Windows, Linux,     |  输入、外壳、绘制           |
   macOS, wasm)        +--------------+-------------+
                                      | 命令进，事实出
                       +--------------v-------------+
                       |      sim（Simulation）      |   vera20k-core
                       |  状态、帧、模块             |
                       +---+----------+----------+---+
                           |          |          |
                    rules + map   net（锁步）   assets（MIX、INI、美术）
```

模拟拥有全部权威状态，以及任何会改变状态的决策。客户端提交命令与不可变输入，然后消费一帧返回的事实
（`SimRuntime::advance_frame`），而不是伸手进模拟的临时队列。

模拟内部，一帧由 `Simulation` 编排，玩法状态放在 `ObjectSubstrate` 里：

```
Simulation
  session      帧计数、tick 毫秒、规则策略
  houses       HouseClass 状态、金钱、生产队列
  substrate    entities    EntityStore     行按 SlotRef 定位，句柄带代数
               module_rows ModuleRows      每个条件 builtin 模块一条 ModulePool<T>
                            members        ModuleMembers：每个模块带该位的 id 表
               occupancy   terrain 格子归属
  module_assembly  本局装配的 catalog + SDK 表（调用表、更新链）
```

- **EntityStore** 按类分块存放实体行：`classes: [ClassSlab; 4]`，每块 256 个 cell，每个 cell 带代数，
  空闲用 LIFO 链。`SlotRef { class, slot }` 指存储位置；`EntityHandle { slot, generation }` 指一条活行，
  cell 被复用后自动过期。读句柄指的行只能走 `row(handle.slot)`。
- **ModuleRows** 拥有每个条件模块的状态（behind-anim、Ares super、voxel recoil、damage fires、
  low-bridge tube、rocking、invulnerability、bomb、capture、slave、cloak、spawn、disguise、miner）。
  实体只留声明位。
- **ModuleMembers** 是那张位图的稠密侧表：每个 `ModuleIndex` 一条按存储序升序的 id 列表，外加每个 id 的
  位掩码。它从不存盘；读档时从实体位图重建。
- **mod_api** 是模块 SDK：编译期注册面、每局的 `CallTable`/`LifecycleTable`，以及模块能看到的
  `UpdateCtx`/`ReleaseCtx`。模块认领槽位；帧只对这些实体的声明跑它们的更新钩子。

## 帧流程

`Simulation::advance_master_frame`（`src/sim/world/master_frame.rs`）是每个 app、无头、回放与
fixture 帧都跑的同一笔 `Main_Tick` 形事务。它按顺序访问具名的 `FrameStep`：

```
LOGIC（尾段之前）
  SessionCommands → AdmitCommands → Triggers → Shroud → Lighting → OreGrowth
  → BombList → Kamikaze → TeamScript → DiskLasers → LightningStorm → Radiation
  → LogicVector   对象遍历：每个活对象更新，然后认领了更新槽的模块按声明跑（UpdateCtx）
  → Wakes → Vision → TerrainNavigation → LocalAnims → IonBlasts → CrateRegen → Factories

TAIL（可挂起再恢复，且不重放更早的步骤）
  Houses → FrameCommit → PendingDelete

帧末最后一次写行之后（仅 debug 构建）
  debug_check_module_rows   每条模块行都带声明位，每个位都指向本局表里的行
  debug_check_members       成员表的槽位指向 store 已放置的行
```

步骤名来自原生的 `LogicClass::PerTickUpdate` 链，所以每一步的 gamemd 地址都留在源码里。尾段可以让整帧
挂起（House 结果等待、网络等待、校验和弹窗）；恢复时从尾段继续，不重放更早的步骤。凡 VERA 故意与
gamemd 不同之处——存储序、批量更新、sim-scale 简化——代码就在改动旁边写明，并在 PR 里记录。

## 本分支的改动

`refactor` 分支保持玩法行为与快照不变，替换实体的表示方式。各期记录在
[docs/zh-CN/Plan.md](docs/zh-CN/Plan.md) §8。

| 期 | 改动 |
| --- | --- |
| E30–E44 | 条件模块的状态从 `GameEntity` 搬进 `ModuleRows`：每个模块一条 `ModulePool<T>`，实体只留位。 |
| E33 | 冻结 builtin 更新顺序：`plan_update_order` 的 builtin 段按模块编号排序，并断言编号连续。 |
| E45 | `ModuleMembers`：按模块的稠密 id 表（§2.5.1），每次写位时同步维护，行走不再过滤整张实体表。 |
| E46 | 实体行池化：`Vec<Option<GameEntity>>`，不再每实体一个 `Box`。 |
| E47 | 实体存储簇化：按类分块 slab、带代数的 `SlotRef`/`EntityHandle`，成员表按 `(class, slot)` 索引。 |
| E48 | 类尾巴段布局：带类尾巴行的模块把存储放进核心态旁边。**搁置**（2026-12-01）：接缝已在、表仍为空，等 cache-miss 计数器可取且 profile 证明值得再启。 |
| E49 | 模块行走直接交出要读的行句柄（`UpdateCtx::own_rows`），行走不再按 id 二次查找。 |
| E50 | 死亡 phase 表：`uninit_with_context` 的析构体拆成 `removal_phases.rs` 的 24 条 `RemovalPhase`，按原语句序；驱动只剩 classify → spotlight → 建 ctx → 跑表。 |
| E51 | 表序 golden（`RemovalStep { name, run }` + 可选顺序水龙头）与 `Presence` 四态读模型（由两个原生字节派生，不加存储）。 |
| E52 | 合并死亡入口：**判定不做**——三条入口是三个原生调用点，GameState 各异；重复 Limbo 已有 AlreadyLimbo 早返回。 |
| E53 | 热模块接链：**判定不做**——`unit_ai` 由约 20 个逐对象 step 组成，无一状态在模块池；VoxelRecoil 受 `quiet` 门控且搬动改同 visit 序。 |

## 不变式

1. **模块的位就是它的声明。** `declared_bits` 在生成、类型转换、读档与换表四处盖位；帧末闸门双向断言
   行与位一致。
2. **模块编号 = 位图位 = 表下标。** builtin 是 `#[repr(u8)]` 的判别值，只允许追加；外部模块从
   `BUILTIN_MODULE_COUNT + 规范序` 起。
3. **位不存盘。** 快照只存清单加哈希；读档时位图与成员表都由行重建。
4. **存储序与活动序是两回事。** 一次行走按槽位序访问某模块的实体，在所有平台上都确定。
5. **释放中不等于活着。** `SlotState` 是 `Alive → Releasing → Released`；释放中的槽位不会再被当作
   模块属主交出，它的行只被忘记一次。
6. **表现层不能推动模拟。** RNG 抽取、计时器写入与更新顺序只取决于模拟状态与被准入的命令。
7. **纯布局改动不改变 state hash。** 20k 基准的末帧哈希在改动前后必须相同。

## 20,000 单位下的度量

性能工作每条链只在最后测一次，用 release 构建：

```sh
python -m tools.cargo_run -- build --release -p vera20k-core --bin sim-bench
target/release/sim-bench --ra2-dir "$RA2_DIR" --map Death.mmx --scenario march \
    --units 20000 --houses 30 --ticks 1800 --frame-hashes /tmp/before.txt
```

模拟改动必须让末帧 state hash 不变；报告帧时间与哈希。`--scenario match` 与 `skirmish` 会跑 AI 与
完整帧集；`--frame-profile` 需要 `telemetry` feature。

## 阅读清单

- [Plan](docs/zh-CN/Plan.md)：实体/模块重构的计划、缺口与各期记录。
- [ModuleTrail 提案](docs/zh-CN/ModuleTrail-proposal.md)：模块链设计与版本记录。
- [引擎总览](docs/index.md)：代码布局与各部分的衔接。
- [开发者工具](tools/README.md)：构建、测试组、素材检查、原生对比。
- [地图观察](tools/map_observation.md)：脚本化场景、截图与对局观察。
- [原生对比](tools/native_oracle.md) 与 [Ghidra 流程](docs/ghidra-workflow.md)：如何确立 gamemd 的行为。
- [Modding 指南](docs/modding.md)、[INI profiles](docs/ini-roots.md)，以及扩展文档
  （[Ares](docs/ares.md)、[Phobos](docs/phobos.md)、[NPatch](docs/npatch.md)、[VeraX](docs/verax.md)）。
- [WebAssembly 预览](docs/wasm.md) 与 [Networking](docs/Networking.md)。

## 贡献

贡献者可以负责引擎的某个区域，有较大的自由去做推动 VERA20K 前进的改动。维护者协助评审、集成与合并，
贡献完整署名。动手前先读 [AGENTS.md](AGENTS.md)；讨论在
[Discord](https://discord.gg/kmjRUn5m5F) 与 QQ 群（1097193563）。

绝大部分代码由 AI 编码代理编写：它们研究原版引擎，把它的行为移植到 Rust，并用对比工具与试玩验证。

管理员：[hrusten](https://github.com/hrusten)、[996666925](https://github.com/996666925)、
[EncoreAlpha](https://github.com/EncoreAlpha)、[HaoJun0823](https://github.com/HaoJun0823)、
[libi](https://github.com/libi)、[zzzzzzh123](https://github.com/zzzzzzh123)。

## 许可与法务

Copyright © 2026 Halvor Nikolai Rusten 与 VERA20K 贡献者。以 [GPLv3](LICENSE-GPL) 加
[附加条款](LEGAL.md#additional-terms) 发布。本仓库不含任何游戏文件。Command & Conquer 与 Red Alert
是 Electronic Arts Inc. 的商标。分享、出售或 fork VERA20K 之前请读[法务说明](LEGAL.md)。致谢与捐赠信息
见[归档的玩家 README](docs/archive/readme-player-2026-12-01/README.md)。
