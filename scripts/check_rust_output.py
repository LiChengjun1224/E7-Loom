"""离线比较两版 EXE 的稳定输出，不改动配置或设备。"""

from pathlib import Path
import difflib
import hashlib
import json
import os
import tempfile
import re
import statistics
import subprocess
import sys
from time import perf_counter_ns

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = sorted((ROOT / 'tests/fixtures/shop').glob('*.png'))
TIMINGS = re.compile(
    rb'("(?:elapsed_ms|price_read_ms|icon_ms|price_ms|total_ms|digit_template_load|'
    rb'icon_template_load|engine_scan|observe|template_scan)": )\d+(?:\.\d+)?(?:[eE][+-]?\d+)?(?=,?\r?\n)'
)


def run(exe, args, work=ROOT):
    start = perf_counter_ns()
    with subprocess.Popen(
        [exe, *args],
        cwd=work,
        env=dict(
            os.environ,
            E7_LOOM_PROFILE=str(work / 'profile.json'),
            E7_SHOP_BOT_PROFILE=str(work / 'profile.json'),
        ),
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    ) as proc:
        try:
            stdout, stderr = proc.communicate(timeout=30)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.communicate()
            raise
    elapsed = (perf_counter_ns() - start) / 1e6
    if proc.returncode or not stdout:
        raise RuntimeError((exe, args, proc.returncode, stderr))
    return stdout, stderr, elapsed


def samples(exe):
    if not FIXTURES:
        raise RuntimeError('没有截图夹具')
    cases = [
        ('version',),
        ('--help',),
        ('run', '--fake', '--max-refreshes', '2', '--json'),
        ('run', '--fake', '--max-refreshes', '2'),
        ('replay', 'tests/fixtures/shop', '--max-ticks', '6', '--json'),
    ]
    cases += [
        (cmd, path.relative_to(ROOT).as_posix())
        for path in FIXTURES
        for cmd in ('diagnose', 'scan', 'price', 'verify')
    ]
    with tempfile.TemporaryDirectory() as directory:
        for args in cases:
            call = args
            if args[0] == 'replay':
                call = (args[0], str(ROOT / args[1]), *args[2:])
            work = Path(directory) if args[0] in ('run', 'replay') else ROOT
            out, err, _ = run(exe, call, work)
            yield args, out, err


def stable(args, data):
    if args[0] in ('scan', 'price', 'verify'):
        return TIMINGS.sub(rb'\g<1>0', data)
    return data


def fingerprints(exe):
    return {
        ' '.join(args): hashlib.sha256(stable(args, out) + b'\0' + err).hexdigest()
        for args, out, err in samples(exe)
    }


def compare(old, new):
    exact = filtered = errors = 0
    for (args, a, err_a), (other, b, err_b) in zip(samples(old), samples(new), strict=True):
        assert args == other
        if a == b and err_a == err_b:
            exact += 1
            continue
        if args[0] in ('scan', 'price', 'verify'):
            a, b = stable(args, a), stable(args, b)
            if a == b and err_a == err_b:
                filtered += 1
                continue
        errors += 1
        print('差异', args, err_a, err_b)
        for line in difflib.diff_bytes(difflib.unified_diff, a.splitlines(), b.splitlines(), n=1):
            print(line.decode('utf8', 'replace'))
    print(f'原始字节相同 {exact}，仅耗时数值不同 {filtered}，其他差异 {errors}')
    if errors:
        raise SystemExit(1)


def bench(exe):
    print(exe.name, exe.stat().st_size, '字节')
    # 首字节和退出是不同的事件，不能将两者混为 GUI 就绪时间。
    first_bytes = []
    for _ in range(31):
        start = perf_counter_ns()
        with subprocess.Popen(
            [exe, 'version'],
            cwd=ROOT,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        ) as proc:
            first = proc.stdout.read(1)
            first_bytes.append((perf_counter_ns() - start) / 1e6)
            proc.communicate(timeout=10)
            if not first or proc.returncode:
                raise RuntimeError('启动测量失败')
    print(
        f'version 新进程至首字节 ms，首轮 {first_bytes[0]:.2f}，p50 {statistics.median(first_bytes):.2f}，p95 {sorted(first_bytes)[29]:.2f}'
    )
    for args, rounds in [
        (('version',), 31),
        (('scan', 'tests/fixtures/shop/shop_with_mystic.png'), 11),
        (('scan', 'tests/fixtures/shop/shop_empty.png'), 11),
    ]:
        samples = [run(exe, args)[2] for _ in range(rounds)]
        print(
            *args,
            f'新进程至退出 ms，首轮 {samples[0]:.2f}，p50 {statistics.median(samples):.2f}，p95 {sorted(samples)[rounds * 95 // 100]:.2f}',
        )


if __name__ == '__main__':
    if len(sys.argv) == 2:
        reference = json.loads((ROOT / 'tests/fixtures/cli-output.json').read_text('utf8'))
        current = fingerprints(Path(sys.argv[1]).resolve(strict=True))
        if reference != current:
            raise SystemExit(
                '输出有差异：'
                + ', '.join(
                    key
                    for key in reference.keys() | current.keys()
                    if reference.get(key) != current.get(key)
                )
            )
        print(f'已核对 {len(reference)} 组稳定字节指纹')
        raise SystemExit(0)
    if len(sys.argv) != 3:
        raise SystemExit('用法 python -I scripts/check_rust_output.py <原版EXE> <候选EXE>')
    original, candidate = (Path(path).resolve(strict=True) for path in sys.argv[1:])
    if original.samefile(candidate):
        raise SystemExit('需要两份独立的程序')
    compare(original, candidate)
    for binary in (original, candidate):
        bench(binary)
