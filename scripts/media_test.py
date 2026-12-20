"""在独立游戏库中测试 Windows 客户端，联网下载国服官方媒体并验证离线缓存。

桌面缩放设为 100%，并留出 1280 × 720 的客户区。游戏路径均为虚构路径，测试不会点击启动按钮。
"""
from pathlib import Path
from types import SimpleNamespace
from tempfile import mkdtemp
import argparse
import json

from PIL import Image, ImageChops, ImageStat
from window_test import run


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--delay', type=float, default=7, help='time allowed per game for network transfers')
    args = parser.parse_args()
    root = Path('target').resolve()
    root.mkdir(exist_ok=True)
    profile = Path(mkdtemp(prefix='media-qa-', dir=root))
    print('Profile', profile, flush=True)
    shots = profile / 'screens'
    games = [dict(name=name, path=str(profile / f'fixture-{i}.exe'), seconds=0, last_played=None)
             for i, name in enumerate(['原神', '崩坏：星穹铁道', '绝区零'])]
    library = dict(games=games, selected=0, accounts=[], wallpaper=None)
    (profile / 'library.json').write_text(json.dumps(library), encoding='utf-8')

    def session(delay, steps):
        run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                            client=(1280, 720), delay=delay, steps=steps, open=[]))

    def diff(a, b, box=(555, 137, 1190, 520)):
        with Image.open(shots / f'{a}.png') as first, Image.open(shots / f'{b}.png') as second:
            assert first.size == second.size == (1280, 720), 'Use 100% scaling and a larger desktop'
            error = ImageChops.difference(first.crop(box), second.crop(box))
            delta = max(ImageStat.Stat(error).mean)
            print(a, b, 'mean absolute difference', round(delta, 2))
            return delta

    wait = f'delay={args.delay}'
    session(args.delay, ['genshin', 'delay=1.1', 'genshin2', 'delay=1.4', 'genshin3',
                         '@album', 'delay=.6', 'gallery', 'delay=.75', 'gallery2',
                         '@battle', 'delay=.4', 'toolbox', 'delay=.8', 'toolbox2',
                         '@ledger', 'delay=.4', 'ledger', 'delay=.8', 'ledger2',
                         '@home', 'delay=1.2', 'return', 'delay=.75', 'return2',
                         '@menu', '162,238', 'delay=0.7', 'picture', 'delay=1', 'picture2',
                         '@album', 'delay=.6', 'poster-blur', 'delay=.6', 'poster-blur2', '@home', 'delay=.45',
                         '340,592', 'delay=.4', 'notice', '386,592', 'delay=.4', 'news',
                         '@home-game2', wait, 'rail', 'delay=1.2', 'rail2',
                         '@home-game3', wait, 'zzz', 'delay=1.2', 'zzz2',
                         '@home-game1', 'delay=1', 'back', '@settings', 'delay=.4',
                         '1176,396', 'delay=.4', 'offline-settings'])
    prefs = json.loads((profile / 'appearance.json').read_text('utf-8'))
    assert prefs['modes'][games[0]['path']] == 'Picture' and prefs['offline']
    for key in ['genshin', 'rail', 'zzz']:
        assert diff(key, key+'2') > .2, 'No motion detected. Check VP9 support or increase --delay.'
    assert diff('return', 'return2') > .2
    for page in ('gallery', 'toolbox', 'ledger'):
        assert diff(page, page+'2', (285, 55, 1090, 67)) > .1, 'Blurred video stopped on '+page
    assert diff('poster-blur', 'poster-blur2') == 0, 'Picture mode must remain static'
    assert diff('picture', 'picture2') == 0 and diff('picture', 'back') == 0
    assert diff('notice', 'news', (278, 578, 598, 682)) > 2
    cache = profile / 'feed'
    stamps = {path: path.stat().st_mtime_ns for path in cache.rglob('*') if path.is_file()}
    session(2, ['offline', '@home-game2', 'delay=2', 'cached', 'delay=1', 'cached2', '@menu', '114,160', 'media'])
    assert stamps == {path: path.stat().st_mtime_ns for path in cache.rglob('*') if path.is_file()}
    assert diff('picture', 'offline') == 0 and diff('cached', 'cached2') > .2
    print('Media checks passed. Captures:', shots)


if __name__ == '__main__':
    main()
