"""Refresh public STOVE metadata and aggregate set shares, plus community means and ranked panels.

Run explicitly before summarize_hero_recommendations.py. No player records or
credentials are read. A failed refresh must not replace the last good snapshot.
"""

import gzip
import html
import http.client
import json
import math
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
if str(ROOT / 'scripts') not in sys.path:
    sys.path.insert(0, str(ROOT / 'scripts'))
OFFICIAL = 'https://static-pubcomm.onstove.com/gameRecord/epic7/epic7_hero.json'
GUIDE = 'https://api.onstove.com/pub-meta/v1.0/epic7/guide/wearing-status/'
COMMUNITY = 'https://epic7db.com/heroes'


def guide(path, **params):
    query = urllib.parse.urlencode(
        dict(world_code='world_global', lang_code='zh-CN', current_page=1, **params)
    )
    with urllib.request.urlopen(GUIDE + path + '?' + query, timeout=20) as response:
        result = json.load(response)
    if result['code'] != 0:
        raise ValueError((path, params, result.get('message')))
    return result['value']


def proportions(code):
    for attempt in range(3):
        try:
            record = guide('hero-equip-ranking', hero_code=code)
            break
        except (urllib.error.URLError, TimeoutError, http.client.HTTPException) as exc:
            if attempt == 2 or getattr(exc, 'code', 500) < 500:
                raise
            time.sleep(2**attempt)
    if record.get('total_count') == 0 and record.get('guide_list') == []:
        return {}
    if record.get('hero_code') != code:
        raise ValueError(f'STOVE returned the wrong hero for {code}')
    # Retain only common sets, not individual builds. Shares are not win rates.
    return {
        row['equip_code']: row['specific_gravity']
        for row in record['guide_list']
        if row['specific_gravity'] >= 5
    }


def community_panel(slug):
    for attempt in range(3):
        try:
            with urllib.request.urlopen(f'{COMMUNITY}/{slug}', timeout=16) as response:
                page = response.read().decode()
            break
        except (OSError, http.client.HTTPException, UnicodeDecodeError) as exc:
            if attempt == 2 or getattr(exc, 'code', 500) < 500:
                print(f'Skipping {slug}: {exc}', file=sys.stderr)
                return None
            time.sleep(2**attempt)
    page = re.sub(r'<(?:style|script)\b.*?</(?:style|script)>', '', page, flags=re.S)
    text = ' '.join(html.unescape(re.sub('<[^>]*>', ' ', page)).split())
    stats = re.search(
        r'Fribbels Hero Library .{0,300}?Average Stats: Attack: (\d+) Crit Chance: (\d+)% '
        r'Crit Damage: (\d+)% Defense: (\d+) Effectiveness: (\d+)% '
        r'Effect Resistance: (\d+)% Health: (\d+) Speed: (\d+)',
        text,
    )
    if not stats:
        return None
    atk, cc, cd, defense, eff, res, hp, speed = map(int, stats.groups())
    if hp < 2500 or speed < 75 or cd < 150:
        return None
    top = text.partition('Top Fribbels Builds')[2].partition('View All Fribbels Builds')[0]
    builds = re.findall(
        r'Build ([123]) Stats: Attack: (\d+) Defense: (\d+) Health: (\d+) '
        r'Crit Chance: (\d+)% Crit Damage: (\d+)% Effectiveness: (\d+)% '
        r'Effect Resistance: (\d+)% Speed: (\d+) Gear Sets ([^:]*?)'
        r'(?= Artifact| Build [123] Stats:|$)',
        top,
    )
    return {'slug': slug, 'stats': [atk, hp, defense, speed, cc, cd, eff, res], 'builds': builds}


def community(heroes, only=None):
    with gzip.open(ROOT / 'assets/hero-supplement.json.gz') as source:
        codes = {name: data['code'] for name, data in json.load(source).items()}
    with urllib.request.urlopen(COMMUNITY, timeout=25) as response:
        page = response.read().decode()
    links = re.findall(
        r'<li class="hero" data-name="([^"]+)" data-class="([^"]+)" '
        r'data-element="([^"]+)"[^>]*>\s*<a href="https://epic7db.com/heroes/([a-z0-9-]+)"',
        page,
    )
    slugs = {}
    for name, job, element, slug in links:
        # The index uses “Jack-O'” and includes trailing whitespace in “Kiris ”.
        code = codes.get(html.unescape(name).strip().removesuffix("'"))
        if code not in heroes or (only is not None and code not in only):
            continue
        role = {'Thief': 'assassin', 'Soul Weaver': 'manauser'}.get(job, job.lower())
        attr = 'wind' if element == 'Earth' else element.lower()
        if (role, attr) == (heroes[code]['role'], heroes[code]['element']):
            if code in slugs:
                raise ValueError(f'Ambiguous Epic7DB name: {name}')
            slugs[code] = slug
    result = {}
    with ThreadPoolExecutor(4) as workers:
        for code, row in zip(slugs, workers.map(community_panel, slugs.values()), strict=True):
            if row:
                result[code] = row
    if len(slugs) >= 200 and len(result) < 200:
        raise ValueError(f'Unexpected community coverage: {len(result)}')
    return dict(sorted(result.items()))


