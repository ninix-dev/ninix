"""离线测量同一份原神官方媒体在 Release 主进程中的开销。"""
import argparse
import ctypes as c
import json
from pathlib import Path
import storage_fixture as storage
import shutil
from statistics import median
from tempfile import TemporaryDirectory
import time
from types import SimpleNamespace

from PIL import ImageChops, ImageStat
from motion_test import cpu_seconds
from window_test import toolbar, capture, click, run, user, w


class Memory(c.Structure):
    # PROCESS_MEMORY_COUNTERS_EX2。在 Windows 11 上直接读取进程私有工作集。
    _fields_ = [('size', w.DWORD), ('faults', w.DWORD)] + [
        (k, c.c_size_t) for k in ('peak', 'rss', 'peak_paged', 'paged', 'peak_np', 'np',
                                  'pagefile', 'peak_file', 'commit', 'private_ws', 'shared')
    ]


def measure(proc, hwnd, name):
    mem = Memory()
    mem.size = c.sizeof(mem)
    handle = w.HANDLE(int(proc._handle))
    samples = []
    committed = []
    delays = []
    start = time.perf_counter()
    cpu = cpu_seconds(proc)
    for _ in range(100):
        if not c.windll.psapi.GetProcessMemoryInfo(handle, c.byref(mem), mem.size):
            raise OSError('GetProcessMemoryInfo failed')
        if not mem.private_ws:
            raise OSError('PrivateWorkingSetSize unavailable')
        samples.append(mem.private_ws / 2**20)
        committed.append(mem.commit / 2**20)
        # WM_NULL 测量窗口线程处理消息的等待时间，不包含屏幕刷新时间。
        before = time.perf_counter_ns()
        if not user.SendMessageTimeoutW(hwnd, 0, 0, 0, 2, 1000, None):
            raise RuntimeError('Window unresponsive')
        delays.append((time.perf_counter_ns() - before) / 1e6)
        time.sleep(.02)
    cores = (cpu_seconds(proc) - cpu) / (time.perf_counter() - start)
    result = median(samples), median(committed), cores, sorted(delays)[94]
    print(f'{name:12} private WS {result[0]:.1f} MiB, private commit {result[1]:.1f} MiB, '
          f'CPU {cores:.3f} cores, WM_NULL p95 {result[3]:.2f} ms', flush=True)
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--feed', type=Path, required=True, help='media_test.py 生成的 feed 目录')
    parser.add_argument('--repeat', type=int, default=3)
    parser.add_argument('--max-private-mib', type=float, help='可选的本机视频首页内存上限')
    args = parser.parse_args()
    if args.repeat < 1 or not (args.feed / 'genshin.json').is_file():
        parser.error('需要原神官方视频缓存且重复次数至少为 1')
    results = {}

    with TemporaryDirectory(prefix='perf-', dir='target') as tmp:
        profile = Path(tmp).resolve()
        shutil.copytree(args.feed, profile / 'cache/official-feed')
        games = [dict(name=name, path=str(profile / f'game-{i}.exe'), seconds=0, last_played=None)
                 for i, name in enumerate(['原神', '崩坏：星穹铁道', '绝区零'])]
        storage.seed(profile, dict(games=games, selected=0, accounts=[], wallpaper=None))

        def exercise(proc, hwnd):
            def record(name):
                results.setdefault(name, []).append(measure(proc, hwnd, name))

            region = (540, 130, 1040, 530)
            before = capture(hwnd).crop(region)
            record(mode)
            diff = ImageChops.difference(before, capture(hwnd).crop(region))
            if mode == 'Picture':
                assert not diff.getbbox(), 'Picture mode changed'
                return
            assert max(ImageStat.Stat(diff).mean) > .2, 'No video playback detected'
            click(hwnd, *toolbar(hwnd, 'album'))
            time.sleep(.6)
            record('Album')
            user.ShowWindow(hwnd, 6)
            time.sleep(1.5)
            assert user.IsIconic(hwnd), 'Window did not minimize'
            record('Minimized')

        for _ in range(args.repeat):
            for mode in ('Picture', 'Video'):
                prefs = dict(offline=True, modes={games[0]['path']: mode})
                (storage.data(profile) / 'settings.json').write_text(json.dumps(prefs), encoding='utf8')
                run(SimpleNamespace(exe=args.exe, profile=profile, output=profile, reference=None,
                                    size=None, delay=2, open=[], steps=[exercise]))

    for name, rows in results.items():
        mib, commit, cores, delay = map(median, zip(*rows))
        print(f'Median {name:12} private WS {mib:.1f} MiB, private commit {commit:.1f} MiB, '
              f'CPU {cores:.3f} cores, WM_NULL p95 {delay:.2f} ms')
    if args.max_private_mib is not None:
        assert median(row[0] for row in results['Video']) <= args.max_private_mib


if __name__ == '__main__':
    main()
