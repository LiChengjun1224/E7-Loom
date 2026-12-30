"""Build the portable Windows release: exe + README + LICENSE + locked dependency manifest, then a ZIP.

    python scripts/build_rust_release.py                 # cargo build --release, then package
    python scripts/build_rust_release.py --skip-build    # package the existing exe
    python scripts/build_rust_release.py --debug         # cargo build (debug profile)

Outputs (relative to the repository root, one level above this crate):
  release/E7-Loom-portable/                   E7-Loom.exe + README.txt + LICENSE.txt
  release/E7-Loom-portable.zip                the same folder, zipped

The ZIP is written with deterministic entry order and timestamps so repeated
runs of the same binary produce a byte-identical archive.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tomllib
import zipfile
from pathlib import Path

# This script lives in `<project>/scripts/`. Artifacts go to `<project>/release/`,
# i.e. **inside** the project: the crate is self-contained and no longer shares
# a publish directory with any other checkout.
ROOT = Path(__file__).resolve().parent.parent
RELEASE_DIR = ROOT / 'release'
DIST = RELEASE_DIR / 'E7-Loom-portable'
ZIP_PATH = RELEASE_DIR / 'E7-Loom-portable.zip'
EXE_NAME = 'E7-Loom.exe'

# README.txt shipped to end users. Deliberately *not* the crate's README.md:
# that one is developer documentation (crate layout, Cargo.lock, renderer
# internals) and is useless to someone who just unzipped a portable build.
README_TEXT = """E7-Loom（便携版）
======================================

本目录内容
----------
  E7-Loom.exe         主程序（CLI + 图形界面，单文件自包含）
  README.txt          本文件
  LICENSE.txt         许可声明
  version.json        版本号
  DEPENDENCIES.json   第三方依赖清单（基于 Cargo.lock）
  SHA256SUMS.txt      各文件校验和

运行
----
  双击 E7-Loom.exe                → 打开图形界面
  E7-Loom.exe --help              → 命令行用法

  商店：先进入秘密商店，关闭弹窗。唯一的 STOVE 官方游戏窗口自动绑定；
  多开或模拟器请点「选择游戏窗口」手动绑定，模拟器建议 16:9 横屏并收起工具栏。
  「模拟运行」只用假数据。后台消息无效时可在选窗面板开启前台兼容模式，
  会占用鼠标，需保持游戏在前台且无遮挡。友情书签默认关闭，不计入金币估算。
  刷新预算用完后仍扫完最后一页；购买数量目标任一达成即停止。
  「仅本页」可购买当前货架商品，不付费刷新。
  后台刷商店请用普通窗口和后台消息输入。开始后在「任务概览」预览区点「收起游戏」。
  游戏会移到屏幕边缘保留 1 像素。请勿点系统最小化，也不要关闭游戏。暂停时仍显示预览。
  点「还原游戏」、停止任务或正常退出助手会尝试恢复原位。画面空白或断流时助手会拦截操作。
  如系统强制结束助手后游戏仍在屏幕外，可选中游戏后用 Win + 左方向键移回。
  识别优先使用颜色规则，需要模板搜索时自动尝试 D3D11 加速，不可用则使用 CPU。
  打铁：需已解锁自动锻造，先打开阿蒂娜的铁匠之路，保持游戏窗口可见。
  一键出售默认关闭，开启后会实际出售活动装备。库存阈值为 0 时仅满仓出售。
  在任务概览的运行记录右侧打开运行诊断。只读预览和诊断不发送输入。悬浮窗可同步控制当前任务、收起及靠边停靠。
  在资源库和智能配装的「数据源管理」可导入、切换、上移、下移和删除数据源。导入 TXT 或 JSON 后先核对四库再确认。
  上次选择和顺序会保留。删除只移除库内副本，保留原文件和收藏，重新导入相同内容可恢复收藏。
  完整文件副本保存在配置目录的 gear-vault，按内容分档，重复文件不新增。
  「穿戴为主配装」会立即穿戴所选方案并替换该英雄的主配装，原装备自动卸下为未佩戴，更新本地数据；「存为备选方案」只保存预览，不改变穿戴归属。删除主配装时，顺序最前的备选方案自动升为主配装并更新穿戴；也可在备选详情点「设为主配装」手动切换。若主配装处于未穿戴状态，可在配装详情点「重新穿戴」恢复归属。点「撤销上次穿戴」可将本地穿戴、神器和刻印回退到上一次穿戴前并同步恢复对应配装库方案。
  首次进入智能配装自动读取 Fribbels 存档。也可在「数据源管理」点「选择外部文件」指定百里导出的 TXT 或 JSON。
  套装可以留空。优先 4+2、2+2+2、部分成套、散件；英雄有效分高出超过 30% 才可越档。
  每两件夹攻套增加 8 个百分点。暴击率/暴伤/夹攻率按 100%/350%/30% 封顶，偏离各英雄合格标准点越远扣分越多；留空不硬限。神器按职业或通用筛选。