def official_data():
    with gzip.open(ROOT / 'assets/heroes.json.gz') as source:
        db = json.load(source)
    with urllib.request.urlopen(OFFICIAL, timeout=20) as response:
        official = {row['code']: row for row in json.load(response)['zh-CN']}
    guide_list = guide('hero-list', hero_code='c1001', is_paging='N')['guide_list']
    guide_index = {row['hero_code']: row for row in guide_list}
    heroes = {}
    for code in sorted(db['characters']):
        hero = official[code]
        job, element = hero['job_cd'], hero['attribute_cd']
        if code in guide_index:
            row = guide_index[code]
            if (row['job_code'], row['attribute_code']) != (job, element):
                raise ValueError(f'Conflicting STOVE labels: {code}')
        heroes[code] = {'role': job, 'element': element}
    with ThreadPoolExecutor(3) as workers:
        for code, shares in zip(heroes, workers.map(proportions, heroes), strict=True):
            heroes[code]['sets'] = shares
    return {'date': date.today().isoformat(), 'heroes': heroes}


def fribbels_top(name, code, artifacts):
    # 按 Hero Library 的 gs 排名：先扣溢出，再截前百，不能把筛选后的顺序当作原名次。
    url = 'https://krivpfvxi0.execute-api.us-west-2.amazonaws.com/dev/getBuilds'
    rows = None
    for attempt in range(3):
        try:
            with urllib.request.urlopen(url, data=name.encode(), timeout=25) as response:
                rows = json.load(response)['data']
            break
        except (OSError, http.client.HTTPException) as exc:
            if attempt == 2 or getattr(exc, 'code', None) in (403, 429):
                raise
            time.sleep(3 * (attempt + 1))
    rows = [r for r in rows if r['unitCode'] == code and r['artifactCode'] in artifacts]
    rows.sort(
        key=lambda r: (
            -math.ceil(r['gs'] - max(0, r['chc'] - 100) * 1.6 - max(0, r['chd'] - 350) * 1.14)
        )
    )
    return rows[:100]


