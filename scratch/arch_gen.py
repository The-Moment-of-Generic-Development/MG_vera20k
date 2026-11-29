
import os, math
from PIL import Image, ImageDraw, ImageFont

OUT = os.path.join(os.getcwd(), "scratch"); os.makedirs(OUT, exist_ok=True)
def F(b=False, s=20):
    return ImageFont.truetype("C:/Windows/Fonts/msyhbd.ttc" if b else "C:/Windows/Fonts/msyh.ttc", s)
C = {
 "done": ("#dff3e3", "#3f9a58"), "plan": ("#fff3d6", "#c99a2e"),
 "gap": ("#fde2e1", "#c0483f"), "today": ("#e9edf2", "#69737f"), "neutral": ("#eef2f7", "#5b6b82"),
 "store": ("#e6ecfb", "#4a63a8"), "sdk": ("#efe6fb", "#7350ad"), "bg": "#ffffff",
 "ink": "#1c2430", "sub": "#33404f", "muted": "#6b7789", "red": "#c0483f",
}
def wrap(d, text, f, w):
    lines, cur = [], ""
    for ch in text:
        if d.textlength(cur+ch, font=f) > w: lines.append(cur); cur = ch
        else: cur += ch
    if cur: lines.append(cur)
    return lines

def box(d, x, y, w, h, title, body="", kind="neutral", tf=21, bf=16, pad=12):
    fill, stroke = C[kind]
    d.rounded_rectangle([x,y,x+w,y+h], 10, fill=fill, outline=stroke, width=2)
    ft, fb = F(True, tf), F(False, bf)
    ty = y + pad
    for ln in wrap(d, title, ft, w-2*pad):
        d.text((x+pad, ty), ln, font=ft, fill=C["ink"]); ty += tf+4
    ty += 4
    for para in body.split("\n") if body else []:
        for ln in wrap(d, para, fb, w-2*pad):
            d.text((x+pad, ty), ln, font=fb, fill=C["sub"]); ty += bf+4
    return (x, y, w, h)

def arrow(d, p1, p2, label="", lf=15, color="#4a5568"):
    d.line([p1,p2], fill=color, width=3)
    ang = math.atan2(p2[1]-p1[1], p2[0]-p1[0]); L, sp = 13, 0.42
    d.polygon([p2, (p2[0]-L*math.cos(ang-sp), p2[1]-L*math.sin(ang-sp)),
               (p2[0]-L*math.cos(ang+sp), p2[1]-L*math.sin(ang+sp))], fill=color)
    if label:
        f = F(False, lf); tw = d.textlength(label, font=f)
        mx, my = (p1[0]+p2[0])//2, (p1[1]+p2[1])//2
        d.rectangle([mx-tw/2-4, my-12, mx+tw/2+4, my+12], fill=C["bg"])
        d.text((mx-tw/2, my-10), label, font=f, fill=color)

def panel(d, x, y, w, h, title, sub=""):
    d.rounded_rectangle([x,y,x+w,y+h], 14, outline="#c9d2de", width=2)
    d.text((x+16, y+10), title, font=F(True, 26), fill=C["ink"])
    if sub: d.text((x+16, y+46), sub, font=F(False, 16), fill=C["muted"])

# ---------- Figure 1: layered overview ----------
W, H = 1900, 1340
im = Image.new("RGB", (W,H), C["bg"]); d = ImageDraw.Draw(im)
d.text((40, 26), "VERA20k 架构总览（refactor 分支 · 模块轨道 E1–E29 已落地 · 2026-11-29）", font=F(True,38), fill="#141a22")
d.text((40, 78), "绿 = 已接通；橙 = 设计已定、代码未落地；灰 = 今天在跑、待替换；红 = 设计未定", font=F(False,19), fill=C["muted"])

panel(d, 30, 120, 430, 700, "表现层 vera20k", "app / render / ui / audio / asset_tools")
box(d, 52, 210, 386, 120, "app 编排", "SimRuntime 是唯一生产帧入口\n命令 → sim → 只读快照 → 画面")
box(d, 52, 350, 386, 120, "render / ui / audio", "只读实体与 store 视图\n不回写模拟")
box(d, 52, 490, 386, 120, "telemetry / diagnostics", "经 Simulation::miner_status\n不再直连 miner_store", "done")
box(d, 52, 630, 386, 90, "边界", "sim 不依赖上面任何一层（architecture_guards）", "neutral", 20, 15)

