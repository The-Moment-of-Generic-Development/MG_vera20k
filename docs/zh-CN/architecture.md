---
layout: default
title: 项目架构详解
lang: zh-CN
---

# VERA20k 项目架构详解

本文基于当前代码与仓库契约整理（分支示例：`Base-for-modders`）。若与源码冲突，**以代码为准**；各模块文件头 `//!` 与 `src/architecture_guards.rs` 是边界的强制来源。

相关入口：

- 英文代码地图：[docs/index.md](../index.md)
- 仓库契约：`AGENTS.md`
- 模拟线程与表现快照：[sim-thread.md](../sim-thread.md)
- 联机：[Networking.md](../Networking.md)
- Mod：[modding.md](../modding.md)

---

## 1. 项目定位

VERA20k 是用 Rust **从零重写** 的《红色警戒 2：尤里的复仇》引擎。目标不是把 gamemd 的软件渲染管线原样搬过来，而是：

1. **玩法与确定性**对齐零售（规则、RNG 流、帧相位、存档/校验）。
2. **表现**用现代 GPU（wgpu）批精灵/瓦片加速，同时保留原生 Z、调色板、SHP/VXL 语义。
3. **扩展**（Ares / Phobos / VeraX / NPatch / NPBUG）可由数据或 feature 打开，**原版行为为默认**。

`Base-for-modders` 是偏 Modder/Ares 集成的工作线（相对 `main` 另有独立提交），**架构与 `main` 同一套分层**，不是另一套引擎。

---

## 2. Workspace 与产物

根目录 `Cargo.toml` 声明 workspace。源码路径刻意保持在 `src/...`，便于回溯与工具对齐。

| Crate | 位置 | 职责 |
|--------|------|------|
| **vera20k-core** | `src/Cargo.toml` → `src/core_lib.rs` | 无 GPU 的引擎核心：`util` / `assets` / `rules` / `map` / `sim` / `net`、headless、skirmish 启动。工具：`sim-bench`、`parity-digest`、`snapshot-layout` 等。 |
| **vera20k** | 根 `Cargo.toml`，bin `src/main.rs` | 客户端：`app` / `render` / `ui` / `audio` / `asset_tools`。依赖 core，并 **re-export** core 模块，使 `crate::sim::…` 路径统一。 |
| **vera20k-gui** | `gui/` | 与引擎解耦的保留模式 GUI 库（主机喂图/字/输入并自行绘制）。 |
| **vera20k-relay** / **relay-protocol** | `services/` | 在线认证 UDP 中继与协议编解码（默认成员之外）。 |
| **vera20k-android** | `android/` | NativeActivity `cdylib` → `vera20k::entry`。 |

拆成 core / client 的原因：改渲染或 UI 时不必重编整棵模拟图；反之亦然。

主要 feature（客户端转发到 core）：`wasm` / `wasm-net` / `wasm-lan` / `wasm-threads`、`phobos`、`npatch`、`verax`、`npbug`、`dev-overlays`、`telemetry-dashboard`、`perf`、`debug-tools`。Ares 通常由游戏数据打开，不单独占默认 feature。

---

## 3. 分层与依赖边界

### 3.1 强制规则（`architecture_guards.rs`）

生产代码禁止下列反向依赖（例外表为空，只许收紧）：

| 层 | 禁止引用 |
|----|----------|
| `assets` | `sim`, `rules`, `map`, `render`, `ui`, `app` |
| `util` | `sim`, `rules`, `map`, `render`, `ui`, `app` |
| `rules` | `sim`, `map` |
| `map` | `sim`, `render`, `app`, `net`, `ui` |
| `render` | `app` |
| `ui` | `app`, `render`（及已退役的 `skirmish_scenarios`） |
| `sim` | `render`, `ui`, `audio`, `net` |

**硬约束：** `sim/` 永不依赖表现层 / 音频 / 网络。玩法权威只在模拟；表现只读。

另有：源文件行数上限、确定性敏感 API 护栏、生产帧只能经 `SimRuntime` 推进、测试夹具不得 `include_str!`/`include_bytes!` 进产物等。

### 3.2 允许依赖（意图）

