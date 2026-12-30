"""总结每位英雄的定位与装备推荐，输出推荐表与说明文档。

数据来源（与主程序嵌入库同源）：
- STOVE 角色职业、属性、全球服穿戴统计和 Epic7DB 社区均值见 `assets/hero-sources.json`。
- 技能数据库：`assets/heroes.json.gz`（百里线上库 e7bot.top
  `/api/client/account-heroes` 的快照，manifest 日期 2026-12-10）。
  每位英雄的技能变体含 bonusAtt/damageIncrease 成长系数、canCrit、
  defPen、isAoe、status/tags，基础面板含速度/效命/效抗。
- Fribbels herodata 快照按英雄代码和技能槽核对目标数、穿透与成长。
- 百里图鉴 `assets/hero-skills.json.gz` 提供技能效果类型和技能说明。

官方分类与配装建议分开。用技能、成长和职业作初判，再核对穿戴和社区面板。

输出：
- assets/hero-recommendations.json.gz：主程序嵌入，智能推荐时使用
  （配装方向、是否需要双暴或只堆暴伤、推荐套装与证据来源）。
- docs/hero-recommendations.md：可读总结（每位英雄一行）。

用法：python scripts/summarize_hero_recommendations.py
英雄库更新后先运行 scripts/refresh_hero_skills.py 再刷新推荐表；主程序对表中没有的新英雄
回退到职业/成长/能否暴击的默认规则。
"""

import collections
import gzip
import json
import re
import sys
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SAMPLES = ROOT / 'assets/hero-build-samples.json'


def refresh_samples(db, names):
    def collect(code):
        url = 'https://krivpfvxi0.execute-api.us-west-2.amazonaws.com/dev/getBuilds'
        with urllib.request.urlopen(url, names[code].encode(), timeout=25) as response:
            records = json.load(response)['data']
        frequency = collections.Counter()
        count = 0
        for record in records:
            if record.get('unitCode') != code or record.get('invalid'):
                continue
            pieces = {key: int(value) for key, value in (record.get('sets') or {}).items()}
            if sum(pieces.values()) != 6 or min(pieces.values()) < 1:
                continue
            count += 1
            for key, number in pieces.items():
                item = db['itemSets'].get(key)
                if item and number >= item['set_number']:
                    frequency[key] += 1
        return code, {'count': count, 'sets': dict(frequency.most_common(5))}

    codes = 'c1007 c1091 c1106 c1114 c1117 c1118 c1125 c1126 c1129 c1132 c2016 c2079 c2109'.split()
    with ThreadPoolExecutor(max_workers=3) as pool:
        samples = {key: sample for key, sample in pool.map(collect, codes) if sample['count'] >= 30}
    if not samples:
        raise ValueError('样本不足')
    snapshot = {'date': date.today().isoformat(), 'heroes': samples}
    SAMPLES.write_text(json.dumps(snapshot, indent=2) + '\n', encoding='utf-8')


STYLE_CN = {
    'tank': '承伤',
    'support': '高速辅助',
    'control': '先手控制',
    'attack': '纯攻击',
    'defense': '防御输出',
    'bruiser': '生命斗士',
    'fast': '高速输出',
    'damage': '暴击输出',
    'opener': '极限抢速',
    'resist': '高抗辅助',
    'disruptor': '肉控干扰',
    'counter': '反击斗士',
    'drain': '吸血续航',
    'bulky_attack': '攻血坦打',
}