panel(d, 500, 120, 1030, 700, "引擎 vera20k-core", "util / assets / rules / map / sim / net")
box(d, 522, 205, 986, 90, "rules：零售 INI 分层读取（RULESMD → LANGRULE → 模式 INI → 地图）",
    "Ares 由 rules.ares() 数据开关；Phobos 是编译特性，能力编译进来才可被数据启用", "neutral", 21, 16)
box(d, 522, 325, 300, 165, "构造管线", "InstallCtx\n→ INSTALL_PHASES（17）\n→ sdk.run_construction\n→ sync_module_bits", "done", 21, 16)
box(d, 836, 325, 300, 165, "帧推进", "20 步 LOGIC_STEPS\n→ late region\n→ run_update（声明链）\n→ pending-delete\n（钩子带模块身份与 id 列表）", "done", 21, 16)
box(d, 1150, 325, 358, 165, "生命周期（今天在跑）", "uninit_with_context（928 行）\n手写串完所有释放\n替换目标：死亡 phase 表", "today", 21, 16)
box(d, 522, 520, 986, 110, "net：逐帧 sync checksum / relay / 大厅；诊断 state_hash 与之分离",
    "确定性：SimFixed 优先 + 三条 RNG 流（Scenario / Main / MapGen）", "neutral", 21, 16)
box(d, 522, 650, 320, 112, "PackDirectory（编译期）", "每个已编译 pack 一行\nentry / 规范名 / probe / register", "done", 18, 14)
box(d, 862, 650, 320, 112, "ModuleTable（每局）", "builtin 固定前缀 + external 规范序\n索引 = 位图位号（跨机一致）\n每局按 INI 声明裁剪", "done", 18, 14)
box(d, 1202, 650, 306, 112, "ApiSnapshot（冻结）", "capabilities / 构造·更新·释放链 / hash\n进 digest 与存档 manifest", "done", 18, 14)

panel(d, 500, 860, 1030, 400, "实体与存储（双轨）", "GameEntity 仍是胖实体；只有矿车迁出，且字段仍是权威")
box(d, 522, 950, 480, 140, "GameEntity（serde 存档）", "身份 + 类型 + 位置 + 生命\n+ 既有 Option<Box<模块>>（多数仍在）\n+ modules: ModuleBits（写点 = 盖章 + note_module）", "done", 21, 16)
box(d, 1022, 950, 486, 140, "ModuleRegistry / ModuleBits", "编号 = 位图位号 = 表下标\nbuiltin：repr(u8) 判别值，只能追加\nexternal：BUILTIN_COUNT + 名序\n位图 u64 上限 64；存档只存清单", "done", 21, 16)
box(d, 522, 1110, 480, 130, "ObjectSubstrate.entities: EntityStore", "id → GameEntity，槽 + 代数\n（EntityStore 仍是主要形态）", "store", 21, 16)
box(d, 1022, 1110, 486, 130, "ObjectSubstrate.miner_store: MinerStore", "ModulePool<Miner>（槽 + 代数），不序列化\n每帧按位重建，对外 API 不变", "store", 21, 16)

panel(d, 1560, 120, 310, 700, "扩展 SDK", "v2 · M0-M2 + 每局表 / 快照 已落地")
box(d, 1580, 205, 270, 92, "catalog", "builtin 20 + pack 3\nregister_builtin / register_packs", "done", 19, 15)
box(d, 1580, 312, 270, 92, "ModuleRegistrar", "lifecycle(caps)\nprovide(name, callee)", "done", 19, 15)
box(d, 1580, 419, 270, 92, "merge_claims", "→ Result<SdkTables>\n重名/空名/重复全部拒绝", "done", 19, 15)
box(d, 1580, 526, 270, 132, "SdkTables", "LifecycleTable：构造 2|3\n更新 / 释放按声明链\nCallTable：miner.status\n快照：ApiSnapshot（E4）", "done", 19, 15)
box(d, 1580, 673, 270, 118, "调用面", "query → QueryCtx（只读 StoreSet）\n→ ReflectValue（Any 只读）\nSimulation::miner_status", "done", 19, 15)