神器库按同名分组，可按数量排序；图鉴库跟随当前数据源，外部文件更新后自动刷新。旧数据缺少突破记录时请重新同步或采集。
  「跟踪文件变化」每 2 秒检查一次装备文件，不直接从游戏登录获取数据。
  调节条件只修改草稿，点击「生成配装」才计算，可在对比栏自定义方案保留数（默认 30 套）。
  各英雄个人配装偏好自动持久化保存，云同步档案按账号标识继承。可在「数据源管理」点「导入 Fribbels 偏好」读取本机自动存档或指定完整 JSON，先预览逐英雄勾选后再补录空缺设置，不改动当前装备库。
  选择外部文件后会记住文件位置，点击「恢复默认来源」可切回默认目录。文件时间只代表上次保存时间。
  纯净模式可点击属性名调整有效词条。借装开关允许借用其他英雄的未锁定装备。
  在「选择英雄」面板点「全队自动配装」可多选或按筛选「全选当前」英雄进入批量配装工作区：支持拖拽或直接输入序号调整分配优先级、锁定保留方案、统一设置共同条件与逐英雄精调，一键全局分配后再「一键穿戴」或「存配装库」。单人「穿戴为主配装」会替换主配装并更新装备归属；「存为备选方案」仅保存预览，主配装删除后首个备选自动升为主配装并穿戴。
  Magpie MCP 开关允许已接入的 AI 助手访问当前装备档，跨重启保留。关闭或换档可停止共享，推荐需在界面确认保存。
  当前穿戴按同一目标显示有效分，推荐列表排除相同的六件装备、神器、专属和刻印组合。缺少合格榜单记录的主套装，仅在官方穿戴统计和英雄推荐均支持时才用社区均值估算，并标注「估算」。榜单参考取同一套榜前有效属性（含实际暴击率与散件标注）。每位最多六套玩法，点玩法名切换，点击玩法名展开列表，按来源、原排名和套装图标直选，当前项高亮。Epic7DB 转录自 Fribbels，攻、血、防约有 ±2% 扰动，无法验证逐件词条。
  双暴评分按各英雄标准点计算（常规输出 100%/350%，札哈克、智武 50%/350%，斗神诺托斯 50%/175%，克制或暴伤增益自动调整）：小幅偏离几乎不扣分，每多偏离 2.5% 惩罚按指数级加大；不可暴击英雄不受双暴扣分影响，必暴英雄仅对暴伤溢出扣分。旁观者和英、克莉丝媞、赛姬超越者、深渊优芬妮等机制自动生效，悬停有效分可查看直白的加减分明细。
  自动配装根据技能成长、治疗、护盾、反击、分摊、追击及状态伤害调整偏好，同槽同类倍率只取最高项。自动推荐套装前两项每套加 1.5 分，其余加 0.75 分，冲突套装每套扣 2 分，手动指定套装不重复计算。深渊优芬妮防御不足 2000 折减 5%，达标加 3 分。暴击触发额外回合的英雄满暴加 3 分。悬停有效分查看各项调整。只影响配装有效分，不改技能伤害。
  点「伤害计算」对照各技能的期望、暴击、强击、普通和闪避伤害。点技能图标查看分组倍率。
  点表头选择类型，再点「按此技能排序」并重新生成配装。自身和目标状态默认关闭，目标防御 1500。
  悬停「烧魂」查看灵魂消耗和技能效果。抗穿与减伤可调。伤害按满强化估算，未涵盖全部被动、神器触发和追击。
  推荐套装会检查弱化与单体攻击机制。需要驱散、推条或增加冷却时，可手动指定命中需求。
  同名英雄使用号机按钮，空白处选人。完整穿戴自动入配装库，改造数值以金色显示。配装页默认开启「重铸」开关，未重铸 Lv85 装备按重铸后属性参与配装与溢出联动，点击装备底下带 ↑ 的分数可单件切换重铸前后预览（仅预览用，入库及四库界面保持未重铸原效果）。
  属性转换提示在强化次数 <= 1 或数值 <= 阈值时生效，悬停可查看按角色定位与核心属性排序的推荐转换目标及预计亏损。
  悬停库存来源看导入质量，悬停装备分看重铸和改造信息。组合排序依次点击最多三个表头，再点同列反向。
  英雄图鉴按导入记录点亮，标有「未拥有」的英雄也可配装并收藏。保存模拟配装不会点亮英雄。
  图鉴与配装库共用属性、职业、星座和初始星级筛选。配装库展示各号机的穿戴与附件，空实例不入库。
  单件候选组合不超过 32,768 时完整搜索，超出时自动选择快速搜索，若裁剪候选会在结果区提示。
  点击刻印图标切换自身与群阵，保留当前等级；点击数值查看各等级加成。群阵仅显示队友加成。
  专属装备下拉框选择实际词条数值，神器可调整至 +30。两者和满强化技能的常驻属性均参与配装，不计战斗触发效果。
  英雄库每 7 天检查一次，未运行时延后至下次启动；手动检查会重新计时。
  支持导入新版百里助手 APK 的离线英雄库。装备文件仅在本地读取，不自动穿戴。
  配装页「手机热点」可使用 Clash Verge Rev 服务模式，或复用 v2rayN、sing-box 等已开启的兼容 TUN 网卡。手机关闭加速器，连接热点后使用百里直连采集。
  点击热点按钮可随时查看状态、线路和连接数，密码见 Windows 移动热点设置；在面板内点「关闭热点」即可还原网络。原 ADB 拉取使用 gear capture pull。
  「使用上次快照」可离线切回云端快照，不影响导入文件和本地采集。
  「云同步」显示上次同步的百里战力、速度分档和装备热力图。总分为雷达图六维之和加「未来可期」。
  首次登录或点击「立即同步」时会弹出确认弹层，确认后拉取快照并一切以云端为准：覆盖主配装与装备归属、保留已存备选方案（已售出装备槽位自动清理）、同步删除云端已移除的英雄/多号机并卸下其装备；仓库英雄与仓库装备均标记为「库存」（可在状态/佩戴筛选中选择「库存」），仓库装备同样参与智能配装并在界面显示「库存」标签。登录令牌保存在配置目录，访问令牌过期时自动续期，
  可在面板内退出登录。临时背包同名英雄以 temp: 实例保留持有数量；非英雄单位保留在 otherUnits；
  原始快照缺少英雄仓库等部分时会提示「英雄仓库未采集」。