# 推荐套装按定位方向给出基础兜底（键名与 gear/mod.rs 的 SETS 一致）。
# 不在此无脑塞入吸血/愤怒/夹攻等高噪声套装；这些套装仅在技能、全球服穿戴或社区榜单有依据时纳入。
SETS_BY_STYLE = {
    'opener': ['SpeedSet', 'HitSet', 'ImmunitySet'],
    'resist': ['SpeedSet', 'ResistSet', 'HealthSet', 'DefenseSet'],
    'disruptor': ['SpeedSet', 'HitSet', 'HealthSet', 'ImmunitySet'],
    'counter': ['CounterSet', 'ImmunitySet', 'HealthSet', 'CriticalSet'],
    'drain': ['LifestealSet', 'ResistSet', 'DefenseSet', 'CriticalSet'],
    'bulky_attack': ['AttackSet', 'SpeedSet', 'HealthSet', 'ImmunitySet', 'ResistSet'],
    'tank': ['SpeedSet', 'HealthSet', 'ImmunitySet', 'DefenseSet', 'ResistSet'],
    'support': ['SpeedSet', 'ImmunitySet', 'HealthSet', 'ResistSet'],
    'control': ['SpeedSet', 'HitSet', 'ImmunitySet', 'ResistSet'],
    'attack': ['AttackSet', 'SpeedSet', 'PenetrationSet', 'HealthSet'],
    'defense': [
        'SpeedSet',
        'DestructionSet',
        'LifestealSet',
        'DefenseSet',
        'ImmunitySet',
        'CriticalSet',
    ],
    'bruiser': ['SpeedSet', 'DestructionSet', 'HealthSet', 'ImmunitySet', 'CriticalSet'],
    'fast': ['SpeedSet', 'CriticalSet', 'TorrentSet', 'PenetrationSet'],
    'damage': [
        'DestructionSet',
        'SpeedSet',
        'CriticalSet',
        'PenetrationSet',
        'TorrentSet',
    ],
}
# 易被旧兜底表污染的套装：除 drain/counter 等本职定位外，必须有真实穿戴/榜单支撑才保留。
EVIDENCE_ONLY_SETS = {'LifestealSet', 'RageSet', 'UnitySet'}
# 强特征 4 件套：STOVE 全球服 >= 10% 或真实榜单高频出现时可直接采信纳入（仍受 avoid 与暴击规则约束）。
SIGNATURE_FOUR_SETS = {
    'CounterSet',
    'InjurySet',
    'ReversalSet',
    'RevengeSet',
    'ProtectionSet',
    'RiposteSet',
    'LifestealSet',
    'RageSet',
    'DestructionSet',
    'SpeedSet',
    'AttackSet',
}
# 仅在承伤/辅助/斗士等耐久向定位下才从 STOVE 采信生命/防御 2 件套，避免把新手装混进纯输出。
BULK_STYLES = {
    'tank',
    'support',
    'resist',
    'disruptor',
    'bruiser',
    'defense',
    'counter',
    'drain',
    'bulky_attack',
}
# 全球服高占比高抗玩法的非辅助角色（补充社区抗性需求信号）。
RESIST_CARRY_CODES = {'c4035'}
SET_CN = {
    'HealthSet': '生命',
    'DefenseSet': '防御',
    'AttackSet': '攻击',
    'SpeedSet': '速度',
    'CriticalSet': '暴击',
    'HitSet': '命中',
    'DestructionSet': '破灭',
    'LifestealSet': '吸血',
    'CounterSet': '反击',
    'ResistSet': '抵抗',
    'UnitySet': '夹攻',
    'RageSet': '愤怒',
    'ImmunitySet': '免疫',
    'PenetrationSet': '穿透',
    'RevengeSet': '复仇',
    'InjurySet': '伤口',
    'ProtectionSet': '守护',
    'TorrentSet': '激流',
    'ReversalSet': '逆袭',
    'RiposteSet': '回击',
    'WarfareSet': '开战',
    'PursuitSet': '追击',
    'WeakeningSet': '弱化',
    'FervorSet': '全力',
}
ROLE_CN = {
    'knight': '骑士',
    'warrior': '战士',
    'assassin': '盗贼',
    'ranger': '射手',
    'mage': '魔导士',
    'manauser': '精灵师',
}
ELEMENT_CN = {
    'fire': '火焰',
    'ice': '寒气',
    'wind': '自然',
    'light': '光明',
    'dark': '黑暗',
    'aether': '以太',
}


def uses_effectiveness(skills):
    for skill in skills:
        names = [
            effect['name'].split('（')[0]
            for effect in skill['effects']
            if effect['kind'] == 'debuff'
        ]
        for part in skill['description'].splitlines():
            if '根据效果命中' in part or ('转移' in part and '弱化效果' in part and '敌' in part):
                return True
            if '。无视效果抗性。' in part or '不会被附加' in part:
                continue
            if re.search(
                r'(?:解除(?:目标|敌人|全体敌人|随机敌人|敌人的|全体敌人的|对方)?[^。]*(?:个强化|所有强化|强化效果)'
                r'|使(?:目标|敌人|全体敌人)[^。]*强化效果[^。]*减少)',
                part,
            ):
                return True
            for name in names:
                if name + '对方' in part or re.search(
                    r'(?:造成|使其|使目标|附加|赋予)[^。]*' + re.escape(name), part
                ):
                    return True
    return False


DISABLE_DEBUFFS = {'晕眩', '睡眠', '恐惧'}
# 满强化转职树新增的 85% 概率弱化（见 crates/e7-app/src/gear/specialty.rs）。
SC_EXACT_85_DEBUFF = {'c5001'}


def _parse_chances_in_sentence(sent, debuff_names):
    """解析单句中针对敌人的弱化/驱散/冷却干扰效果的最大强化触发概率。"""
    out = []
    if '无视效果抗性' in sent and not any(
        k in sent for k in ('若', '处于', '低于', '高于', '状态')
    ):
        return out
    if '不会被附加' in sent or '免疫' in sent:
        return out
    if re.search(r'(?:解除自身|使自身)', sent) and not re.search(r'攻击[^。]*敌人', sent):
        return out

    matches = list(re.finditer(r'(?:各有|并各有|且有|并有|有)?(\d+)(?:\((\d+)\))?%的几率', sent))
    if not matches:
        for name in debuff_names:
            if name + '对方' in sent or re.search(
                r'(?:造成|使其|使目标|附加|赋予)[^。]*' + re.escape(name), sent
            ):
                out.append((name, 100))
        if re.search(
            r'(?:解除(?:目标|敌人|全体敌人|随机敌人|敌人的|全体敌人的|对方)?[^。]*(?:个强化|所有强化|强化效果)'
            r'|使(?:目标|敌人|全体敌人)[^。]*强化效果[^。]*减少)',
            sent,
        ):
            out.append(('驱散', 100))
        return out

    for i, m in enumerate(matches):
        pct = int(m.group(2) or m.group(1))
        start = m.end()
        end = matches[i + 1].start() if i + 1 < len(matches) else len(sent)
        seg = sent[start:end]
        for name in debuff_names:
            if name in seg:
                # 排除类似 c1168 S3 的自身晕眩。
                if re.search(
                    r'(?:解除自身|使自身)[^。]*' + re.escape(name), sent
                ) and not re.search(r'攻击(?:全体)?敌人[^。]*' + re.escape(name), sent):
                    continue
                out.append((name, pct))
        if (
            re.search(r'解除[^，。]*(?:强化|个强化|所有强化)|强化效果[^，。]*减少', seg)
            and '自身' not in seg[:6]
            and '我军' not in seg[:8]
        ):
            out.append(('驱散', pct))
        if '冷却时间增加' in seg or '资源减少' in seg:
            out.append(('机制干扰', pct))
    return out


