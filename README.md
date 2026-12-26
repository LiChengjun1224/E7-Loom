# E7-Loom（Orbis · 第七史诗助手）

[![CI](https://github.com/3352152798/E7-Loom/actions/workflows/ci.yml/badge.svg)](https://github.com/3352152798/E7-Loom/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/3352152798/E7-Loom)](https://github.com/3352152798/E7-Loom/releases/latest)
[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue.svg)](LICENSE)

基于 Rust 与 `iced` 构建的《第七史诗》（Epic Seven）Windows 桌面配装器与辅助工具。**核心特色为离线智能配装器与资源库**，同时内置秘密商店、阿蒂娜的铁匠之路自动化及悬浮统计窗。

## 下载使用

前往 **[Releases 最新版本](https://github.com/3352152798/E7-Loom/releases/latest)** 按需下载（均附 `.sha256` 校验文件），无需安装 Python 或其他运行时：

- **安装版（推荐）**：`E7-Loom-*-windows-x64-setup.exe` —— 一键安装，带开始菜单 / 桌面快捷方式与卸载项（免管理员权限）。
- **便携版**：`E7-Loom-*-windows-x64.zip` —— 解压后双击 `e7-shop-bot.exe` 直接运行。

> 发行包由 GitHub Actions 基于本开源仓库直接构建，**不包含**游戏客户端提取的离线图标包（`gear-art.zip`、`skill-art.zip`、`effect-art.zip`）。全部核心功能均可正常使用；如需显示英雄/装备/技能图标，可按文末「从源码构建」使用 `scripts/collect_gear_art.ps1` 在本地生成。

---

## 核心特色：智能配装器

![智能配装器主界面](docs/ui-gear.png)

### 为什么好用

- **零配置自动推荐**：内置 395 名英雄的基础面板、满强化常驻被动与技能倍率，结合百里图鉴、STOVE 全球服穿戴统计与 Fribbels / Epic7DB 社区高分样本，一键给出配装方向与套装偏好。
- **双暴 / 溢出精细评分**：按各英雄合格标准点计算（如常规输出 `100% / 350%`，扎哈克、智武 `50% / 350%` 等），自动识别必暴与不可暴击机制；夹攻率、暴击率、暴伤溢出统一折减有效分，悬停即可查看加减分明细。
- **伤害试算与重排**：同屏对比三技能的期望 / 暴击 / 强击 / 普通 / 闪避伤害，支持烧魂、抗穿、破甲、减伤模拟，并可直接按指定技能伤害重排方案。
- **全队自动配装 & 方案管理**：支持借装、纯净模式（自动过滤无效副词条）、主配装 / 备选方案管理、一键撤销上次穿戴，以及多英雄统一分配未锁定装备。
- **本地 MCP 接入**：右上角开启 **「Magpie MCP」** 后，可通过 stdio（`gear mcp`）将当前装备档共享给 AI Agent 辅助配装，所有推荐均需界面确认才会保存。

### 使用步骤

1. **导入装备数据**（任选其一）：
   - 自动读取本机 Fribbels 存档目录的 `autosave.json` / `gear.txt`。
   - 点 **「数据源管理」** 导入或直接拖入百里 / Fribbels 导出的 `.json`、`.txt`（或 `.pcap` / `.pcapng`）。
   - 点 **「开始采集」**（需 [Npcap](https://npcap.com/)）、「**手机热点**」或 **「云同步」** 拉取百里账号快照。
2. **设定配装目标**：点击左上英雄名切换角色，在右侧调整 **套装 / 排除套装**、九项属性上下限与权重、神器等级、刻印（自身 / 群阵）与专属词条；或点 **「配装目标」** 使用预设组合、高分参考面板与 **帕累托前沿** 权衡分析。

![配装目标与智能推荐面板](docs/ui-gear-tags.png)

3. **生成与对比**：点击 **「生成配装」**（调节条件期间保留上次结果），底部对比表可按属性、均分、借装数、有效分或技能伤害排序；左侧实时显示与当前穿戴的绿升红降差值。
4. **穿戴或存档**：点 **「穿戴为主配装」** 立即更新本地归属（可点 **「撤销上次穿戴」** 回退），或 **「存为备选方案」** 仅保留预览。

> 个人数据副本保存在配置目录 `gear-vault` 中，请勿外传；主动抓包与云同步仅在点击对应按钮时联网直连百里服务。

### 资源库

未导入文件也可浏览全部 **395 位英雄图鉴**；导入后自动点亮拥有状态，并提供 **装备库 / 神器库 / 配装库** 四库联动筛选（属性、职业、星座、星级、套装、主属性、佩戴状态等）及多数据源管理。

![资源库英雄图鉴](docs/ui-library.png)

---

## 其他功能与界面

### 秘密商店

打开游戏秘密商店并关闭弹窗，唯一的 STOVE 官方端窗口会自动绑定（多开或模拟器点击 **「选择游戏窗口」**）。设置 **刷新预算**（选 **「仅本页」** 不付费刷新）与 **购买目标** 后，建议先点 **「只读预览」** 或开启 **「模拟运行」**，确认识别无误再开始。

![秘密商店主界面](docs/ui-main.png)

- 后台挂机时可点预览区 **「收起游戏」** 移至屏幕边缘，停止或退出时自动还原。
- 真实运行期间按 **`ESC`** 或 **`Ctrl+Shift+F12`** 急停。

### 阿蒂娜的铁匠之路

解锁自动锻造并进入活动画面后，左侧切换至 **「打铁活动」**，先 **「只读预览」** 再运行。活动装备 **一键出售** 默认关闭（阈值 `0` 表示仅满仓出售）。

![打铁活动界面](docs/ui-forge.png)

### 悬浮统计窗

点击右上角 **「悬浮窗」**（或启动加 `--overlay`）开启置顶卡片，实时显示收益与消耗并可快捷控制；可收起为小圆球，拖至屏幕左 / 右 / 上边缘自动贴边隐藏。

![悬浮统计窗](docs/ui-overlay.png)

---

## 常用命令行

```powershell
e7-shop-bot doctor [--forge]              # 检查游戏窗口、权限与识别
e7-shop-bot list-windows                  # 列出可见窗口句柄
e7-shop-bot run --fake --max-refreshes 5  # 纯模拟运行
e7-shop-bot run --window <句柄> --dry-run # 真实画面空跑（不点击）
e7-shop-bot run --window <句柄> --live    # 显式启用真实点击
e7-shop-bot gear heroes                   # 查看内置英雄与套装表
e7-shop-bot gear solve gear.txt c1001     # 命令行求解配装
e7-shop-bot gear mcp                      # 启动本地 MCP 服务（stdio）
```

## 从源码构建

需要 Windows 与 Rust stable（`edition = "2024"`）：

```powershell
cargo build --release --locked -p e7-app
cargo test --locked --workspace --exclude e7-ocr
python scripts/build_rust_release.py      # 打便携包 ZIP
```

> 如需在本地嵌入英雄/装备/技能/状态图标，请先使用 `scripts/collect_gear_art.ps1` 从本机合法资源生成 `assets/ui/{gear,skill,effect}-art.zip` 后再构建；`crates/e7-app/build.rs` 会自动检测并嵌入。

## 进阶文档

- [智能配装面板核验记录](docs/gear-panel-audit.md)
- [逐英雄官方分类与配装建议](docs/hero-recommendations.md)
- [识别性能与体积优化记录](docs/scan-baseline.md)
- [贡献指南](CONTRIBUTING.md) · [安全政策](SECURITY.md)

## 特别致谢

**尤其感谢以下两个项目与数据来源，构成了本项目智能配装与资料库的基石：**

- **[百里助手 / 百里图鉴（e7bot.top）](https://e7bot.top/)**：英雄基础面板、技能说明与倍率、抓包解析与云端快照同步能力（离线图标包仅作引用，不随本仓库分发）。
- **[Fribbels Epic 7 Optimizer](https://github.com/fribbels/Fribbels-Epic-7-Optimizer)**：装备导出格式、属性计算器（`StatCalculator.java`）、重铸增量规则、[Hero Library](https://fribbels.github.io/e7/hero-library.html) 数据缓存与高分穿戴参考。

同时诚挚感谢所有其他参考项目与数据源：

- **开源项目**：[Kirep-06/E7M](https://github.com/Kirep-06/E7M)（`v1.3.0-beta.11`，AGPL-3.0，打铁流程与模板、商店末轮复核）、[Solunium/Epic-Seven-E7-Secret-Shop-Refresh](https://github.com/Solunium/Epic-Seven-E7-Secret-Shop-Refresh)（商店坐标比例与滑动等待参考）、[tyopoyt/epic7-damage-calc](https://github.com/tyopoyt/epic7-damage-calc)（伤害公式与穿透抵抗模型）、[Lucide](https://lucide.dev/)（`0.468.0`，ISC 图标字体）、[PaddleOCR PP-OCRv4](https://github.com/PaddlePaddle/PaddleOCR)（Apache-2.0，仅开发工具 `e7-ocr`）。
- **数据库与资料**：[STOVE 官方角色与穿戴统计](https://epic7.onstove.com/zh-TW/guide/wearingStatus)、[Epic7DB](https://epic7db.com/heroes)（与 Fribbels 同源均值与神器核验）、[第七史诗 BiliGame Wiki](https://wiki.biligame.com/epic7/)。

## 许可与免责声明

本项目源码遵循 **AGPL-3.0** 开源，完整条款见 [LICENSE](LICENSE) 与 [assets/E7M-LICENSE.txt](assets/E7M-LICENSE.txt)（Lucide 许可见 [assets/ui/LUCIDE-LICENSE.txt](assets/ui/LUCIDE-LICENSE.txt)）。游戏图标、立绘、角色名称及截图著作权归 Smilegate / Super Creative 等原权利人所有。自动化工具仅供学习交流，使用风险请自行评估。
