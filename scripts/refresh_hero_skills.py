"""下载百里公开英雄图鉴中用于技能展示和配装判断的字段。"""

import gzip
import http.client
import json
import re
import threading
import time
import zipfile
from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
HOST = 'e7bot.top'
PATH = '/api/catalog/v1/heroes/'
CLIENT = threading.local()


def plain(lines):
    return '\n'.join(''.join(part['text'] for part in line) for line in lines).strip()


# 缺少 iconUrl 的状态使用客户端原图，叠层状态展示第一层。
# c2187_r 是职业效果说明，不是单独的状态。
CLIENT_EFFECTS = {
    '158': 'stic_pen_up',
    '159': 'stic_pen_up2',
    '160': 'stic_rush2',
    '1446': 'stic_passion_keep_1',
    '1447': 'stic_debt_keep',
}


def skill_record(skill):
    burn = skill.get('soulBurn')
    burn_desc = (
        re.sub(r'持续回合数\n(增加\d+回合)', r'持续回合数\1', plain(burn['description']))
        if burn
        else ''
    )
    return {
        'name': skill['name'],
        'exclusive': {
            str(entry['index']): plain(entry['description'])
            for entry in skill.get('exclusiveEffects', [])
            if entry['slot'] == skill['slot']
        },
        'description': plain(skill['description']),
        'cooldown': plain(skill['cooldown']),
        'souls': skill['soulGain'],
        'point_type': skill['pointType'],
        'point_cost': skill['pointRequire'],
        'point_gain': skill['pointGain'],
        'burn': f'消耗{burn["cost"]}点灵魂 · {burn_desc}' if burn else '',
        'effects': [
            {
                'name': effect['name'],
                'kind': effect['type'],
                'description': plain(effect['description']),
                'icon': CLIENT_EFFECTS.get(str(effect['id']))
                or (Path(effect['iconUrl']).stem if effect.get('iconUrl') else ''),
            }
            for effect in skill['effects']
        ],
        'enhancements': [
            f'+{entry["level"]}  {plain(entry["description"])}' for entry in skill['enhancements']
        ],
        'multipliers': [
            {
                'title': group['label'],
                'rows': [f'{item["label"]}：{item["value"]}' for item in group['items']],
            }
            for group in skill['multipliers']
            if group['items']
        ],
    }


def fetch(code):
    if not re.fullmatch(r'c[0-9]+', code):
        raise ValueError(code)
    for attempt in range(3):
        if not hasattr(CLIENT, 'http'):
            CLIENT.http = http.client.HTTPSConnection(HOST, timeout=10)
        try:
            CLIENT.http.request('GET', PATH + code)
            response = CLIENT.http.getresponse()
            body = response.read(1024 * 1024 + 1)
            if len(body) > 1024 * 1024:
                CLIENT.http.close()
                raise ValueError(f'{code}: 响应体积超过 1 MiB 上限')
            if response.status == 429 or response.status >= 500:
                raise OSError(f'{code}: HTTP {response.status}')
            if response.status != 200:
                raise ValueError(f'{code}: HTTP {response.status}')
            data = json.loads(body)['data']
            skills = sorted(data['skills'], key=lambda skill: skill['slot'])
            if data['id'] != code or [skill['slot'] for skill in skills] != [1, 2, 3]:
                raise ValueError(f'{code}: 英雄编号或技能槽不匹配')
            return skills
        except (OSError, http.client.HTTPException):
            CLIENT.http.close()
            if attempt == 2:
                raise
            time.sleep(2 ** (attempt + 1))


def fetch_icon(client, path):
    if not re.fullmatch(r'/api/assets/file/e7/data/(skill|buff)/[a-zA-Z0-9_]+\.webp', path):
        raise ValueError(f'图标路径无效 {path!r}')
    for attempt in range(3):
        try:
            client.request('GET', path)
            response = client.getresponse()
            data = response.read(256 * 1024 + 1)
            if len(data) > 256 * 1024:
                client.close()
                raise ValueError(f'{path}: 图标超过 256 KiB 上限')
            if (
                response.status != 200
                or data[:4] != b'RIFF'
                or data[8:12] != b'WEBP'
                or int.from_bytes(data[4:8], 'little') + 8 != len(data)
            ):
                raise ValueError(f'{path}: 无效图标，HTTP {response.status}')
            return data
        except (OSError, http.client.HTTPException):
            client.close()
            if attempt == 2:
                raise
            time.sleep(2 ** (attempt + 1))