arrow(d, (430, 300), (520, 250), "命令 / 帧")
arrow(d, (1700, 791), (1230, 1110), "取数（冷路径）", 14)
arrow(d, (760, 774), (760, 900), "构造 / 帧 写这两个池", 14)
d.text((40, 1268), "已落地（E1–E29）：①编号契约 ②位=声明 + 10 个类型门 + 位 0 行 1 闸门 ③存档清单与哈希 ④每局装配表 + 更新链 ⑤ApiSnapshot / digest / parts ⑥释放状态机 + 消费式句柄 + 隔离层 ⑦MinerStore 稠密池",
       font=F(False,17), fill=C["plan"][1])
d.text((40, 1298), "仍缺：①每模块稠密侧表（现 O(全部实体) 过滤）②死亡 phase 表 + 统一级联（需 golden trace）③其余 10 个类型门 ④地图层模块声明进联机协议",
       font=F(False,17), fill=C["red"])
im.save(os.path.join(OUT, "arch-overview.png"))

# ---------- Figure 2: four pipelines ----------
W2, H2 = 1900, 1640
im2 = Image.new("RGB", (W2,H2), C["bg"]); d2 = ImageDraw.Draw(im2)
d2.text((40, 26), "四条管线现状（同一份代码，四种时态）", font=F(True,38), fill="#141a22")
d2.text((40, 78), "实线 = 已实现并验证；橙 = 设计已定、未落地；灰 = 今天在跑、待替换；红 = 设计未定", font=F(False,19), fill=C["muted"])

# A construction
panel(d2, 30, 120, 1840, 330, "A. 构造：17 条原生 phase + 扩展注册钩子",
      "src/sim/world/world_spawn/construction.rs:153 · INSTALL_PHASES 在 construction_phases.rs:383")
box(d2, 52, 215, 210, 120, "InstallCtx", "interner / session /\nhouses / ge / obj /\nrules / origin", "neutral", 19, 15)
box(d2, 282, 215, 240, 120, "INSTALL_PHASES", "17 条，序 = 原生语句序\n每条注明原生函数地址", "done", 19, 15)
box(d2, 542, 215, 360, 120, "run_construction", "按注册序批跑 pack 钩子\nAres → attach_effect → shield", "done", 19, 15)
box(d2, 922, 215, 230, 120, "sync_module_bits", "盖章：派生位\n写点：盖章 + note_module", "done", 18, 14)
box(d2, 1172, 215, 300, 120, "ares_after_runtime_construct", "Ares Init 尾段\n在 sync 之后、零售序内", "neutral", 16, 14)
box(d2, 1492, 215, 356, 120, "产物", "GameEntity 字段 + MinerStore 行\n+ 位图（盖章后由安装器补记）", "done", 19, 15)
for a,b in [((262,275),(282,275)),((522,275),(542,275)),((902,275),(922,275)),((1152,275),(1172,275)),((1472,275),(1492,275))]:
    arrow(d2, a, b)
d2.text((52, 400), "已补：运行期安装各自记位（cloak / invuln / ares_super / behind_anim / foot tube，E26–E28）；位是行走源；老存档按清单重建", font=F(False,16), fill=C["plan"][1])

# B frame
panel(d2, 30, 470, 1840, 330, "B. 帧推进：20 步逻辑 + late region",
      "src/sim/world/master_frame.rs")
box(d2, 52, 565, 330, 130, "20 步 LOGIC_STEPS", "SessionCommands → AdmitCommands →\nTriggers → … → CrateRegen → Factories", "neutral", 19, 15)
box(d2, 402, 565, 330, 130, "late region", "House 更新 → 网络 Queue_AI\n交换/校验和 → commit_native_frame", "neutral", 19, 15)
box(d2, 752, 565, 300, 130, "pending-delete", "统一延迟销户\n本帧已死实体在此移除", "neutral", 19, 15)
box(d2, 1072, 565, 300, 130, "run_update", "lifecycle.update 按声明链跑\n钩子带模块身份 + own_entity_ids\n批在 commit 之前", "done", 19, 15)
box(d2, 1392, 565, 456, 130, "sync_miner_store", "ModulePool<Miner>：槽复用、换代数\n每帧按位重建，API 不变", "done", 19, 15)
for a,b in [((382,630),(402,630)),((732,630),(752,630)),((1052,630),(1072,630)),((1372,630),(1392,630))]:
    arrow(d2, a, b)