```text
util, assets          ← 最底层（格式/工具，无游戏语义）
        ↑
      rules           ← INI / RuleSet
        ↑
       map            ← 地图、theater、RMG、静态触发定义
        ↑
       sim            ← 确定性世界（可读 rules/map/util）
        ↑
   net（锁步/传输）    ← 可读 sim；不持有玩法权威
        ↑
   ui（视图模型）      ← 可读 sim；不画 GPU
        ↑
   render             ← 可读 assets/map/rules/sim 与 ui 视图模型；不可依赖 app
        ↑
   app                ← 编排窗口、输入、加载、存档、sim↔render↔audio↔net
```

数据流方向：

```mermaid
flowchart LR
  Input[输入 / 网络命令] --> App
  App -->|Command| Sim[Simulation / SimRuntime]
  Sim -->|只读状态 / 快照| Presentation[presentation]
  Presentation --> Render[wgpu BatchRenderer]
  Sim -->|音效事件| Audio
  App --> Net
  Net -->|锁步命令| Sim
```

---

## 4. 核心运行时：Simulation 与帧相位

### 4.1 关键类型

| 类型 | 位置 | 作用 |
|------|------|------|
| `Simulation` | `sim/world/mod.rs` | 可变玩法状态与对象生命周期 |
| `SimRuntime` | `sim/runtime.rs` | `Simulation` + 本局 `SimResources`（`RuleSet` 等）；`Send` |
| `GameEntity` | `sim/game_entity.rs` | 单个 Techno 的组件与运行时状态 |
| `advance_frame` | `SimRuntime` → `advance_app_frame` → `advance_master_frame` | 生产路径唯一推进入口 |

### 4.2 Master frame（`sim/world/master_frame.rs`）

形状对齐原版 `Main_Tick`。`LOGIC_STEPS` 共 20 步，其后是 late region：

| 顺序 | 步骤 | 含义（摘要） |
|------|------|----------------|
| 1 | SessionCommands | 本帧到期的会话命令入队 |
| 2 | AdmitCommands | 命令接纳、Logic 前钩子 |
| 3 | Triggers | 触发器 |
| 4 | Shroud | 黑幕生长 / 待隐藏 / 雾再生 |
| 5 | Lighting | 场景光照过渡 |
| 6 | OreGrowth | 矿生长 |
| 7 | BombList | 炸弹列表 |
| 8 | Kamikaze | 失控导弹等 |
| 9 | TeamScript | 团队脚本 AI |
| 10 | DiskLasers | Disk / 探照 / 激光 AI 钩子 |
| 11 | LightningStorm | 风暴及关联超级武器表现钩 |
| 12 | Radiation | 辐射场等 |
| 13 | LogicVector | 活动对象 AI / 任务 / 运动 |
| 14 | Wakes | 水面尾迹 |
| 15 | Vision | 视野与间隙发生器 |
| 16 | TerrainNavigation | 发布地形导航与污渍变更 |
| 17 | LocalAnims | 本地动画 AI |
| 18 | IonBlasts | 离子等 |
| 19 | CrateRegen | 箱子再生计时 |
| 20 | Factories | 工厂扫尾 |

**Late region**（`run_late_region`）：House 更新 → 网络 `Queue_AI` 交换与校验和比较 → 帧提交 → 统一 pending-delete。可因结局语音等待、网络等待、校验模态 **挂起**；恢复只重入尾部，不重跑 Logic。

子系统目录（非穷尽）：`combat/`、`movement/`、`pathfinding/`、`production/`、`mission/`、`vision/`、`superweapon/`、`miner/`、`aircraft/`、`particles/`、大量 Ares 相关模块等。

---

## 5. 应用层帧循环（app）

入口：`winit` 的 `ApplicationHandler`（`app/handler.rs`）。窗口在 `resumed` 中延迟创建；`RedrawRequested` / `about_to_wait` 驱动工作。

### 5.1 一帧概要（`app/frame.rs` `render_frame`）

1. 开场动画 / 电影等短路。
2. **`service_match_runtime`**：按 `frame_pacer` 接纳 catch-up tick（有 ticks/时间预算）。
3. 可选 `FramePass::Probe`：只服务对局，画面未变则可不重画。
4. `gpu.acquire_frame` → 屏幕分发 → **进局则** `presentation::render::render_game` → submit / present。
5. 桌面可用 `render/frame_handoff` 异步提交；WASM 同步 present。