def complete_skill_icons(records):
    output = ROOT / 'assets/ui/skill-art.zip'
    existing = set()
    if output.exists():
        with zipfile.ZipFile(output) as archive:
            existing = set(archive.namelist())
    missing = {
        f'skill/{code}/{slot}': code
        for code in records
        for slot in range(1, 4)
        if f'skill/{code}/{slot}' not in existing
    }
    if not missing:
        return
    pending = output.with_suffix('.zip.tmp')
    client = http.client.HTTPSConnection(HOST, timeout=10)
    try:
        mode = 'a' if output.exists() else 'w'
        if output.exists():
            pending.write_bytes(output.read_bytes())
        with zipfile.ZipFile(pending, mode) as archive:
            for code in sorted(set(missing.values())):
                for skill in fetch(code):
                    key = f'skill/{code}/{skill["slot"]}'
                    if key in missing:
                        image = fetch_icon(client, skill['iconUrl'])
                        archive.writestr(zipfile.ZipInfo(key), image)
        pending.replace(output)
    finally:
        client.close()
        pending.unlink(missing_ok=True)


def effect_icons(records):
    source = ROOT / 'local-resources/icons/data/buff'
    names = sorted(
        {
            effect['icon']
            for skills in records.values()
            for skill in skills
            for effect in skill['effects']
            if effect['icon']
        }
        | {'stic_demonpower_keep'}
    )
    output = ROOT / 'assets/ui/effect-art.zip'
    pending = output.with_suffix('.zip.tmp')
    previous = {}
    if output.exists():
        with zipfile.ZipFile(output) as archive:
            previous = {key: archive.read(key) for key in archive.namelist()}
    client = http.client.HTTPSConnection(HOST, timeout=10)
    try:
        with zipfile.ZipFile(pending, 'w') as archive:
            for name in names:
                if not re.fullmatch(r'[a-zA-Z0-9_]+', name):
                    raise ValueError(f'图标名无效 {name!r}')
                image = source / f'{name}.png'
                key = f'effect/{name}'
                data = image.read_bytes() if image.is_file() else previous.get(key)
                if not data:
                    data = fetch_icon(client, f'/api/assets/file/e7/data/buff/{name}.webp')
                archive.writestr(zipfile.ZipInfo(key), data)
        pending.replace(output)
    finally:
        client.close()
        pending.unlink(missing_ok=True)


def write_guide(output, records, updated):
    for skills in records.values():
        passive = skills[1]['description']
        no_crush = '攻击时' in passive and '不会触发暴击、强击' in passive
        for skill in skills:
            description = skill['description']
            skill['multi_target'] = '目标在内的2' in description.partition('。')[0]
            skill['no_crush'] = no_crush or '不会触发暴击、强击' in description
    snapshot = {'date': updated, 'heroes': records}
    pending = output.with_suffix('.gz.tmp')
    payload = json.dumps(snapshot, ensure_ascii=False, separators=(',', ':')).encode()
    pending.write_bytes(gzip.compress(payload, mtime=0))
    pending.replace(output)


def main():
    with gzip.open(ROOT / 'assets/heroes.json.gz') as source:
        codes = sorted(json.load(source)['characters'])
    output = ROOT / 'assets/hero-skills.json.gz'
    progress = output.with_suffix('.progress')
    records = json.loads(progress.read_text('utf-8')) if progress.is_file() else {}
    with ThreadPoolExecutor(max_workers=3) as workers:
        jobs = {workers.submit(fetch, code): code for code in codes if code not in records}
        for job in as_completed(jobs):
            code = jobs[job]
            try:
                records[code] = [skill_record(skill) for skill in job.result()]
            except (ValueError, KeyError, TypeError, OSError, http.client.HTTPException) as error:
                print(code, error, flush=True)
                continue
            if len(records) % 50 == 0:
                progress.write_text(json.dumps(records, ensure_ascii=False), 'utf-8')
                print(f'{len(records)}/{len(codes)}', flush=True)
    if not all(code in records for code in codes):
        progress.write_text(json.dumps(records, ensure_ascii=False), 'utf-8')
        raise SystemExit('资料不完整，保留断点，重新运行以重试。')
    records = {code: records[code] for code in codes}
    progress.write_text(json.dumps(records, ensure_ascii=False), 'utf-8')
    complete_skill_icons(records)
    effect_icons(records)
    write_guide(output, records, date.today().isoformat())
    progress.unlink(missing_ok=True)
    print(f'{output} · {len(records)} 位英雄')


if __name__ == '__main__':
    main()