def weakening_set_reason(skills, code):
    """弱化套（+15% 速度、+15% 弱化发生率）：
    1. 满强化后仍未满 100% 的无法行动类弱化（晕眩/睡眠/恐惧），回收已满 100% 英雄；
    2. 收益明显且满强化概率刚好 85%（+15% 恰好满概率）的弱化/驱散/干扰效果。
    """
    if code in SC_EXACT_85_DEBUFF:
        return '转职弱化概率 85%，有效分足够时推荐弱化套'
    has_non100_cc = False
    has_exact_85 = False
    for skill in skills:
        dnames = [
            effect['name'].split('（')[0]
            for effect in skill['effects']
            if effect['kind'] == 'debuff'
        ]
        for sent in re.split(r'[。\n]', skill['description']):
            for name, pct in _parse_chances_in_sentence(sent, dnames):
                if name in DISABLE_DEBUFFS and pct < 100:
                    has_non100_cc = True
                if pct == 85:
                    has_exact_85 = True
    if has_exact_85:
        return '弱化/驱散概率 85%（+15% 满概率），有效分足够时推荐弱化套'
    if has_non100_cc:
        return '可附加未满概率无法行动类弱化，有效分足够时推荐弱化套'
    return None


def deals_extra_damage(db, code, skills):
    for sk in (db['heroSkills'].get(code, {}) or {}).get('skills', []) or []:
        for v in sk.get('variants', []) or []:
            if (v.get('damage') or {}).get('extraDamage'):
                return True
    for skill in skills:
        desc = skill['description']
        if re.search(r'(?<!降低)额外伤害(?!降低)|造成.{0,20}额外伤害', desc):
            if '额外伤害降低' not in desc or '造成' in desc:
                return True
    return False


def s3_starts_on_cooldown(skills):
    return len(skills) >= 3 and '首次战斗开始时，技能冷却时间增加到最多' in skills[2]['description']


def signals(db, code, online, skills):
    info = db['characters'][code]
    base = (db['panelPlanningHeroes'].get(code) or {}).get('base') or {}
    scale_sum = collections.Counter()
    scale_cnt = collections.Counter()
    crit_yes = crit_no = 0
    single = False
    slots = 0
    for sk in (db['heroSkills'].get(code, {}) or {}).get('skills', []) or []:
        reference = online.get(f'S{sk["slot"]}') or {}
        peaks = collections.Counter()
        hits = []
        slots += 1
        for v in sk.get('variants', []) or []:
            dmg = v.get('damage')
            if not isinstance(dmg, dict) or not (
                dmg.get('attRate') or any((dmg.get('bonusAtt') or {}).values())
            ):
                continue
            hits.append(dmg.get('canCrit', True))
            single |= (
                not dmg.get('isAoe')
                and not skills[sk['slot'] - 1]['multi_target']
                and (dmg.get('defPen') or 0) < 1
                and (reference.get('penetration') or 0) < 1
            )
            for sec in ('bonusAtt', 'damageIncrease'):
                for k, val in (dmg.get(sec) or {}).items():
                    if isinstance(val, (int, float)) and val > 0 and k != 'flat':
                        peaks[k] = max(peaks[k], val)
        if not hits:
            continue
        if any(hits):
            crit_yes += 1
        else:
            crit_no += 1
        if not peaks:
            slot_idx = sk['slot'] - 1
            slot_rows = (
                [line for group in skills[slot_idx]['multipliers'] for line in group['rows']]
                if 0 <= slot_idx < len(skills)
                else []
            )
            # Fribbels 的 selfHpScaling 可能混入「目标最大生命值」倍率（如萝里娜、索尔、维尔萝娜），
            # 仅在技能倍率明确标注「自身」对应属性成长时才回退采信。
            self_label = {'def': '自身 防御力', 'max_hp': '自身 最大生命值', 'speed': '自身 速度'}
            for key, field in (
                ('def', 'selfDefScaling'),
                ('max_hp', 'selfHpScaling'),
                ('speed', 'selfSpdScaling'),
            ):
                if reference.get(field, 0) > 0 and any(self_label[key] in row for row in slot_rows):
                    peaks[key] = reference[field]
        scale_sum.update(peaks)
        scale_cnt.update(peaks.keys())
    devotion = ((info.get('devotionSkillSelf') or {}).get('type')) or ''
    return {
        'name': info['name'],
        'role': info.get('role') or '',
        'acc': (base.get('acc') or 0) * 100,
        'sum': scale_sum,
        'cnt': scale_cnt,
        'crit_yes': crit_yes,
        'crit_no': crit_no,
        'damage_share': (crit_yes + crit_no) / max(slots, 1),
        'speed': base.get('speed', 0),
        'single': single,
        'code': code,
        'devotion': devotion,
    }


def dominant(s):
    """主成长属性：先看非速度系的系数和，再看出现次数（含速度）。"""
    for key, cn in (('def', '防御'), ('max_hp', '生命'), ('att', '攻击')):
        if s['sum'].get(key, 0) > 0 and s['sum'][key] >= max(s['sum'].values(), default=0):
            return cn
    if s['cnt'].get('speed', 0) > 0 and all(
        s['cnt'].get(k, 0) <= s['cnt']['speed'] for k in ('max_hp', 'def')
    ):
        return '速度'
    for key, cn in (('max_hp', '生命'), ('def', '防御')):
        if s['cnt'].get(key, 0) > 0:
            return cn
    return '职业'


