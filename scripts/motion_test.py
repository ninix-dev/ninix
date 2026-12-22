"""在 Windows 客户端采集动效中间帧，检查过渡结束后画面是否稳定。"""
import argparse
import ctypes as c
from pathlib import Path
import storage_fixture as storage
from tempfile import mkdtemp
import time
from types import SimpleNamespace

from PIL import ImageChops, ImageStat
from window_test import toolbar, capture, run, user, w


def cpu_seconds(proc):
    values = [c.c_uint64() for _ in range(4)]
    if not c.windll.kernel32.GetProcessTimes(w.HANDLE(int(proc._handle)), *(c.byref(v) for v in values)):
        raise c.WinError()
    return (values[2].value + values[3].value) / 1e7


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--frames', action='store_true', help='保存每次过渡的中间帧和最终画面')
    args = parser.parse_args()
    root = Path('target').resolve()
    root.mkdir(exist_ok=True)
    profile = Path(mkdtemp(prefix='motion-qa-', dir=root))
    # 两款游戏的内置插画不同，离线即可检查背景渐变，且不受视频时钟干扰。
    storage.seed(profile, dict(games=[
        dict(name=name, path=str(profile / str(i) / 'missing.exe'))
        for i, name in enumerate(('原神', '崩坏：星穹铁道'))
    ]))
    (storage.data(profile) / 'settings.json').write_text('{"offline":true}', encoding='utf-8')
    shots = profile / 'screens'
    print('Profile', profile, flush=True)
    animation = w.BOOL()
    assert user.SystemParametersInfoW(0x1042, 0, c.byref(animation), 0)
    print('Windows animation setting', bool(animation.value))

    def exercise(proc, hwnd):
        def sample(name, x, y, box, hover=False):
            pos = (y << 16) | x
            if not hover:
                user.PostMessageW(hwnd, 0x200, 0, pos)
                time.sleep(.12)
                user.PostMessageW(hwnd, 0x201, 1, pos)
                time.sleep(.06)
            frames = []
            start = time.perf_counter()
            user.PostMessageW(hwnd, 0x200 if hover else 0x202, 0, pos)
            while time.perf_counter() - start < .42:
                frame = capture(hwnd)
                ms = round((time.perf_counter() - start) * 1000)
                frames.append((ms, frame if args.frames else frame.crop(box)))
                time.sleep(.008)
            time.sleep(.33)
            settled = capture(hwnd)
            time.sleep(.25)
            final = settled.crop(box)
            assert not ImageChops.difference(final, capture(hwnd).crop(box)).getbbox(), name + ' kept changing'
            seen = set()
            changes = []
            for ms, frame in frames:
                region = frame.crop(box) if args.frames else frame
                delta = ImageChops.difference(region, final)
                level = round(max(ImageStat.Stat(delta).mean), 3)
                if level in seen:
                    continue
                seen.add(level)
                changes.append((ms, level))
                if args.frames:
                    frame.save(shots / f'{name}-{ms:03d}.png')
            if args.frames:
                settled.save(shots / f'{name}-end.png')
            print(name, 'distinct samples', len(seen), changes if args.frames else '', flush=True)
            if animation.value:
                assert len(seen) >= 3 and max(seen) > .2, 'Missing intermediate frames on ' + name
            else:
                assert len(seen) <= 2, 'Unexpected animation under reduced motion'

        sample('launch', 1110, 658, (1070, 644, 1196, 674), hover=True)
        sample('background', *toolbar(hwnd, 'home-game2', games=2), (320, 160, 945, 490))
        assert storage.read(profile, records=False)['selected'] == 1
        sample('rail-open', *toolbar(hwnd, 'album'), (16, 65, 190, 480), hover=True)
        sample('rail-close', 555, 300, (16, 65, 190, 480), hover=True)
        sample('page', *toolbar(hwnd, 'album'), (120, 110, 1190, 560))
        sample('settings', *toolbar(hwnd, 'settings'), (108, 159, 1244, 309))
        sample('hover', 245, 274, (108, 239, 383, 309), hover=True)
        # 主题卡片的预览色固定，取顶栏标志的颜色来检测主题切换时的渐变。
        sample('theme', 245, 274, (9, 16, 31, 38))
        sample('other', 532, 194, (9, 16, 31, 38))
        sample('login-options', *toolbar(hwnd, 'profile'), (184, 374, 364, 457))
        sample('prompt', *toolbar(hwnd, 'cookie-login'), (394, 236, 886, 480))
        user.PostMessageW(hwnd, 0x100, 27, 0)
        user.PostMessageW(hwnd, 0x101, 27, 0)
        time.sleep(.7)
        before = capture(hwnd)
        start = cpu_seconds(proc)
        time.sleep(3.)
        print('Idle CPU in 3 wall seconds', round(cpu_seconds(proc) - start, 4), 's')
        assert not ImageChops.difference(before, capture(hwnd)).getbbox(), 'Idle image changed'
        print('Motion checks passed')

    run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                        client=(1280, 720), delay=1.25, steps=[exercise], open=[]))


if __name__ == '__main__':
    main()
