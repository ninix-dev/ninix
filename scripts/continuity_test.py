"""用合成视频的亮度追踪播放进度，检查切页时视频是否暂停或重播。"""
import argparse
import json
import subprocess
import time
from pathlib import Path
from tempfile import mkdtemp
from types import SimpleNamespace

from motion_test import cpu_seconds
from window_test import capture, click, run


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--ffmpeg', default='ffmpeg')
    args = parser.parse_args()
    root = Path('target').resolve()
    root.mkdir(exist_ok=True)
    profile = Path(mkdtemp(prefix='continuity-qa-', dir=root))
    print('Profile', profile, flush=True)
    video = profile / 'clock.mp4'
    # 左半幅的亮度值每秒增加 8，用来推算播放时间。右半幅保持高亮，用分界线检验模糊效果。
    pattern = "nullsrc=s=320x180:r=30:d=22,geq=lum='if(lt(X,W/2),25+8*T,214)':cb=128:cr=128"
    subprocess.run([args.ffmpeg, '-v', 'error', '-nostdin', '-f', 'lavfi', '-i', pattern,
                    '-c:v', 'libx264', '-preset', 'ultrafast', '-crf', '6', '-pix_fmt', 'yuv420p', video], check=True)
    game = dict(name='原神', path=str(profile / 'missing.exe'), cover=str(video), seconds=0, last_played=None)
    (profile / 'library.json').write_text(json.dumps(dict(games=[game], selected=0, accounts=[], wallpaper=None)), encoding='utf-8')
    (profile / 'appearance.json').write_text('{"offline":true}', encoding='utf-8')

    def exercise(proc, hwnd):
        def sample(name, home=False):
            image = capture(hwnd)
            assert image.size == (1184, 668)
            level, left, right = (image.getpixel((x, 26))[1] for x in (380, 583, 603))
            print(name, level, 'edge', left, right, flush=True)
            if home:
                assert abs(left - level) < 4 and right > 215, 'Expected a sharp picture'
            else:
                assert level < left <= right < 119 and right - left < 36, 'Expected a blurred edge on ' + name
                assert abs(image.getpixel((380, 0))[1] - level) <= 3, 'Texture bleed on ' + name
            return level

        first = sample('home', True)
        start, cpu = time.perf_counter(), cpu_seconds(proc)
        previous = 0
        routes = [('album',127), ('gacha',171), ('battle',215), ('ledger',259), ('odes',303),
                  ('library',33), ('tools',71), ('background',109), ('settings',645)]
        for name, y in routes:
            if name in ('library', 'tools', 'background'):
                click(hwnd, 27, 29)
                time.sleep(.18)
                click(hwnd, 130, y)
            else:
                click(hwnd, 27, y)
            time.sleep(.32)
            before = sample(name)
            time.sleep(.62)
            after = sample(name)
            assert before >= previous and after > before, 'Playback froze or restarted on ' + name
            previous = after
        click(hwnd, 27, 83)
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