d2.text((52, 750), "已定：批在 commit 之前、每个钩子拿到自己的 module 与 id 列表（E23/E25）\n仍缺：UpdateCtx 仍交出整块 &mut ObjectSubstrate", font=F(False,16), fill=C["red"])

# C sdk
panel(d2, 30, 820, 1840, 335, "C. 扩展 SDK：编译期注册 -> 每局装配 -> 热查询",
      "src/sim/external_modules.rs · src/sim/sdk/{mod,reflection,store_set}.rs")
box(d2, 52, 900, 250, 110, "catalog", "builtin 20 + pack 3\n模块名/探针/注册入口", "done", 18, 14)
box(d2, 322, 900, 250, 110, "ModuleRegistrar", "lifecycle(caps)\nprovide(name, callee)", "done", 18, 14)
box(d2, 592, 900, 250, 110, "ModuleClaims", "lifecycle / provides / errors\n逐模块收集", "done", 18, 14)
box(d2, 862, 900, 250, 110, "merge_claims", "Result<SdkTables, SdkErrors>\n全量拒绝，不是 assert", "done", 18, 14)
box(d2, 1132, 900, 300, 110, "SdkTables", "LC：构造 2|3、更新 0\nCT：BTreeMap，miner.status", "done", 18, 14)
box(d2, 1452, 900, 396, 110, "query(name, CallArgs{entity}, StoreSet)", "Callee::Query(fn(QueryCtx))\n-> CallResult::Value(ReflectValue)", "done", 18, 14)
for a,b in [((302,955),(322,955)),((572,955),(592,955)),((842,955),(862,955)),((1112,955),(1132,955)),((1432,955),(1452,955))]:
    arrow(d2, a, b)
d2.text((52, 1022), "每局装配（已落地 E5–E7 / E22）：INI 声明 -> 模块表 -> 冻结 ApiSnapshot -> digest / 存档 manifest", font=F(True,17), fill=C["plan"][1])
box(d2, 52, 1042, 270, 90, "PackDirectory（编译期）", "entry / 规范名 / probe / register\nregister_packs 唯一汇聚", "done", 17, 14)
box(d2, 342, 1042, 270, 90, "ModuleTable（每局）", "[ExternalModules] 声明集合（模式层覆盖）\n编号 = 位图位号（名序）", "done", 17, 14)
box(d2, 632, 1042, 240, 90, "merge_claims", "错误全量收集\n-> Result<SdkTables>", "done", 17, 14)
box(d2, 892, 1042, 280, 90, "SdkTables（指针）", "construction / update / release 链 + CallTable", "done", 17, 14)
box(d2, 1192, 1042, 300, 90, "ApiSnapshot（冻结）", "capabilities / 链序 / hash\n只读投影，同源", "done", 17, 14)
box(d2, 1512, 1042, 336, 90, "digest / 存档 manifest", "名单 + 能力名 + 链序（大小写折叠）\n缺模块 / 能力不同拒开局", "done", 17, 14)
for a,b in [((322,1087),(342,1087)),((612,1087),(632,1087)),((872,1087),(892,1087)),((1172,1087),(1192,1087)),((1492,1087),(1512,1087))]:
    arrow(d2, a, b)
d2.text((52, 1136), "已落地（E5–E7、E22）：INI 声明 → 每局表 → 冻结快照 → digest / parts；地图层声明仍不进 digest（残留）", font=F(False,14), fill=C["plan"][1])

# D lifecycle
panel(d2, 30, 1170, 1840, 430, "D. 生命周期：状态机 + 隔离层已落地；死亡 phase 表待 golden trace",
      "src/sim/world/lifecycle/uninit.rs:28 · uninit_with_context（928 行）")
chain = ["free_all_captures", "release_locomotor", "leave_team", "kill_passengers", "bomb_defuse",
         "notify_pointer_expired", "ObjectKind 分支", "pending_delete.queue_object"]
x = 52
for i, name in enumerate(chain):
    w = 205
    box(d2, x, 1270, w, 80, name, "", "today", 15, 13)
    if i: arrow(d2, (x-18, 1310), (x, 1310))
    x += w + 18
