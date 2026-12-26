# E7-Loom（Orbis · 第七史诗助手）

[![CI](https://github.com/3352152798/E7-Loom/actions/workflows/ci.yml/badge.svg)](https://github.com/3352152798/E7-Loom/actions/workflows/ci.yml)
[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue.svg)](LICENSE)

基于 Rust 与 `iced` 构建的《第七史诗》（Epic Seven）Windows 桌面助手与离线配装器。

![E7-Loom 主界面](docs/ui-main.png)

## 功能概览

- **秘密商店**：后台消息自动刷新与购买圣约 / 神秘（可选友情书签），支持预算/目标即停、只读预览、末轮复核与收起游戏后台监看。
- **阿蒂娜的铁匠之路**：自动处理能力升级、FEVER、任务银币、突破与活动仓库（一键出售默认关闭）。
- **智能配装与伤害计算**：支持 Fribbels / 百里导出档，自动推荐套装方向、高分参考面板、双暴与溢出折减、全队自动配装、单次技能期望伤害与抗穿试算。
- **资源库与数据源管理**：英雄图鉴、装备库、神器库、配装库统一管理；支持多数据源切换、本机抓包 / pcap 导入、手机热点协助与百里云快照同步。
- **悬浮统计窗 & 本地 MCP**：置顶可收起圆球 / 贴边隐藏；可选开启 `gear mcp` 标准输入输出服务供 AI Agent 调用。

## 使用方法

> 首次在真实账号上使用自动化功能，建议先点 **「只读预览」** 或开启 **「模拟运行」** 确认识别正常。真实运行期间按 **`ESC`** 或 **`Ctrl+Shift+F12`** 急停。

### 1. 秘密商店

1. 在游戏内打开秘密商店并关闭弹窗。仅有一个 STOVE 官方端窗口时自动绑定；多开或模拟器请点击左侧 **「选择游戏窗口」**（模拟器建议 16:9 横屏并收起工具栏）。
2. 设置 **刷新预算**（选 **「仅本页」** 则不付费刷新）和 **购买目标**，任一达成即停。
3. 先点 **「只读预览」** 或 **「运行诊断」** 检查画面与输入权限，再点击开始。
4. 后台挂机时，可在运行中点预览区 **「收起游戏」** 将窗口移至屏幕边缘；停止或正常退出时自动还原。

> 若游戏以管理员权限运行导致后台点击被拦截，请以普通权限启动游戏，或在选窗面板按提示切换权限/前台兼容模式。

### 2. 阿蒂娜的铁匠之路

1. 需先解锁自动锻造，进入活动界面并保持游戏窗口可见。
2. 左侧切换到 **「打铁活动」**，先点 **「只读预览」** 确认场景识别，再开始运行。
3. **活动装备一键出售** 默认关闭；如需开启请确认阈值（`0` 表示仅满仓出售）。

### 3. 悬浮统计窗

点击主界面右上角 **「悬浮窗」** 开启（或启动时加 `--overlay`）。实时显示获取数量、刷新进度与消耗，支持快捷开始/暂停/停止；可收起为小圆球，拖至屏幕左/右/上边缘会自动贴边隐藏。

![E7-Loom 悬浮统计窗](docs/ui-overlay.png)

### 4. 智能配装与资源库

1. **导入数据**：在 **「智能配装」** 或 **「资源库」** 打开 **「数据源管理」**，选择/拖入 Fribbels 格式 `.json`、`.txt`（或 `.pcap` / `.pcapng`），也可用 **「云同步」** 拉取百里账号快照。默认自动读取本机 `FribbelsOptimizerSaves`。
2. **设定条件**：按中文/英文/属性/职业/星座选人；左侧设定套装、九项属性上下限与权重、神器、刻印与专属装备。悬停 **「智能推荐」** 旁问号查看帮助，可点选社区高分参考作为目标。
3. **生成与对比**：点击 **「生成配装」** 查看候选方案与当前穿戴差值；打开 **「伤害计算」** 对照三技能期望/暴击/普通伤害并可按指定技能重排。
4. **保存与换装**：支持 **「穿戴为主配装」**、**「存为备选方案」**、**「撤销上次穿戴」**，以及 **「全队自动配装」** 统一分配未锁定装备。

> 导入文件副本保存在本机配置目录 `gear-vault` 中，含个人数据请勿外传。主动抓包（需安装 [Npcap](https://npcap.com/)）与云同步仅在点击对应按钮时联网直连百里服务。

### 5. 常用命令行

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
```

> **资源包说明**：本仓库**不包含**游戏客户端或第三方提取的离线图标包（`assets/ui/gear-art.zip`、`skill-art.zip`、`effect-art.zip`），仅作引用。`crates/e7-app/build.rs` 在缺失时会自动跳过图片并正常编译运行；如需生成本地图标包，请使用 `scripts/collect_gear_art.ps1` 自行从本机合法资源提取。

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