常用命令
--------
  E7-Loom gear heroes                      输出英雄、属性顺序和套装列表
  E7-Loom gear mcp                         本地 MCP 标准输入输出服务
  E7-Loom gear solve gear.txt c1001        生成配装结果 JSON
  E7-Loom gear cloud sync                  拉取百里云端快照并更新当前库存
  E7-Loom gear update [APK]                手动联网检查，或指定 APK 离线更新
  E7-Loom doctor [--forge]                 检查商店或打铁画面
  E7-Loom list-windows                     列出可见窗口（拿句柄）
  E7-Loom capture <句柄> out.png           抓取窗口截图（只读，不点击）
  E7-Loom price out.png                    读取购买弹窗里的金币价格
  E7-Loom verify out.png                   完整弹窗校验 + 各阶段耗时
  E7-Loom scan out.png                     对截图做图标识别
  E7-Loom diagnose out.png                 完整诊断（识别 + 弹窗校验）
  E7-Loom run --fake --max-refreshes 2     模拟运行，验证流程
  E7-Loom run --dry-run                    自动选 STOVE，只读识别
  E7-Loom run --window <句柄>              手选游戏或模拟器，只读识别
  E7-Loom run --live --max-refreshes 1     真实点击，最多刷新一次
  可选参数：--foreground 前台鼠标；--friendship 额外购买友情书签
  E7-Loom --overlay                        打开图形界面并同时显示悬浮统计窗

坐标：不需要预先校准
--------------------
  每个动作点在运行时**实时识别**；识别不到才依次回退到「本轮学到的位置 →
  用户校准值 → 出厂比例锚点」。无需预先校准即可直接运行。

  日志里会标出每个点来自哪一级：实时识别 / 本轮学到 / 用户校准 / 安卓坐标 / 比例兜底。
  反复看到「比例兜底」说明识别没命中，应检查游戏窗口是否为无边框全屏、
  或模拟器是否开了「保持宽高比」。