box(d2, 52, 1390, 700, 90, "今日：释放职责仍在这个函数里", "状态机接管入出；级联仍手写，顺序即语义", "today", 20, 16)
box(d2, 782, 1390, 700, 100, "目标（Plan §2.5.3）：死亡 phase 表", "逐 store 逆操作，与 construction_phases 对称；释放协议已落地\n（E9/E15/E29：Alive→Releasing→Released、ReleaseStart、隔离层、run_release）", "plan", 20, 16)
box(d2, 1512, 1390, 336, 90, "释放主语", "EntityRelease 消费式句柄\nfinalize_and_remove_common", "done", 20, 16)
d2.text((52, 1520), "已落地：状态机 + 消费式句柄 + 隔离层 + release 钩子链；仍缺：死亡 phase 表 + 统一级联队列（需 golden trace）", font=F(False,16), fill=C["plan"][1])
im2.save(os.path.join(OUT, "arch-pipelines.png"))
# ---------- Figure 3: design decisions (2026-11-28) ----------
W3, H3 = 1900, 1420
im3 = Image.new("RGB", (W3,H3), C["bg"]); d3 = ImageDraw.Draw(im3)
d3.text((40, 26), "设计定案与落地（2026-11-29 复核）：池 / 从属实体 / 释放 / 调度 / 编号 · E1–E29", font=F(True,38), fill="#141a22")
d3.text((40, 78), "出自 Plan §2.5 与 ModuleTrail §3.1-§3.4；橙 = 设计已定未落地；红 = 设计未定", font=F(False,19), fill=C["muted"])

panel(d3, 30, 110, 880, 330, "A. 一个模块一个池", "否决「一个实体一簇、所有字段挤在一起」")
box(d3, 52, 205, 400, 100, "EntityStore: id -> EntityCore", "身份 / 类型 / 位置 / 朝向 / 生命\n阵营 / 参与态 / 位集（小核心）", "store", 19, 15)
box(d3, 472, 205, 416, 100, "MinerStore: id -> MinerState", "只装声明了 MINER 的 id\n其余模块同理：ShieldStore ...", "store", 19, 15)
box(d3, 52, 320, 400, 100, "ParentIndex: child -> (parent, slot)", "父子关系归实体图；模块只读", "store", 19, 15)
box(d3, 472, 320, 416, 100, "位图 + 稠密侧表", "装了的编号连续排一份\n今天只有 miner 池（其余待 §2.5.1）", "plan", 19, 15)

panel(d3, 30, 460, 880, 350, "B. 从属实体是关系，不是新种类", "附着效果 / 子机 / 奴隶 / 乘客 / 炮塔统一成同一套实体 + 一条关系")
box(d3, 52, 550, 836, 70, "不新增 EntityKind::Child", "只多一条「父 + 槽位」关系；所有系统只判断有没有父，不判断是什么种类", "done", 19, 15)
box(d3, 52, 635, 404, 95, "附庸（留内联数组）", "无独立编号 / 不能选中 / 不能单存\n就是父模块里的一个小数组", "neutral", 19, 15)
box(d3, 484, 635, 404, 95, "从属实体（进模块池）", "独立编号 / 由父驱动更新与释放\n行按父连续追加", "plan", 19, 15)
d3.text((52, 748), "升级门槛（四条全满足才升）：能单独选中 / 打死 / 存读 / 被别的系统按编号查到", font=F(False,16), fill=C["sub"])
d3.text((52, 775), "子编号必须可推导（父编号 + 槽位）或按确定的创建序分配，否则联机错位、存档读不回", font=F(False,16), fill=C["plan"][1])

panel(d3, 950, 110, 920, 700, "C. 释放协议：自实现、不允许失败", "drop 只是内部 API；世界语义交显式 release()")
box(d3, 972, 200, 180, 60, "Alive", "", "done", 20, 14)
box(d3, 1192, 200, 180, 60, "Releasing", "", "done", 20, 14)
box(d3, 1412, 200, 180, 60, "Released", "", "store", 20, 14)
arrow(d3, (1152,230), (1192,230)); arrow(d3, (1372,230), (1412,230))
d3.text((972, 270), "Released 之后归还槽位，代数 +1，旧句柄全部失效", font=F(False,15), fill=C["muted"])

