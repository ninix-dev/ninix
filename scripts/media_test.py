"""在独立游戏库中测试 Windows 客户端，联网下载国服官方媒体并验证离线缓存。

桌面缩放设为 100%，并留出 1280 × 720 的客户区。游戏路径均为虚构路径，测试不会点击启动按钮。
"""
from pathlib import Path
import storage_fixture as storage
from types import SimpleNamespace
from tempfile import mkdtemp
import argparse
import json
import time

from PIL import Image, ImageChops, ImageStat
from window_test import run


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--kuro', action='store_true', help='只验证鸣潮公告、图标、静态和动态背景')
    parser.add_argument('--preview-only', action='store_true')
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

    # 首次打开不预填游戏库。验证下载的仅是首组视频，切换静态封面后离线重启。
    cache = profile / 'cache/official-feed'
    def wait_video(count, game='genshin'):
        def ready(_, hwnd):
            start = time.monotonic()
            while time.monotonic() - start < 65:
                videos = [p for p in (cache / game).glob('media-*') if p.suffix in ('.webm', '.mp4')]
                if len(videos) >= count:
                    time.sleep(1.8)
                    return
                time.sleep(.25)
            raise AssertionError(f'Expected {count} official videos in an empty library')
        return ready

    if args.kuro:
        path = str(profile / 'Wuthering Waves.exe')
        storage.seed(profile, dict(games=[dict(name='鸣潮', path=path, seconds=0, last_played=None)],
                                   selected=0, accounts=[]))
        settings = storage.data(profile) / 'settings.json'
        settings.write_text(json.dumps(dict(modes={path: 'Picture'})), encoding='utf8')

        def wait_feed(_, hwnd):
            for _ in range(180):
                if (cache / 'wuwa.json').is_file():
                    time.sleep(1)
                    return
                time.sleep(.25)
            raise AssertionError('未收到鸣潮公告')

        session(1, [wait_feed, 'poster', 'delay=1', 'poster2'])
        feed = json.loads((cache / 'wuwa.json').read_text('utf8'))
        assert any(p['category'] == '公告' for p in feed['posts'])
        assert any(game == 'wuwa' and Path(icon).is_file() for game, icon in feed['icons'])
        assert feed['banners'] and feed['backgrounds'][0]['video_url']
        assert not (cache / 'wuwa').exists()
        assert diff('poster', 'poster2') == 0
        settings.write_text(json.dumps(dict(modes={path: 'Video'})), encoding='utf8')
        session(1, [wait_video(1, 'wuwa'), 'kuro', 'delay=1.2', 'kuro2'])
        assert diff('kuro', 'kuro2') > .2
        settings.write_text(json.dumps(dict(offline=True, modes={path: 'Video'})), encoding='utf8')
        session(3, ['offline', 'delay=1.2', 'offline2'])
        assert diff('offline', 'offline2') > .2
        return

    session(1, [wait_video(1), 'first', 'delay=1.2', 'first-motion', '@home-add0', 'catalog',
                '432,325', '@menu', '112,160', 'delay=1.4', 'gallery-first'])
    assert not storage.read(profile)['games']
    assert diff('first', 'first-motion') > .2
    assert len(list((cache / 'genshin').glob('media-*'))) == 1
    choices = json.loads((cache / 'genshin.json').read_text('utf-8'))['backgrounds']
    dynamic = [i for i, bg in enumerate(choices) if bg['video_url']]
    assert dynamic and len(choices) >= 2
    settings = storage.data(profile) / 'settings.json'
    if len(dynamic) > 1 and dynamic[1] < 5:
        # 从同一游戏的第二组视频返回首页，重启后也应使用已选的那一组。
        session(2, ['@menu', '112,160', 'delay=1.2', f'{226+200*dynamic[1]},520',
                    wait_video(2), 'selected-clip', '@home', 'delay=.8', 'clip', 'delay=1.1', 'clip2'])
        assert diff('clip', 'clip2') > .2
        prefs = json.loads(settings.read_text('utf-8'))
        assert prefs['preview_modes']['genshin'] == 'Video'
        assert (cache / 'genshin' / prefs['backgrounds']['genshin']).is_file()
    still = next(i for i, bg in enumerate(choices) if not bg['video_url'])
    assert still < 5
    session(2, ['@menu', '112,160', 'delay=1.2', f'{226+200*still},520', 'delay=1.4',
                'selected-still', '@home', 'delay=.8', 'cover', 'delay=1.1', 'cover2'])
    prefs = json.loads(settings.read_text('utf-8'))
    assert prefs['preview_modes']['genshin'] == 'Picture'
    assert prefs['backgrounds']['genshin'] == Path(choices[still]['image']).name
    assert diff('cover', 'cover2') == 0
    settings.write_text(json.dumps(dict(prefs, offline=True)), encoding='utf-8')
    session(2, ['cover-offline'])
    assert diff('cover', 'cover-offline') == 0
    assert not storage.read(profile)['games']
    print('First-run preview checks passed', flush=True)
    if args.preview_only:
        return

    settings.write_text('{}', encoding='utf-8')
    storage.seed(profile, library)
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
                         '630,405', 'delay=.4', 'offline-settings'])
    prefs = json.loads((storage.data(profile) / 'settings.json').read_text('utf-8'))
    assert prefs['modes'][games[0]['path']] == 'Picture' and prefs['offline']
    for key in ['genshin', 'rail', 'zzz']:
        assert diff(key, key+'2') > .2, 'No motion detected. Check VP9 support or increase --delay.'
    assert diff('return', 'return2') > .2
    for page in ('gallery', 'toolbox', 'ledger'):
        assert diff(page, page+'2', (285, 55, 1090, 67)) > .1, 'Blurred video stopped on '+page
    assert diff('poster-blur', 'poster-blur2') == 0, 'Picture mode must remain static'
    assert diff('picture', 'picture2') == 0 and diff('picture', 'back') == 0
    assert diff('notice', 'news', (278, 578, 598, 682)) > 2
    stamps = {path: path.stat().st_mtime_ns for path in cache.rglob('*') if path.is_file()}
    session(2, ['offline', '@home-game2', 'delay=2', 'cached', 'delay=1', 'cached2', '@menu', '114,160', 'media'])
    assert stamps == {path: path.stat().st_mtime_ns for path in cache.rglob('*') if path.is_file()}
    assert diff('picture', 'offline') == 0 and diff('cached', 'cached2') > .2
    print('Media checks passed. Captures:', shots)


if __name__ == '__main__':
    main()