def ranked_builds(db, recommendations, official, code, rows, source, set_names):
    names = {key.removesuffix('Set'): name for key, name in set_names.items()}
    sets = {k: v['name'].removesuffix('套装').removesuffix('值') for k, v in db['itemSets'].items()}
    size = {sets[k]: v['set_number'] for k, v in db['itemSets'].items()}
    rec = recommendations[code]
    avoid = {names[k[:-3]] for k in rec['avoid'] if k[:-3] in names}
    hero = db['panelPlanningHeroes'][code]
    base = hero['base']
    innate = round((base['cri'] + hero['permanentPassive'].get('cri', 0)) * 100)
    cap = 50 if code in ('c1119', 'c1133') else 100
    # 玩法以主套装和面板用途区分。每组只取一条，不对各列独立取最大值。
    selected = {}
    for position, row in enumerate(rows, 1):
        broken = 0
        if source == '社区均值':
            rank = 0
            gear = [row[0]]
            atk, hp, defense, spd, cc, cd, eff, res = row[1]
        elif source == 'Fribbels':
            rank = position
            gear = []
            for key, count in row['sets'].items():
                if key not in sets:
                    gear = None
                    break
                pieces = int(count)
                set_name = sets[key]
                size_piece = size[set_name]
                gear.extend([set_name] * (pieces // size_piece))
                broken += pieces % size_piece
            if gear is None:
                continue
            atk, hp, defense, spd, cc, cd, eff, res = (
                row[k] for k in ('atk', 'hp', 'def', 'spd', 'chc', 'chd', 'eff', 'efr')
            )
        else:
            rank = int(row[0])
            tokens = row[9].split()
            if not tokens or any(token not in names for token in tokens):
                continue
            gear = [names[token] for token in tokens]
            broken = 6 - sum(size.get(name, 0) for name in gear)
            atk, defense, hp, cc, cd, eff, res, spd = map(int, row[1:9])
        if broken < 0 or sum(size.get(name, 0) for name in gear) > 6 or not gear:
            continue
        if (
            avoid.intersection(gear)
            or cc < innate
            or cd < 150
            or spd < base['speed']
            or (code == 'c2016' and defense < 2000)
        ):
            continue
        guaranteed = rec['crit_damage_only'] and not (code == 'c2129' and cc >= 100)
        wants_crit = rec['crit_need'] or (code == 'c1133' and cd >= 200)
        crit_ok = wants_crit and cd >= 180 and (guaranteed or cc >= 0.7 * cap)
        # 非双暴成品仍可作为高速/功能/肉盾玩法参考，但不发布暴击目标。
        if not crit_ok and '破灭' in gear:
            continue
        if guaranteed and '暴击' in gear:
            continue
        four = [name for name in gear if size.get(name) == 4]
        if four:
            main = four[0]
        elif len(gear) >= 3:
            main = '三套'
        else:
            main = gear[0]
        control = eff >= 100 and '命中' not in avoid
        resist = res >= 100
        focus = (
            '控攻'
            if control and crit_ok
            else '控'
            if control
            else '抗'
            if resist
            else '攻'
            if crit_ok
            else '辅'
        )
        name = {'速度': '速', '三套': '三套'}.get(main, main) + focus
        if focus == '攻' and main in ('速度', '三套', '攻击'):
            name = {'速度': '速', '三套': '三套', '攻击': '强'}[main] + focus
        elif focus == '攻':
            name = main
        if main == '抵抗' and focus == '抗':
            name = '抵抗'
        if main == '命中' and focus == '控':
            name = '命中'
        if code == 'c2129' and not guaranteed:
            name = main + '双暴'
        # 榜单只有整套面板。只发布本玩法的有效目标，不推测未公开的单件词条。
        # 暴击率按实际生效值记录（如未满暴的 90%），不把未满暴记录伪装成 100%。
        power = rec['style'] in ('attack', 'bulky_attack') or (
            wants_crit and rec['style'] not in ('defense', 'bruiser')
        )
        crit_rate = min(cc, cap) if crit_ok and not guaranteed else None
        stats = [
            atk if power else None,
            hp,
            defense,
            spd,
            crit_rate,
            min(cd, 350) if crit_ok else None,
            eff if control or '命中' in gear else None,
            res
            if resist or '抵抗' in gear or rec['style'] in ('support', 'tank', 'resist')
            else None,
        ]
        # 同玩法优先少溢出、少无效暴击，再按原榜名次；不跨记录拼最大值。
        priority = (
            max(0, cc - (cap if crit_ok and not guaranteed else innate))
            + 0.4 * max(0, cd - (350 if crit_ok else 150))
            + broken * 5,
            rank,
        )
        # 同一套装备组统计一次，展示时附带散件数量。
        set_counts = {}
        for set_name in gear:
            set_counts[set_name] = set_counts.get(set_name, 0) + 1
        parts = []
        for set_name in sorted(set_counts, key=lambda item: (-size[item], item)):
            count = set_counts[set_name]
            parts.append(set_name if count == 1 else f'{set_name}×{count}')
        if broken:
            parts.append('散件')
        if name not in selected or priority < selected[name][0]:
            selected[name] = (
                priority,
                {
                    'waste': round(priority[0], 2),
                    'rank': rank,
                    'source': source,
                    'name': name,
                    'sets': '＋'.join(parts),
                    'stats': stats,
                },
            )
    return [entry for _, entry in selected.values()]


def merge_builds(previous, incoming):
    # 同来源更新整批记录；来源之间不比较榜单名次，保留手工维护的「社区参考」条目。
    refreshed = {b['source'] for b in incoming}
    candidates = [
        b
        for b in previous
        if (b['rank'] or b['source'] == '社区参考') and b['source'] not in refreshed
    ] + incoming

    def quality(b):
        return (
            b.get('waste', 5 * ('散件' in b['sets'])),
            -sum(v is not None for v in b['stats']),
            b['source'],
            b['rank'],
        )

    chosen = {}
    panels = set()
    for build in sorted(candidates, key=quality):
        panel = tuple(build['stats'])
        if build['name'] in chosen or panel in panels:
            continue
        chosen[build['name']] = build
        panels.add(panel)
        if len(chosen) == 6:
            break
    return list(chosen.values())


def add_estimates(snapshot):
    from summarize_hero_recommendations import SET_CN

    with gzip.open(ROOT / 'assets/heroes.json.gz') as stream:
        db = json.load(stream)
    with gzip.open(ROOT / 'assets/hero-recommendations.json.gz') as stream:
        recommendations = json.load(stream)
    main_sets = {
        key: item['name'].removesuffix('套装')
        for key, item in db['itemSets'].items()
        if item['set_number'] == 4
    }
    for code, rows in snapshot['rankings'].items():
        real = [b for b in rows if b['rank'] or b['source'] == '社区参考']
        snapshot['rankings'][code] = real
        info = snapshot['community'].get(code)
        if not info or len(real) >= 6:
            continue
        # 仅补官方穿戴与英雄推荐都支持、且缺少合格榜单记录的主套装。
        covered = {b['sets'].split('＋')[0] for b in real}
        preferred = {SET_CN[key] for key in recommendations[code]['sets']}
        shares = snapshot['heroes'][code]['sets']
        missing = [
            (main_sets[key], info['stats'])
            for key in sorted(shares, key=shares.get, reverse=True)
            if main_sets.get(key) in preferred - covered
        ]
        for build in ranked_builds(
            db, recommendations, snapshot['heroes'], code, missing, '社区均值', SET_CN
        ):
            if any(b['name'] == build['name'] or b['stats'] == build['stats'] for b in real):
                continue
            del build['waste']
            real.append(build)
            break


def save(output, snapshot):
    snapshot['rankings'] = {
        code: builds[:6] for code, builds in sorted(snapshot['rankings'].items()) if builds
    }
    add_estimates(snapshot)
    pending = output.with_suffix('.json.tmp')
    pending.write_text(json.dumps(snapshot, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')
    pending.replace(output)


def refresh():
    output = ROOT / 'assets/hero-sources.json'
    old = json.loads(output.read_text(encoding='utf-8'))
    if '--trim-only' in sys.argv:
        # 只按现有数据重排裁剪，不联网，也不改动来源与日期。
        save(output, old)
        print(f'Trim-only: {len(old["rankings"])} rankings')
        return
    snapshot = old.copy()
    if not {'--community-only', '--fribbels-only', '--missing-only', '--enrich'} & set(sys.argv):
        snapshot.update(official_data())
    heroes = snapshot['heroes']
    with gzip.open(ROOT / 'assets/heroes.json.gz') as stream:
        db = json.load(stream)
    with gzip.open(ROOT / 'assets/hero-recommendations.json.gz') as stream:
        recommendations = json.load(stream)
    with gzip.open(ROOT / 'assets/hero-supplement.json.gz') as stream:
        names = {v['code']: name for name, v in json.load(stream).items()}
    for code, info in db['characters'].items():
        names.setdefault(code, info.get('names', {}).get('eng') or info['name'])
    from summarize_hero_recommendations import SET_CN

    rankings = old.get('rankings', {})
    rankings = {
        c: [b for b in rows if b['rank'] or b['source'] == '社区参考']
        for c, rows in rankings.items()
    }
    codes = set(db['characters'])
    if '--missing-only' in sys.argv:
        codes -= rankings.keys()
    if '--fribbels-only' not in sys.argv:
        targets = codes
        if '--enrich' in sys.argv:
            targets = {
                c for c in codes if not any(b['source'] == 'Epic7DB' for b in rankings.get(c, []))
            }
        fetched = community(heroes, only=targets) if targets else {}
        for code, info in fetched.items():
            builds = ranked_builds(
                db, recommendations, heroes, code, info.pop('builds'), 'Epic7DB', SET_CN
            )
            if builds:
                rankings[code] = merge_builds(rankings.get(code, []), builds)
        snapshot.setdefault('community', {}).update(fetched)
        if fetched and targets == set(db['characters']):
            snapshot['community_date'] = date.today().isoformat()
    if '--community-only' not in sys.argv or '--fribbels' in sys.argv:
        for code in sorted(codes, key=lambda c: (c in rankings, len(rankings.get(c, [])), c)):
            try:
                rows = fribbels_top(names[code], code, db['artifactCatalogIds'])
            except (OSError, http.client.HTTPException, ValueError) as exc:
                print(f'Fribbels {code}: {exc}', file=sys.stderr)
                if getattr(exc, 'code', None) in (403, 429):
                    break
                continue
            builds = ranked_builds(db, recommendations, heroes, code, rows, 'Fribbels', SET_CN)
            if builds:
                rankings[code] = merge_builds(rankings.get(code, []), builds)
            time.sleep(0.35)
    snapshot['rankings'] = dict(sorted(rankings.items()))
    save(output, snapshot)
    print(
        f'STOVE: {len(heroes)} labels, {sum(bool(x["sets"]) for x in heroes.values())} rankings',
        f'Epic7DB: {len(snapshot["community"])} averages',
    )


if __name__ == '__main__':
    refresh()