box(d3, 972, 305, 430, 150, "取实体返回消费式句柄", "唯一出路是 release()\n漏调则再拿不到；下一次访问撞状态机报错\n漏释放由状态机抓，不靠 drop 兜底", "done", 19, 15)
box(d3, 1422, 305, 420, 150, "drop 只做两件事", "回收内存\n+ debug 断言「这个槽位确实已 release」\n生产构建最多记一条日志", "done", 19, 15)
box(d3, 972, 475, 430, 150, "释放不允许失败（定案）", "模块内部只记错误、不 panic\n外部插件 release 走隔离层，炸了继续下一个\n整条链必然跑完 -> 槽位落到 Released", "done", 19, 15)
box(d3, 1422, 475, 420, 150, "不做分步收尾", "RA2 的释放都是同步的\n「部分完成、下一帧收尾」只会拉长半死窗口", "done", 19, 15)
box(d3, 972, 645, 870, 145, "级联三条硬规则 / 与 phase 表的分工", "后序：先解链 -> 释放子 -> 释放父（子解挂要读父的数据）\n迭代：队列一层层来，不递归，防子生孙爆栈\n幂等：父子同帧进待删队列是常态，第二次什么都不做（ReleaseStart）\nphase 表 = 顺序；本协议 = 机制；顺序仍要 golden trace", "done", 19, 15)

panel(d3, 30, 850, 1840, 160, "D. 模块身份：编号 = 位图位号（定案）", "编号只表达身份、不表达顺序；位宽就是契约")
box(d3, 52, 920, 420, 78, "builtin：repr(u8) 判别值", "Miner = 0, Capture = 1 …只能追加\n禁止插队、禁止复用", "done", 18, 15)
box(d3, 492, 920, 420, 78, "external：BUILTIN_COUNT + 规范序", "按 entry 名排序（大小写折叠），不看书写序\n编号与更新顺序解耦", "done", 18, 15)
box(d3, 932, 920, 420, 78, "位宽 u64 ⇒ 上限 64", "今天 23（20 + 3 pack），余 41\n超限开局拒绝，不截断", "done", 18, 15)
box(d3, 1372, 920, 476, 78, "存档存清单 + 两道闸门", "entry 名清单 + 哈希；读档重建位图\n缺模块 / 能力不同拒开局；位 0 行 1 禁止", "done", 18, 15)
panel(d3, 30, 1030, 1840, 300, "E. 调度顺序：builtin 按原版阶段显式化，external 按名插入", "启动时构造一条命名回调链；帧内只走这条链，不再在驱动里点名任何模块")
box(d3, 52, 1125, 420, 100, "builtin：原版顺序显式化", "构造 = INSTALL_PHASES 17 条（带原生地址）\n更新 = 阶段名 = builtin 名（E21 定案）", "done", 19, 15)
box(d3, 492, 1125, 420, 100, "external：INI 声明插入点", "Update.After=miner（本局表模块名，可指外部 entry）\nUpdate.Priority（小的先，同值按 entry 名序）", "done", 19, 15)
box(d3, 932, 1125, 420, 100, "启动时构造命名回调链", "{阶段名, 模块, 函数指针, 实体池}\n钩子拿到自己的 module 与 id 列表（E23/E25）", "done", 19, 15)
box(d3, 1372, 1125, 476, 100, "进 multiplayer_rules_digest", "顺序不同 = 结果不同\n存档只存模块清单，链按同一份 INI 重建\ndigest 折叠大小写，parts 保留原名", "done", 19, 15)
arrow(d3, (472,1175), (492,1175)); arrow(d3, (912,1175), (932,1175)); arrow(d3, (1352,1175), (1372,1175))
d3.text((52, 1250), "没有 Update.After 的外部模块排在所有 builtin 之后；跨模块依赖仍走声明边 + 根管理器拓扑序，不重入对方 update。", font=F(False,16), fill=C["sub"])

d3.text((40, 1355), "未完成（§2.5.6）：①阶段名已定案 = builtin 名（E21）②从属实体上限与池满策略未定 ③释放顺序等价需 golden trace ④每模块稠密侧表 / 其余类型门 / 地图层声明进协议", font=F(False,17), fill=C["red"])
im3.save(os.path.join(OUT, "arch-decisions.png"))

print("saved", im.size, im2.size, im3.size)