### 5.2 模拟与绘制解耦（`docs/sim-thread.md`）

- 模拟可在专用线程 `SimHost::lend` 上跑；主线程画上一帧的 **PresentationFrame + world 镜像**。
- 绘制路径不得写 live world；`architecture_guards` 与 debug 拷贝护栏强制这一点。
- 帧内仍有必须按原版顺序插入的客户端边界（音效前缀、结局等待、规划命令回写、网络交换等），见 `frame_effects`。

### 5.3 app 内主要职责块

| 区域 | 职责 |
|------|------|
| `frontend/` | 壳层菜单流 |
| `loading/` / `match_bootstrap` | 加载规则与地图、进入对局 |
| `match_runtime/` | tick、网络、会话边界 |
| `presentation/` | 快照、实例构建、sidebar/HUD、对局渲染编排 |
| `input/` | 相机、选中、命令编码 |
| `persistence/` | 配置与存档 |
| `mods/` / `mod_files` | Mod 目录与一致性 |

---

## 6. 渲染架构（render + presentation）

### 6.1 技术栈

- **wgpu**（Vulkan / DX12 / Metal；浏览器 WebGPU，可降 WebGL2）
- **winit** 窗口
- **无 egui**：UI 为自研 chrome + `parley`/`swash` 文字
- 主路径：**实例化贴图四边形**（`BatchRenderer` + `batch_shader.wgsl` 等）

### 6.2 职责切分

| 部分 | 谁做 |
|------|------|
| 视野剔除、世界→屏幕、分层计划、VXL 矩阵/span、shroud CPU 重建、特效几何 | **CPU**（presentation / 部分 render 准备） |
| 四边形光栅、深度测试、调色板采样、全屏合成 | **GPU** |
| 震屏等 | 多为 CPU 改相机/present 偏移 |

因此大规模场景下常见瓶颈是 **CPU 准备链与 presentation 快照**，而不是 GPU 填充。

### 6.3 对局内绘制相位（`app/presentation/render`）

典型 7 段：世界实例 → debug → shroud ABuffer → UI 实例 → sidebar → 上传 instance buffer → `dispatch_draw_passes`。

深度：零售风格 `native_z`（种子、梯度、frag depth）。显示粗层：`DisplayLayer`（地下/地面/空中等）。相机：`camera_x/y` + `zoom_level`；缩放时常先 1:1 构图再 upscale。

### 6.4 资源形态

- **SHP / 地形 TMP**：图集 + GPU blit
- **VXL**：CPU 原生姿态准备 → GPU/CPU 栅到 pose 页 → 再当精灵画
- **调色板**：索引纹理 + 阵营 remap / 光照表
- **Shell / 加载**：可有 RGB565 边界（`shell_surface_present`），战术主路径为 GPU 合成

---

## 7. UI 与 GUI 库

| | `src/ui/` | `gui/`（vera20k-gui） |
|--|-----------|----------------------|
| 角色 | YR 形菜单、侧栏几何、gadget、对局 UI 模型 | 通用保留模式控件树 |
| 依赖 | 可读 sim；不可依赖 render/assets/net | 不依赖引擎 |
| 绘制 | 由 app/render 根据视图模型绘制 | 主机用引擎渲染器绘制 |

局外界面逐步迁到 GUI 库；战术 HUD / sidebar 仍以引擎 presentation + `ui/sidebar` 为主。布局可通过 `veraui.ini` 等调整（见 [interface-layout.md](../interface-layout.md)）。

---

## 8. 资源、规则与地图

### 8.1 加载链（简述）

1. **`ProcessAssets` / `AssetManager`**：进程级 MIX 与资源租赁。
2. **`assets/`**：只解析格式（`.mix` `.shp` `.vxl` `.pal` `.tmp` `.csf` `.aud` Bink…），不含玩法。
3. **`rules/`**：按零售顺序叠 INI（RULESMD → 语言规则 → 模式 → 地图 → AIMD…），产出本局 `RuleSet`。
4. **`map/`**：地图包、theater、解析地形、RMG、触发器静态定义；运行时触发在 sim。
5. **`match_bootstrap` / loading**：装入 `SimRuntime`，进入 InGame。