def recommend(s):
    role = s['role']
    crit_capable = s['crit_yes'] > 0
    dom = dominant(s)
    if crit_capable and s['code'] in {'c1114', 'c1117', 'c2109'}:
        return 'counter', True
    if crit_capable and dom == '防御' and s['code'] == 'c1129':
        return 'drain', True
    if s['code'] in {'c1125', 'c1126'}:
        return 'opener', False
    if s['code'] == 'c1118' and crit_capable:
        return 'fast', True
    if role == 'manauser':
        if s['devotion'] == 'res':
            return 'resist', False
        if s['devotion'] == 'acc':
            return 'disruptor', False
        if s['devotion'] == 'cri' and crit_capable:
            return 'damage', True
        return 'support', False
    if role == 'knight':
        if not crit_capable and s['devotion'] == 'att_rate':
            return 'bulky_attack', False
        if s['devotion'] == 'acc':
            return 'disruptor', False
        if (
            crit_capable
            and s['sum'].get('def', 0) >= 0.8
            and s['cnt'].get('def', 0) >= s['cnt'].get('max_hp', 0)
        ):
            return 'defense', True
        if crit_capable and s['devotion'] == 'cri':
            return ('bruiser' if dom == '生命' else 'counter'), True
        return 'tank', False
    # 机制：不能暴击的英雄绝不给暴击方向。
    if not crit_capable:
        if role in ('mage', 'ranger'):
            return 'control', False
        if dom == '生命':
            return 'tank', False
        return 'attack', False
    # 控制型法师/射手：专精命中（devotion=acc）或基础命中达标且多为功能技能。
    if role in ('mage', 'ranger') and s['devotion'] == 'acc':
        return ('opener' if s['speed'] >= 120 else 'control'), False
    if dom == '防御':
        return 'defense', True
    if dom == '生命':
        return 'bruiser', True
    if dom == '速度':
        return 'fast', True
    if role == 'assassin':
        return 'fast', True
    if role in ('mage', 'ranger') and s['acc'] >= 18 and s['damage_share'] < 0.75:
        return 'control', False
    return 'damage', True


# Checked the successful-hit clauses on the linked Epic7DB skill pages. These
# apply to key attacks, sometimes conditionally, never to the displayed panel.
CRIT_DAMAGE_ONLY = {
    'c1009': 'damage',
    'c1019': 'bruiser',
    'c1183': 'bruiser',
    'c1191': 'fast',
    'c2009': 'damage',
    'c2047': 'counter',
    'c2071': 'damage',
    'c2076': 'bruiser',
    'c2127': 'damage',
    'c2129': 'bruiser',
    'c5089': 'fast',
    'c5110': 'damage',
}


def has_self_counter_kit(skills):
    text = ' '.join(skill.get('description', '') for skill in skills)
    for phrase in (
        '不会触发反击',
        '不触发反击',
        '无法触发反击',
        '无法反击',
        '无法发动反击',
        '反击不可',
        '不会反击',
        '不发动反击',
        '免疫反击',
    ):
        text = text.replace(phrase, '')
    return '反击' in text


def cross_check(s, initial, shares, mean, skills=()):
    """Require corroborating signals before changing a skill-based recommendation."""
    code = s['code']
    if code in CRIT_DAMAGE_ONLY and s['crit_yes']:
        return CRIT_DAMAGE_ONLY[code], True
    # For heroes missing from the community index, require both an effectiveness
    # imprint and an unambiguous speed + hit set majority before changing style.
    if (
        not mean
        and s['speed'] >= 125
        and s['devotion'] == 'acc'
        and shares.get('set_speed', 0) >= 45
        and shares.get('set_acc', 0) >= 30
    ):
        return 'opener', False
    if not mean or not shares:
        return initial
    style, crit = initial
    atk, hp, defense, speed, chance, damage, hit, resist = mean['stats']
    offensive = shares.get('set_cri', 0) + shares.get('set_cri_dmg', 0)
    durable = shares.get('set_max_hp', 0) + shares.get('set_def', 0)
    utility = shares.get('set_acc', 0) + shares.get('set_speed', 0)
    # Additional damage, injuries, cleanse and burns are not captured by the
    # largest direct-damage multiplier. Confirm the corresponding gearing first.
    if code == 'c1137' and defense >= 2200 and shares.get('set_def', 0) >= 15 and damage < 190:
        return 'defense', False
    if code == 'c1170' and hp >= 17500 and chance >= 85 and damage >= 250 and offensive >= 20:
        return 'bruiser', True
    if (
        code in {'c1159', 'c2073'}
        and hp >= 20000
        and speed >= 200
        and utility >= 30
        and damage < 215
    ):
        return 'support', False
    if code in {'c1179', 'c2085', 'c5016'} and atk >= 3200 and damage < 190 and utility >= 25:
        return 'attack', False
    if code == 'c1148' and resist >= 150 and shares.get('set_res', 0) >= 20:
        return 'resist', False
    # 宝剑君主伊赛丽亚（c6024）：反击翻倍 + 攻击防护罩/额外伤害，实际为攻血坦打而非纯承伤。
    if code == 'c6024' and atk >= 3500 and hp >= 17000 and shares.get('set_counter', 0) >= 20:
        return 'bulky_attack', False
    # 扭曲亡灵凯隆（c2023）：低速吸血高抗反击，并非高速输出。
    if (
        code == 'c2023'
        and speed < 170
        and resist >= 80
        and shares.get('set_vampire', 0) >= 20
        and shares.get('set_res', 0) >= 15
    ):
        return 'drain', True
    # A crit set alone is not evidence for a crit build. Require both high means,
    # an eligible damage skill and common offensive sets, or HP-scaling knights.
    if not crit and s['crit_yes'] and chance >= 85 and damage >= 230:
        if dominant(s) == '生命' and s['role'] == 'knight' and durable >= 15 and hp >= 16500:
            return 'bruiser', True
        if offensive >= 15 or (offensive >= 10 and shares.get('set_att', 0) >= 15 and atk >= 3000):
            if shares.get('set_vampire', 0) >= 30:
                return 'drain', True
            if dominant(s) == '防御':
                return 'defense', True
            if dominant(s) == '生命':
                return 'bruiser', True
            return ('fast' if speed >= 225 else 'damage'), True
    # Low crit chance alone is ambiguous for guaranteed crits. Check damage too.
    if chance <= 55 and damage <= 195 and offensive < 15:
        if utility >= 40 and speed >= 265 and (hit >= 55 or crit):
            return 'opener', False
        if crit and hit >= 80 and utility >= 30:
            return ('disruptor' if hp >= 17500 and speed < 230 else 'control'), False
        if crit and durable >= 20 and (hp >= 18000 or defense >= 1900) and atk < 2600:
            return 'tank', False
        if crit and resist >= 95 and shares.get('set_res', 0) >= 12:
            return 'resist', False
        if (
            style in {'control', 'damage', 'fast'}
            and atk >= 3600
            and shares.get('set_att', 0) >= 15
        ):
            return 'attack', False
    # 自带反击机制或社区以反击/回击套为主的输出多为中低速或沉底，不按高速输出评分；
    # 盗贼职业默认初判 fast，若社区均速偏低且并非速度套主流，也回收为常规暴击输出。
    if crit and style in {'fast', 'damage'}:
        cnt = shares.get('set_counter', 0)
        rip = shares.get('set_riposte', 0)
        spd_share = shares.get('set_speed', 0)
        vamp = shares.get('set_vampire', 0)
        if (cnt >= 20 or rip >= 20) and speed < 205:
            return 'counter', True
        if style == 'fast':
            if (cnt >= 13 and cnt > spd_share and speed < 185) or (
                has_self_counter_kit(skills) and vamp >= 30 and speed < 190
            ):
                return 'counter', True
            if speed < 205 and spd_share < 20:
                return 'damage', True
    return initial