真实模式前置条件
----------------
  1. 无需预先校准坐标，点「只读预览」核对画面。
  2. 「只读预览」和 doctor 会检查输入权限。若游戏权限更高，可用普通权限启动游戏，
     或关闭「模拟运行」后点「以管理员身份重启助手」，确认 Windows 授权。前台模式同样受限。
     重启后保留购买目标与刷新预算，清除出售授权，核对后手动开始。取消授权可继续预览。
  3. 程序默认走**窗口消息**（PostMessage），不抢前台、不占用你的鼠标。

急停
----
  图形界面运行中按 ESC 即可停止（Ctrl+Shift+F12 同样有效）。
  ESC 是单键急停，在别的窗口误按也会停——这是有意的取舍：
  误停只浪费一轮，漏停可能让脚本在无人看管时继续消耗资源。

注意
----
  · 配置文件默认位于 %USERPROFILE%\\.e7-shop-bot\\profile.json（保留旧路径兼容）
    可用环境变量 E7_LOOM_PROFILE（或 E7_SHOP_BOT_PROFILE）覆盖。
  · **单文件自包含**：不需要 onnxruntime.dll 或任何外部运行时。
    图标模板与数字模板（每个字形约 0.4 KB）都已编进 exe。
  · 游戏自动化可能违反游戏或平台条款，请自行评估风险。
"""

LICENSE = """E7-Loom — 《第七史诗》（Epic Seven）Windows 桌面配装器与助手
Copyright (c) 2026

本目录内只有可执行文件、说明文档与本许可声明；程序为单文件自包含，
不依赖 Python、onnxruntime 或任何外部运行时。

