import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


class GearMcp(unittest.TestCase):
    def test_shared_roster(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            exe = Path(
                os.environ.get('E7_LOOM_EXE')
                or os.environ.get('E7_SHOP_BOT_EXE')
                or str(Path(__file__).resolve().parents[1] / 'target/release/E7-Loom.exe')
            )
            env = dict(
                os.environ,
                E7_LOOM_PROFILE=str(root / 'profile.json'),
                E7_SHOP_BOT_PROFILE=str(root / 'profile.json'),
            )
            with subprocess.Popen(
                [str(exe), 'gear', 'mcp'],
                env=env,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                encoding='utf-8',
            ) as server:

                def request(method, params):
                    message = {'jsonrpc': '2.0', 'method': method, 'params': params, 'id': 1}
                    server.stdin.write(json.dumps(message) + '\n')
                    server.stdin.flush()
                    return json.loads(server.stdout.readline())['result']

                def call(name, error=False, **arguments):
                    response = request('tools/call', {'name': name, 'arguments': arguments})
                    text = response['content'][0]['text']
                    self.assertEqual(response['isError'], error, text)
                    return text if error else json.loads(text)

                request('initialize', {'protocolVersion': '2025-11-25'})
                self.assertEqual(len(request('tools/list', {})['tools']), 5)
                call('gear_solve', error=True, hero='c1002')
                gear = root / 'gear.txt'
                slots = ['Weapon', 'Helmet', 'Armor', 'Necklace', 'Ring', 'Boots']
                items = [
                    {
                        'gear': slot,
                        'set': 'HealthSet',
                        'level': 85,
                        'enhance': 15,
                        'main': {'type': 'HealthPercent', 'value': 10},
                        'substats': [{'type': 'Speed', 'value': speed}],
                    }
                    for speed in [5, 12]
                    for slot in slots
                ]
                heroes = [{'code': code} for code in ['c1001', 'c1002']]
                heroes[1].update(
                    artifact='efk01', artifactLevel=0, exclusiveEquipment='exc100201', eeNumber='8'
                )
                gear.write_text(json.dumps({'items': items, 'heroes': heroes}), encoding='utf-8')
                share = {'path': str(gear), 'key': hashlib.sha256(gear.read_bytes()).hexdigest()}
                (root / 'gear-share.json').write_text(json.dumps(share), encoding='utf-8')
                self.assertTrue(call('gear_hero', query='c1002')['shared'])
                self.assertEqual(call('gear_context', section='equipment', limit=5)['next'], 5)
                self.assertEqual(call('gear_context', section='owned')['total'], 2)
                hero = call('gear_hero', query='c1002')['heroes'][0]
                self.assertEqual(hero['exclusive']['max'], 16)
                self.assertEqual(hero['accessories']['exclusive_value'], 8)
                call('gear_solve', error=True, hero='c1002', goal={'accessories': {'level': 31}})
                call(
                    'gear_solve', error=True, hero='c1002', goal={'min_level': 86, 'max_level': 85}
                )
                call('gear_solve', error=True, hero='c1002', goal={'max_level': 84})
                self.assertTrue(
                    call('gear_solve', hero='c1002', goal={'min_level': 85, 'max_level': 85})[
                        'plans'
                    ]
                )
                base = call('gear_solve', hero='c1002', goal={'strict': True})['plans'][0]['stats']
                self.assertEqual(len(base), 9)
                self.assertEqual(base[8], 3)
                plans = call(
                    'gear_solve',
                    hero='c1002',
                    goal={'strict': True, 'accessories': {'level': 30, 'exclusive_value': 16}},
                )['plans']
                self.assertEqual(
                    [plans[0]['stats'][index] - base[index] for index in (0, 1, 6)], [108, 912, 8]
                )
                self.assertEqual(len(plans), 30)
                call('gear_solve', error=True, hero='c1002', goal={'min_enhance': 18})
                # 畸形请求应返回 JSON-RPC -32600 而非静默挂起。
                server.stdin.write(json.dumps({'jsonrpc': '2.0', 'id': 99}) + '\n')
                server.stdin.flush()
                bad_req = json.loads(server.stdout.readline())
                self.assertEqual(bad_req['id'], 99)
                self.assertEqual(bad_req['error']['code'], -32600)
                call('gear_recommend', token=plans[-1]['token'], note='测试推荐')
                # 闭锁高速度的六件后，旧推荐过期，单人求解仅余一套，批量仍可分配两套。
                vault = root / 'gear-vault'
                vault.mkdir(exist_ok=True)
                locked = {
                    'hero': 'c1001',
                    'pieces': [f'#{i}' for i in range(7, 13)],
                    'goal': None,
                    'borrow_locked': True,
                }
                (vault / f'{share["key"]}.plans').write_text(json.dumps({'plans': [locked]}))
                call('gear_recommend', error=True, token=plans[-1]['token'], note='闭锁后复核')
                self.assertEqual(len(call('gear_solve', hero='c1002')['plans']), 1)
                self.assertGreater(len(call('gear_solve', hero='c1001')['plans']), 1)
                result = call('gear_roster', priority=['c1002'])
                self.assertEqual([entry['id'] for entry in result['assigned']], ['c1002', 'c1001'])
                total = call('gear_context', section='catalog')['total']
                report = call('gear_roster', scope='catalog', priority=['c1002'])
                self.assertTrue(report['simulation'])
                self.assertEqual(len(report['assigned']) + len(report['skipped']), total)
                self.assertEqual(report['assigned'][0]['id'], 'c1002')
                self.assertFalse((root / 'gear-loadouts').exists())
                gear.write_text('{}', encoding='utf-8')
                call('gear_recommend', error=True, token=plans[2]['token'], note='过期')
                server.stdin.close()
                self.assertEqual(server.wait(timeout=10), 0)


if __name__ == '__main__':
    unittest.main()