def skill_fit(skills, style, code):
    # 每槽同类成长只取一次，避免烧魂、变身及多段描述叠加。单位为每次等价强化的偏好分。
    growth = [0.0] * 9
    notes = []
    names = ['攻击力', '最大生命值', '防御力', '速度']
    offense = style not in ('control', 'opener', 'disruptor', 'support', 'tank', 'resist')
    for slot, skill in enumerate(skills, 1):
        rows = [line for group in skill['multipliers'] for line in group['rows']]
        best = [0.0] * 4
        for line in rows:
            m = re.match(
                r'(生命恢复|防护罩|额外伤害|伤害加成)：([\d.]+)% 自身 (攻击力|最大生命值|防御力|速度)(?:$|\n)',
                line,
            )
            if not m:
                continue
            kind, ratio, stat = m.groups()
            if kind == '伤害加成' and not offense:
                continue
            i = names.index(stat)
            scale = (100, 20, 100, 0.1)[i]
            best[i] = max(best[i], min(float(ratio) / scale, 1.0) * 0.3)
            notes.append(f'S{slot}{kind}随{stat}成长')
        for i, weight in enumerate(best):
            growth[i] += weight
        if offense and any(re.match(r'基础倍率\(Attack Rate\)：[1-9]', line) for line in rows):
            growth[0] += 0.08
        if any(line.startswith('固定额外伤害') for line in rows):
            notes.append('固定追加不乘双暴')
        if any(line.startswith('生命恢复：') and line.endswith('% 伤害量') for line in rows):
            notes.append('伤害转治疗随输出受益')
    text = ' '.join(skill['description'] for skill in skills)
    if (
        re.search(r'受到攻击后?[^。]{0,26}发动反击|自身受到暴击时[^。]{0,12}发动反击', text)
        or code == 'c2188'
    ):
        growth[1] += 0.12
        growth[2] += 0.12
        notes.append('反击重视承伤')
    if '进行伤害分配' in text:
        growth[1] += 0.15
        growth[2] += 0.1
        notes.append('伤害分配重视生存')
    if '额外使用' in text and offense:
        growth[3] += 0.08
        notes.append('追击重视循环，不重复累计同槽倍率')
    if style in ('opener', 'control', 'support', 'disruptor'):
        growth[3] += 0.18
    if style in ('tank', 'resist'):
        growth[1] += 0.1
        growth[2] += 0.1
    if '单次所受伤害量上限' in text:
        growth[1] *= 0.5
        growth[3] += 0.12
        notes.append('单次限伤，偏向尽快行动')
    if '暴击时，获得额外回合' in text:
        growth[4] = 0.35
        notes.append('暴击触发额外回合')
    if '发动夹攻时，使全体我军人员' in text:
        growth[8] = 0.6
        notes.append('夹攻触发全队速攻值提升')
    elif '在夹攻状态下发动时' in text:
        growth[8] = 0.25
        notes.append('夹攻触发全体攻击与全队拉条')
    if re.search(r'造成[^。]{0,14}(?:出血|烧伤|炸弹)', text):
        growth[0] += 0.25
        # 无条件「无视效果抗性」的异常不加命中权重（如该隐 c1152）。
        if any(
            re.search(r'造成[^。]{0,14}(?:出血|烧伤|炸弹)', sent) and '无视效果抗性' not in sent
            for sent in re.split(r'[。\n]', text)
        ):
            growth[6] += 0.2
        notes.append('异常伤害重视攻击，不计双暴乘区')
    if code == 'c1133':
        growth[0] = 0.18
        growth[6] = 0.24
        notes.append('先手 S3 无法暴击，神威 S1 另计')
    if code == 'c2188':
        growth[0] = 0.0
    if offense and not any(growth):
        growth[0] = 0.08
    return [round(min(v, 0.65), 3) for v in growth], '、'.join(dict.fromkeys(notes))