第三方组件
----------
OCR 模型来自 PaddleOCR PP-OCRv4（Apache-2.0）。
这些模型只服务于仓库内的开发工具 `ocr_dump`，**不包含在本发布产物中**。
"""


def build_env() -> dict[str, str]:
    """Environment for cargo, working around a Windows proxy/libcurl quirk.

    A stale system proxy makes cargo's libcurl fail to reach crates.io even when
    the registry says the proxy is disabled — libcurl still reads ProxyServer and
    dials a port nothing is listening on. Forcing a direct connection is the only
    reliable fix on such machines.
    """
    env = dict(os.environ)
    # Cargo does not read the lowercase https_proxy; it needs CARGO_HTTP_PROXY.
    if not env.get('CARGO_HTTP_PROXY'):
        proxy = env.get('https_proxy') or env.get('HTTPS_PROXY')
        if proxy:
            env['CARGO_HTTP_PROXY'] = proxy
            print(f'[env] derived CARGO_HTTP_PROXY={proxy}')
    # 仅在未配置 CARGO_HTTP_PROXY 时屏蔽残留的系统代理，否则 NO_PROXY=* 会让显式代理失效。
    if not env.get('CARGO_HTTP_PROXY'):
        env.setdefault('NO_PROXY', '*')
        env.setdefault('no_proxy', '*')
    env.setdefault('CARGO_HTTP_TIMEOUT', '60')
    return env


def cargo_build(profile: str) -> Path:
    # e7-ocr 只是离线开发工具（内嵌 15 MB 模型），主程序不依赖它。
    # 只编 e7-app 可省掉整个 OCR crate 的编译与它那批巨型中间产物。
    command = ['cargo', 'build', '--locked', '-p', 'e7-app']
    if profile == 'release':
        command.append('--release')
    print(f'$ {" ".join(command)}')
    completed = subprocess.run(command, cwd=ROOT, env=build_env())
    if completed.returncode != 0:
        raise SystemExit(f'cargo build failed with {completed.returncode}')
    target = ROOT / f'target/{"release" if profile == "release" else "debug"}' / EXE_NAME
    if not target.is_file():
        raise SystemExit(f'expected binary missing: {target}')
    return target


def dependency_manifest() -> bytes:
    """Export the locked Cargo dependency graph as a reproducible manifest.

    This is intentionally labelled a dependency manifest, not a formal SPDX/CycloneDX
    SBOM. It gives users and CI an auditable, lockfile-derived component inventory.
    """
    lock = tomllib.loads((ROOT / 'Cargo.lock').read_text(encoding='utf-8'))
    packages = [
        {
            'name': p['name'],
            'version': p['version'],
            'source': p.get('source'),
            'checksum': p.get('checksum'),
        }
        for p in lock.get('package', [])
    ]
    return (
        json.dumps(
            {'format': 'cargo-lock', 'locked': True, 'packages': packages},
            ensure_ascii=False,
            indent=2,
            sort_keys=True,
        )
        + '\n'
    ).encode('utf-8')


def package(exe: Path) -> tuple[Path, Path]:
    if DIST.exists():
        shutil.rmtree(DIST)
    DIST.mkdir(parents=True)

    shutil.copy2(exe, DIST / EXE_NAME)
    (DIST / 'README.txt').write_text(README_TEXT, encoding='utf-8', newline='\n')
    notices = [
        LICENSE,
        '伤害公式及部分技能图标参考 https://github.com/tyopoyt/epic7-damage-calc ，重铸增量参考 https://github.com/fribbels/Fribbels-Epic-7-Optimizer 。技能说明、倍率及部分技能和状态图标来自百里图鉴 https://e7bot.top/ 。其余游戏图像来自本机 Epic Seven 客户端，权利归原权利人。',
        '阿蒂娜活动模板和流程参考 E7M v1.3.0-beta.11，游戏图像来自本机 Epic Seven 客户端。',
        (ROOT / 'assets/E7M-LICENSE.txt').read_text(encoding='utf-8'),
        'Lucide 0.468.0',
        (ROOT / 'assets/ui/LUCIDE-LICENSE.txt').read_text(encoding='utf-8'),
        'Loom Hint Bold — 思源黑体简体中文 Bold 2.005 的标题字形子集，已改名。',
        (ROOT / 'assets/ui/LOOM-HINT-LICENSE.txt').read_text(encoding='utf-8'),
    ]
    (DIST / 'LICENSE.txt').write_text('\n\n'.join(notices), encoding='utf-8', newline='\n')
    cargo_data = tomllib.loads((ROOT / 'Cargo.toml').read_text(encoding='utf-8'))
    version = cargo_data.get('workspace', {}).get('package', {}).get('version') or 'unknown'
    (DIST / 'version.json').write_text(
        json.dumps({'name': 'E7-Loom', 'version': version}, ensure_ascii=False, indent=2) + '\n',
        encoding='utf-8',
        newline='\n',
    )
    (DIST / 'DEPENDENCIES.json').write_bytes(dependency_manifest())

    members = [EXE_NAME, 'LICENSE.txt', 'README.txt', 'version.json', 'DEPENDENCIES.json']
    checksums = ''.join(
        f'{hashlib.sha256((DIST / name).read_bytes()).hexdigest()}  {name}\n' for name in members
    )
    (DIST / 'SHA256SUMS.txt').write_text(checksums, encoding='ascii', newline='\n')
    members.append('SHA256SUMS.txt')
    zip_tmp = ZIP_PATH.with_suffix('.zip.tmp')
    try:
        with zipfile.ZipFile(
            zip_tmp, 'w', compression=zipfile.ZIP_DEFLATED, compresslevel=9
        ) as archive:
            for name in members:
                info = zipfile.ZipInfo(name, date_time=(2026, 1, 1, 0, 0, 0))
                info.compress_type = zipfile.ZIP_DEFLATED
                info.external_attr = 0o644 << 16
                archive.writestr(info, (DIST / name).read_bytes())
        zip_tmp.replace(ZIP_PATH)
    finally:
        zip_tmp.unlink(missing_ok=True)
    ZIP_PATH.with_suffix(ZIP_PATH.suffix + '.sha256').write_text(
        f'{hashlib.sha256(ZIP_PATH.read_bytes()).hexdigest()}  {ZIP_PATH.name}\n',
        encoding='ascii',
        newline='\n',
    )
    return DIST, ZIP_PATH


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--skip-build', action='store_true', help='reuse the existing binary')
    parser.add_argument('--debug', action='store_true', help='package the debug profile instead')
    args = parser.parse_args()

    profile = 'debug' if args.debug else 'release'
    exe = ROOT / f'target/{profile}' / EXE_NAME
    if not args.skip_build:
        exe = cargo_build(profile)
    elif not exe.is_file():
        raise SystemExit(f'no binary at {exe}; run without --skip-build')

    dist, archive = package(exe)
    size = (dist / EXE_NAME).stat().st_size
    print(f'\n{EXE_NAME}  {size:,} B  ({size / 1024 / 1024:.2f} MiB)')
    for extra in ('README.txt', 'LICENSE.txt'):
        print(f'{(dist / extra).name}  {(dist / extra).stat().st_size:,} B')
    print(f'\n{dist.relative_to(RELEASE_DIR.parent).as_posix()}/')
    print(f'{archive.relative_to(RELEASE_DIR.parent).as_posix()}  {archive.stat().st_size:,} B')
    return 0


if __name__ == '__main__':
    sys.exit(main())
