"""用合成视频的亮度追踪播放进度，检查切页时视频是否暂停或重播。"""
import argparse
import json
import subprocess
import time
from pathlib import Path
import storage_fixture as storage
from tempfile import mkdtemp
from types import SimpleNamespace

from PIL import ImageStat
from motion_test import cpu_seconds
from window_test import toolbar, capture, click, run, user


def video_profile(ffmpeg):
    root = Path('target').resolve()
    root.mkdir(exist_ok=True)
    profile = Path(mkdtemp(prefix='continuity-qa-', dir=root))
    print('Profile', profile, flush=True)
    video = profile / 'clock.mp4'
    # 左半幅的亮度值每秒增加 8，用来推算播放时间。右半幅保持高亮，用分界线检验模糊效果。
    pattern = "nullsrc=s=320x180:r=30:d=22,geq=lum='if(lt(X,W/2),25+8*T,214)':cb=128:cr=128"
    subprocess.run([ffmpeg, '-v', 'error', '-nostdin', '-f', 'lavfi', '-i', pattern,
                    '-c:v', 'libx264', '-preset', 'ultrafast', '-crf', '6', '-pix_fmt', 'yuv420p', video], check=True)
    game = dict(name='原神', path=str(profile / 'missing.exe'), cover=str(video), seconds=0, last_played=None)
    storage.seed(profile, dict(games=[game], selected=0, accounts=[], wallpaper=None))
    (storage.data(profile) / 'settings.json').write_text('{"offline":true}', encoding='utf-8')
    return profile


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--ffmpeg', default='ffmpeg')
    args = parser.parse_args()
    profile = video_profile(args.ffmpeg)

    def exercise(proc, hwnd):
        def sample(name, home=False):
            image = capture(hwnd)
            assert image.size == (1184, 668)
            level, left, right = (image.getpixel((x, 59))[1] for x in (380, 583, 603))
            print(name, level, 'edge', left, right, flush=True)
            if home:
                assert abs(left - level) < 4 and right > 215, 'Expected a sharp picture'
            else:
                assert level < left <= right < 119 and right - left < 36, 'Expected a blurred edge on ' + name
                assert abs(image.getpixel((380, 54))[1] - level) <= 3, 'Texture bleed on ' + name
            # 压缩和模糊后的单个像素会停留在同一灰阶，使用未被控件覆盖的过渡带均值。
            if home:
                return level
            return ImageStat.Stat(image.crop((380, 55, 604, 67))).mean[1]

        first = sample('home', True)
        start, cpu = time.perf_counter(), cpu_seconds(proc)
        previous = 0
        routes = ['album', 'gacha', 'battle', 'ledger', 'odes', 'library', 'tools', 'background', 'settings']
        menu = dict(library=84, tools=122, background=160)
        for name in routes:
            if name in menu:
                click(hwnd, *toolbar(hwnd, 'menu'))
                time.sleep(.18)
                click(hwnd, 114, menu[name])
            else:
                click(hwnd, *toolbar(hwnd, name))
            # 移出导航，避免侧栏展开时遮挡视频采样带。
            user.PostMessageW(hwnd, 0x200, 0, (346 << 16) | 648)
            time.sleep(.32)
            before = sample(name)
            time.sleep(.62)
            after = sample(name)
            assert before >= previous and after > before, 'Playback froze or restarted on ' + name
            previous = after
        click(hwnd, *toolbar(hwnd, 'home'))
        time.sleep(.35)
        last = sample('home again', True)
        elapsed = time.perf_counter() - start
        progress = (last - first) * 219 / (255 * 8)
        print(f'Elapsed {elapsed:.2f}s, decoded {progress:.2f}s, CPU {cpu_seconds(proc) - cpu:.2f}s')
        assert abs(elapsed - progress) < .85, 'Lost the video clock across pages'
        print('Live blur and timeline checks passed')

    run(SimpleNamespace(exe=args.exe, profile=profile, output=profile / 'screens', reference=None,
                        size=None, delay=1.3, open=[], steps=[exercise]))


if __name__ == '__main__':
    main()