### 8.2 Mod

- 目录叠加与清单：`docs/modding.md`
- Ares：数据 / `ares.mix` 驱动
- Phobos：常需 `--features phobos`
- VeraX / NPatch / NPBUG：各自 feature 与文档

---

## 9. 网络

### 9.1 引擎内 `net/`（core）

锁步模型：交换的是 **命令**，各端跑同一套确定性 sim。模块含 UDP、可靠层、事件包、命令交换、LAN 消息等。App 侧有 `lan_service`、`match_runtime` 网络部分、WOL/在线壳。

### 9.2 在线中继（services）

- HTTPS 大厅（账号、房间、地图传输、构建/规则摘要）
- 认证 UDP 中继：有序命令流与对局时钟；**模拟仍在客户端**
- 细节见 [Networking.md](../Networking.md)、`services/relay/README.md`

浏览器：`wasm-net` / `wasm-lan`（见 wasm 文档）。

---

## 10. 确定性、RNG 与哈希

| 机制 | 说明 |
|------|------|
| 定点数 | 优先 `SimFixed`；浮点仅在有原生语义证据处保留 |
| 三条 RNG 流 | Scenario / Main / MapGen（`SimRng`）；错流会污染后续一切抽取 |
| 进程 MainRng | 表现/音频可走 `Arc<Mutex<_>>`；与存档哈希隔离（线程化时语音/激光抖动顺序可与单线程不同） |
| `state_hash()` | 诊断用全局状态折叠；常玩约每 15 帧；测试可每帧 |
| 多人校验和 | 与诊断哈希分离的逐帧 sync checksum |

表现层不得成为玩法权威，也不得偷偷改动决定性状态。

---

## 11. 音频与其它客户端子系统

- **`audio/`**：rodio；消费 sim/帧效果发出的事件，不反写玩法。
- **`i18n/`**：VERA 文案叠在零售 CSF 上（`[VERA] Language=`）。
- **`web/` / entry**：浏览器与桌面/Android 启动差异。
- **诊断**：`dev-overlays`、telemetry dashboard、`perf` CSV 等可选。

---

## 12. 性能画像（架构视角）

| 相对偏重 | 相对偏轻 |
|----------|----------|
| Sim tick（大规模单位） | GPU 填充 / 着色 |
| Presentation 快照与 world copy | 单次 instance draw |
| CPU 剔除、实例拼装、VXL/shroud 准备 | 复杂 3D 光照管线（本引擎没有） |

优化应优先：**增量快照、少拷贝、复用 instance、缩小失效范围、并行准备**；不要假设「换更重 GPU API」能解决主瓶颈。

---

## 13. 目录速查

```text
MG_vera20k/
  Cargo.toml              # 客户端 + workspace
  src/
    Cargo.toml            # vera20k-core
    core_lib.rs           # core 库根
    lib.rs                # 客户端库根（re-export core）
    main.rs               # 游戏入口
    architecture_guards.rs
    sim/ render/ app/ ui/ audio/ net/   # 见上文（net/rules/map/assets 在 core）
    rules/ map/ assets/ util/
  gui/                    # vera20k-gui
  services/relay*/        # 在线中继
  android/                # Android 壳
  docs/                   # 功能与协议文档
  tools/                  # 测试分组、oracle、wasm 构建等
```

---

## 14. 阅读代码的推荐顺序

1. `AGENTS.md` + `architecture_guards.rs`（边界）
2. `sim/runtime.rs` + `sim/world/master_frame.rs`（一帧玩法）
3. `app/handler.rs` + `app/frame.rs`（窗口与帧循环）
4. `app/presentation/render/mod.rs` + `render/batch.rs`（怎么画）
5. `docs/sim-thread.md` + `docs/Networking.md`（线程与联机）
6. 按需求深入 `combat/`、`movement/`、`rules/`、`modding.md`

---

## 15. 文档维护说明

- 本文描述 **架构与数据流**，不替代各功能专题文档（战役清单、Phobos 键、菜单参考等）。
- 新增跨层依赖必须先改归属或下沉类型，**禁止**往 `FROZEN_EXCEPTIONS` 加项。
- 更新帧相位或网络权威时，请同步改正文第 4 / 9 节与对应模块头注释。