def main():
    db = json.loads(gzip.open(ROOT / 'assets/heroes.json.gz', 'rt', encoding='utf-8').read())
    with gzip.open(ROOT / 'assets/hero-skills.json.gz', 'rt', encoding='utf-8') as source:
        guide = json.load(source)
    with gzip.open(ROOT / 'assets/hero-supplement.json.gz', 'rt', encoding='utf-8') as source:
        supplement = json.load(source)
        online = {hero['code']: hero['skills'] for hero in supplement.values()}
    if '--refresh-samples' in sys.argv:
        refresh_samples(db, {hero['code']: name for name, hero in supplement.items()})
    samples = json.loads(SAMPLES.read_text(encoding='utf-8'))
    sources = json.loads((ROOT / 'assets/hero-sources.json').read_text(encoding='utf-8'))
    official = sources['heroes']
    community = sources['community']
    rankings = sources.get('rankings') or {}
    set_keys = {name: key for key, name in SET_CN.items()}
    set_sizes = {
        set_keys[item['name'].removesuffix('套装').removesuffix('值')]: item['set_number']
        for item in db['itemSets'].values()
        if item['name'].removesuffix('套装').removesuffix('值') in set_keys
    }

    def set_key(key):
        return set_keys[db['itemSets'][key]['name'].removesuffix('套装').removesuffix('值')]

    def real_ranking_counts(code):
        counts = collections.Counter()
        for build in rankings.get(code, []):
            if build.get('source') == '社区均值':
                continue
            for part in build.get('sets', '').split('＋'):
                name = part.split('×')[0]
                if name in set_keys:
                    counts[set_keys[name]] += 1
        return counts

    def compatible_from_source(
        key, style, crit_need, damage_only, avoid, code, source_share, from_sample, atk_heavy=False
    ):
        if key in avoid:
            return False
        if not crit_need and key in {'CriticalSet', 'DestructionSet'}:
            return False
        if damage_only and code != 'c2129' and key == 'CriticalSet':
            return False
        if key in {'HealthSet', 'DefenseSet'}:
            return from_sample or style in BULK_STYLES
        if key == 'AttackSet':
            return from_sample or atk_heavy or style in {'damage', 'fast', 'attack', 'bulky_attack'}
        if key == 'ResistSet':
            return from_sample or style in BULK_STYLES or source_share >= 10
        if key == 'PenetrationSet':
            return key not in avoid
        if key == 'HitSet':
            return (
                from_sample
                or style in {'control', 'opener', 'disruptor', 'attack', 'bulky_attack'}
                or source_share >= 10
            )
        if key == 'CriticalSet':
            return crit_need and not (damage_only and code != 'c2129')
        if key == 'DestructionSet':
            return crit_need
        if key == 'TorrentSet':
            return from_sample or crit_need or style in {'damage', 'fast', 'attack'}
        if key in SIGNATURE_FOUR_SETS or key in {
            'WarfareSet',
            'PursuitSet',
            'WeakeningSet',
            'FervorSet',
            'ImmunitySet',
            'UnitySet',
        }:
            return True
        return from_sample

    table = {}
    rows = []
    changed = 0
    for code in sorted(db['characters']):
        if code in ('m0063', 'm0171'):
            continue
        s = signals(db, code, online.get(code, {}), guide['heroes'][code])
        tags = official[code]
        s['role'] = tags['role']
        shares = tags['sets']
        mean = community.get(code)
        initial = recommend(s)
        style, crit_need = cross_check(s, initial, shares, mean, guide['heroes'][code])
        max_crit = any(
            '暴击率、暴击伤害提升至最高' in effect['description']
            for skill in guide['heroes'][code]
            for effect in skill['effects']
        )
        if max_crit:
            crit_need = False
        damage_only = crit_need and code in CRIT_DAMAGE_ONLY
        changed += initial != (style, crit_need) or damage_only
        sample = samples['heroes'].get(code)
        rank_counts = real_ranking_counts(code)
        official_by_key = {
            set_key(key): share for key, share in shares.items() if key in db['itemSets']
        }
        sample_rates = {}
        evidence = ['技能']
        if shares:
            evidence.append('STOVE 穿戴')
        if mean:
            evidence.append('社区面板')
        if sample and sample['count'] >= 30:
            evidence.append('社区套装')
            for key, count in sample['sets'].items():
                ratio = count / sample['count']
                if ratio >= 0.2:
                    sample_rates[set_key(key)] = ratio
        if damage_only:
            evidence.append(
                'S3 和体罚命中必暴，普通 S1 按面板暴击率计算'
                if code == 'c2129'
                else '主力技能命中必暴，优先暴伤'
            )
        if max_crit:
            evidence.append('强化形态暴击率、暴击伤害提升至最高，无需双暴')
        elif style == 'defense' and not crit_need:
            evidence.append('额外伤害随防御力提升，无需双暴')
        candidates = list(SETS_BY_STYLE[style])
        if style == 'defense' and not crit_need:
            candidates = ['DefenseSet', 'SpeedSet', 'ImmunitySet', 'ResistSet', 'HealthSet']
        if damage_only and 'DestructionSet' not in candidates:
            candidates.append('DestructionSet')
        avoid = []
        if code == 'c2128':
            avoid.extend(['ImmunitySet', 'ResistSet', 'ProtectionSet'])
            evidence.append('攻击的 40% 额外转为防御，自身不受强化与弱化影响')
        if code in {'c3123', 'c4123'}:
            evidence.append('后排队友获得自身 100% 的效果抗性')
        if not uses_effectiveness(guide['heroes'][code]):
            avoid.append('HitSet')
        if not s['single']:
            avoid.append('PenetrationSet')
        if damage_only and code != 'c2129':
            avoid.append('CriticalSet')
        # 机制特化套装置于常规推荐之后，仅在有效分足够时由求解器优先选取。
        bonus_sets = []
        if reason := weakening_set_reason(guide['heroes'][code], code):
            bonus_sets.append('WeakeningSet')
            evidence.append(reason)
        if deals_extra_damage(db, code, guide['heroes'][code]):
            bonus_sets.append('PursuitSet')
            evidence.append('自带额外伤害，有效分足够时推荐追击套')
        if s3_starts_on_cooldown(guide['heroes'][code]):
            bonus_sets.append('WarfareSet')
            evidence.append('S3 开局处于冷却，有效分足够时推荐开战套')
        if code == 'c5009' and official_by_key.get('UnitySet', 0) >= 5:
            bonus_sets.append('UnitySet')
        if code == 'c1179':
            avoid.append('LifestealSet')
            evidence.append('无法恢复生命值，排除吸血套')

        growth, detail = skill_fit(guide['heroes'][code], style, code)
        atk_heavy = growth[0] >= 0.25
        if mean and (
            code in RESIST_CARRY_CODES
            or (
                style not in {'support', 'tank', 'resist', 'drain'}
                and mean['stats'][7] >= 80
                and official_by_key.get('ResistSet', 0) >= 10
            )
        ):
            growth[7] = max(growth[7], 0.15)
            detail = '、'.join(filter(None, [detail, '高抗配置重视效果抗性']))

        # 汇总候选套装：定位基础 + 样本 (>=20%) + STOVE (>=10% 且兼容) + 真实榜单 (特征 4 件套或高频) + 机制特化。
        pool = []
        for key in sample_rates:
            if compatible_from_source(
                key, style, crit_need, damage_only, avoid, code, 0, True, atk_heavy
            ):
                pool.append(key)
        for key, share in official_by_key.items():
            threshold = 15 if key == 'AttackSet' and style != 'attack' else 10
            if share >= threshold and compatible_from_source(
                key, style, crit_need, damage_only, avoid, code, share, False, atk_heavy
            ):
                pool.append(key)
        for key, cnt in rank_counts.items():
            if (
                cnt >= 2 or (key in SIGNATURE_FOUR_SETS and official_by_key.get(key, 0) >= 5)
            ) and compatible_from_source(
                key,
                style,
                crit_need,
                damage_only,
                avoid,
                code,
                official_by_key.get(key, 0),
                False,
                atk_heavy,
            ):
                pool.append(key)
        pool.extend(candidates)
        pool.extend(bonus_sets)

        def keep_set(key):
            if key in avoid:
                return False
            if damage_only and code != 'c2129' and key == 'CriticalSet':
                return False
            if not crit_need and key in {'CriticalSet', 'DestructionSet'}:
                return False
            if key in bonus_sets:
                return True
            if key in EVIDENCE_ONLY_SETS:
                # 本职定位（如 drain 吸血续航）保留；其余必须有 STOVE >=5%、样本 >=20% 或真实榜单支撑。
                if key == 'LifestealSet' and style == 'drain':
                    return True
                if key == 'UnitySet' and code == 'c3032':
                    return True
                return (
                    official_by_key.get(key, 0) >= 5
                    or key in sample_rates
                    or rank_counts.get(key, 0) > 0
                )
            return True

        valid_pool = [key for key in dict.fromkeys(pool) if keep_set(key)]

        def set_score(key):
            score = 0.0
            if key in sample_rates:
                score += sample_rates[key] * 200.0
            score += official_by_key.get(key, 0.0) * 1.2
            score += min(rank_counts.get(key, 0), 3) * 12.0
            if key in candidates:
                idx = candidates.index(key)
                score += max(2.0, 12.0 - idx * 2.0)
            if key in bonus_sets:
                score += 8.0
            return score

        ranked = sorted(
            valid_pool, key=lambda key: (-set_score(key), set_sizes.get(key, 2) != 4, key)
        )
        # 主/副分层排序：第 1 位为最强 4 件套，第 2 位为强支撑 2 件套（或次强 4 件套），
        # 既符合 4+2 阅读直觉，也让求解器 rank < 2 的 1.5 分精准落在核心主副套装上。
        ordered = []
        first_four = next((k for k in ranked if set_sizes.get(k) == 4), None)
        if first_four:
            ordered.append(first_four)
        rest = [k for k in ranked if k != first_four]
        first_two = next((k for k in rest if set_sizes.get(k) == 2 and set_score(k) >= 10.0), None)
        if first_two:
            ordered.append(first_two)
            rest = [k for k in rest if k != first_two]
        ordered.extend(rest)
        # 保持列表精炼：主流最多 6 套，机制特化套（弱化/追击/开战）始终保留不被裁掉。
        head = ordered[:6]
        tail_bonus = [k for k in ordered[6:] if k in bonus_sets]
        sets = head + tail_bonus

        # 青血演舞萝菲的强化档位取决于回合开始时消耗的生命，激流会降低可达档位。
        if code == 'c5019':
            growth = [0.35, 0.35, 0.0, 0.25, 0.15, 0.15, 0.0, 0.0, 0.0]
            sets = [
                'SpeedSet',
                'HealthSet',
                'PenetrationSet',
                'LifestealSet',
                'DestructionSet',
                'ImmunitySet',
            ]
            avoid = ['TorrentSet']

        if detail:
            evidence.append(detail)
        table[code] = {
            'growth': growth,
            'role': tags['role'],
            'element': tags['element'],
            'style': style,
            'crit_need': crit_need,
            'crit_damage_only': damage_only,
            'sets': sets,
            'avoid': avoid,
            'evidence': '、'.join(evidence),
        }
        rows.append((code, s, initial, style, crit_need, sets))
    out = ROOT / 'assets/hero-recommendations.json.gz'
    payload = json.dumps(table, ensure_ascii=False, separators=(',', ':')).encode()
    out.write_bytes(gzip.compress(payload, mtime=0))
    print(f'wrote {out} ({len(table)} heroes, {changed} corrections)')

    doc = ROOT / 'docs/hero-recommendations.md'
    lines = [
        '# 英雄官方分类与配装建议',
        '',
        f'[STOVE 角色表](https://static-pubcomm.onstove.com/gameRecord/epic7/epic7_hero.json) 提供 {len(table)} 位英雄的职业和属性。'
        f'{sources["date"]} 查询[全球服穿戴榜](https://epic7.onstove.com/zh-TW/guide/wearingStatus)，其中 {sum(bool(x["sets"]) for x in official.values())} 位有常用套装记录。',
        '配装方向由本工具推断。百里 2026-12-10 快照提供技能，Fribbels herodata 补充伤害目标、穿透与成长。',
        f'{sources["community_date"]} 从 [Epic7DB](https://epic7db.com/heroes) 核对 {len(community)} 位英雄的 Fribbels 玩家均值。'
        f'另有 {samples["date"]} 的 [Fribbels Hero Library](https://fribbels.github.io/e7/hero-library.html) 套装抽样，覆盖 {len(samples["heroes"])} 位英雄、'
        f'{sum(sample["count"] for sample in samples["heroes"].values())} 条记录。两者同源，玩家群体可能重合。',
        '',
        f'根据技能、常见穿戴与社区面板，调整了 {changed} 位英雄的方向或双暴需求。箭头左侧为技能初判，右侧为当前建议。'
        f'其中 {sum(r["crit_damage_only"] for r in table.values())} 位英雄的主力技能命中必暴，按满足触发条件时的收益推荐只堆暴伤。面板保留实值，手选配装方向可覆盖。'
        '暴击率和暴伤均值代表玩家的原始配装，可能含溢出。点击均值可查看来源。缺样本处以横线标明。',
        '全球服仅保存占比至少 5% 的套装，表中列出前两项。占比至少 10% 且适合该方向的套装优先展示。'
        '社区套装样本至少 30 条且成套率达到 20% 时作为备选。穿透仅推荐给有可受益单体技能的英雄。使用占比不能代替实战胜率。',
        f'命中套依据 {guide["date"]} 的[百里技能图鉴](https://e7bot.top/)复核。仅有净化、免疫、自身弱化效果或无条件无视效果抗性的弱化时，不主动推荐命中套。'
        '仅解除强化效果、降低速攻值或增加冷却时间的英雄可按目标手动指定效果命中需求。无伤害的占位记录不作为穿透依据。',
        '运行 `python scripts/refresh_hero_sources.py` 和 `python scripts/refresh_hero_skills.py` 更新统计和技能，再运行 `python scripts/summarize_hero_recommendations.py` 离线生成。',
        '',
        '| 代码 | 英雄 | 官方属性 · 职业 | 配装建议 | 双暴需求 | 全球服常见套装 | 社区均值（速 / 暴击% / 暴伤%） | 备选套装 | 技能与配装依据 |',
        '|---|---|---|---|---|---|---|---|---|',
    ]
    for code, s, initial, style, crit_need, sets in rows:
        tags = official[code]
        reference = (
            '、'.join(f'{SET_CN[set_key(k)]} {v:g}%' for k, v in list(tags['sets'].items())[:2])
            or '—'
        )
        stats = '—'
        if mean := community.get(code):
            values = ' / '.join(map(str, mean['stats'][3:6]))
            stats = f'[{values}](https://epic7db.com/heroes/{mean["slug"]})'
        direction = STYLE_CN[style]
        if initial[0] != style:
            direction = f'{STYLE_CN[initial[0]]} → **{direction}**'
        need = '仅暴伤' if table[code]['crit_damage_only'] else '双暴' if crit_need else '无'
        if code == 'c2129':
            need = 'S3、体罚仅暴伤，普通 S1 双暴'
        if initial[1] != crit_need or table[code]['crit_damage_only']:
            need = f'{"双暴" if initial[1] else "无"} → **{need}**'
        lines.append(
            f'| {code} | {s["name"]} | {ELEMENT_CN[tags["element"]]} · {ROLE_CN[s["role"]]} | {direction} '
            f'| {need} | {reference} | {stats} '
            f'| {"、".join(SET_CN[x] for x in sets)} | {table[code]["evidence"]} |'
        )
    doc.write_text('\n'.join(lines) + '\n', encoding='utf-8')
    print(f'wrote {doc} ({len(rows)} rows)')


if __name__ == '__main__':
    main()
