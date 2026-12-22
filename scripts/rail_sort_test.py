"""在离线临时游戏库中验证首页拖动排序和普通点击。"""
import argparse
import ctypes
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import time
from types import SimpleNamespace

from PIL import Image

import storage_fixture as storage
from window_test import capture, click, run, toolbar, user, w


def drag(hwnd, start, end, via=None, before_drop=None, sample=None):
    def send(message, keys, point, phase=None):
        x, y = point
        user.PostMessageW(hwnd, message, keys, (y << 16) | x)
        if phase and sample:
            sample(phase)
        time.sleep(.09)

    x, y = start
    send(0x200, 0, start)
    send(0x201, 1, start)
    send(0x200, 1, (x, y + 7))
    if via:
        send(0x200, 1, via)
        time.sleep(.15)
    send(0x200, 1, end, '让位')
    if before_drop:
        time.sleep(.25)
        before_drop(capture(hwnd))
    send(0x202, 0, end, '落下')
    time.sleep(.25)


def test(exe, profile):
    games = [dict(name=f'游戏{i // 2}', path=str(profile / str(i) / 'game.exe')) for i in range(8)]
    storage.data(profile).joinpath('settings.json').write_text('{"offline":true}', encoding='utf-8')

    def check(order, selected):
        state = storage.read(profile, records=False)
        paths = [game['path'] for game in state['games']]
        assert paths == [games[i]['path'] for i in order], (paths, order)
        assert paths[state['selected']] == games[selected]['path'], state

    def desktop(*steps):
        run(SimpleNamespace(exe=exe, profile=profile, output=profile / 'shots', reference=None,
                            client=(1184, 668), delay=1.5, open=[], steps=steps))

    def feedback(_, hwnd):
        a, b, c, d = [toolbar(hwnd, f'home-game{i}', games=4) for i in range(1, 5)]
        start = a[0] + 10, a[1] - 7
        end = d[0] + 17, d[1] + 14
        animation = w.BOOL()
        assert user.SystemParametersInfoW(0x1042, 0, ctypes.byref(animation), 0)

        def sample(phase):
            # 沿竖直中心线跟踪绿色邻居和红色拖动项，排除阴影、选中框与文字。
            if phase == '让位':
                channel, start_y, target_y = 1, b[1], a[1]
            else:
                channel, start_y, target_y = 0, end[1] + 7, d[1]
            positions = []
            deadline = time.perf_counter() + .38
            while time.perf_counter() < deadline:
                frame = capture(hwnd)
                pixels = frame.load()
                ys = []
                for y in range(target_y - 26, start_y + 27):
                    color = pixels[d[0], y]
                    if color[channel] > 160 and color[1 - channel] < 110 and color[2] < 110:
                        ys.append(y)
                if len(ys) > 25:
                    center = (ys[0] + ys[-1] + 1) // 2
                    if not positions or positions[-1] != center:
                        positions.append(center)
                time.sleep(.008)
            print(phase, positions)
            assert positions and abs(positions[-1] - target_y) <= 1, positions
            intermediate = {v for v in positions if target_y + 1 < v < start_y - 1}
            if animation.value:
                assert len(intermediate) >= 2, (phase, positions)
            else:
                assert not intermediate, (phase, positions)

        def preview(frame):
            check([0, 1, 2, 3], 0)
            # 按下点相对头像中心的偏移量在移动过程中保持不变。
            x, y = end[0] - 10, end[1] + 7
            red = [(u, v) for u in range(x - 88, x + 36) for v in range(y - 36, y + 36)
                   if (p := frame.getpixel((u, v)))[0] > 200 and max(p[1:3]) < 105]
            assert len(red) > 1200, len(red)
            for axis, expected in enumerate((x, y)):
                center = sum(p[axis] for p in red) / len(red)
                assert abs(center - expected) < 2, (center, expected)
            # 原位由后面的游戏填上，空位左侧可看到白色的序号文字。
            for point, channel in [(a, 1), (b, 2), (c, 0)]:
                pixel = frame.getpixel(point)
                assert pixel[channel] > 155 and pixel[(channel + 1) % 3] < 110, (point, pixel)
            assert sum(min(frame.getpixel((u, v))[:3]) > 190
                       for u in range(d[0] - 157, d[0] - 62)
                       for v in range(d[1] - 15, d[1] + 15)) > 20

        drag(hwnd, start, end, before_drop=preview, sample=sample)
        check([1, 2, 3, 0], 0)

    def reorder(_, hwnd):
        a, b, c, d = [toolbar(hwnd, f'home-game{i}', games=4) for i in range(1, 5)]
        drag(hwnd, a, d)
        check([1, 2, 3, 0], 1)
        drag(hwnd, c, a)
        check([3, 1, 2, 0], 1)
        drag(hwnd, b, a)
        check([1, 3, 2, 0], 1)
        drag(hwnd, d, (c[0], c[1] - 27))
        check([1, 3, 0, 2], 1)
        drag(hwnd, c, d)
        drag(hwnd, c, c)
        check([1, 3, 2, 0], 1)
        drag(hwnd, d, (750, 300))
        drag(hwnd, c, toolbar(hwnd, 'home-add4'))
        check([1, 3, 2, 0], 1)

    def after_restart(_, hwnd):
        check([1, 3, 2, 0], 1)
        click(hwnd, *toolbar(hwnd, 'home-game4', games=4))
        time.sleep(.3)
        check([1, 3, 2, 0], 0)

    def scroll(_, hwnd):
        def point(key):
            return toolbar(hwnd, 'home-' + key, games=8)
        drag(hwnd, point('game1'), point('game3'), via=point('next'))
        check([1, 2, 3, 0, 4, 5, 6, 7], 0)

    cache = profile / 'cache/official-feed'
    cache.mkdir(parents=True)
    poster = 'media-1111111111111111.png'
    Image.new('RGB', (1280, 720), '#151b28').save(cache / poster)
    icons = []
    for i, (product, color) in enumerate([('genshin', '#fa3030'), ('star_rail', '#30fa30'),
                                          ('zenless', '#3030fa'), ('honkai3', '#fa30fa')], 2):
        file = f'media-{i:016x}.png'
        Image.new('RGB', (80, 80), color).save(cache / file)
        icons.append((product, file))
    feed = dict(backgrounds=[dict(image=poster)], icons=icons, banners=[], posts=[])
    (cache / 'genshin.json').write_text(json.dumps(feed), encoding='utf-8')
    library = [dict(game, name=name) for game, name in
               zip(games, ['原神', '崩坏：星穹铁道', '绝区零', '崩坏3'])]
    storage.seed(profile, dict(games=library))
    desktop(feedback)
    storage.seed(profile, dict(games=games[:4], selected=1))
    desktop(reorder)
    desktop(after_restart)
    storage.seed(profile, dict(games=games))
    desktop(scroll)
    print('首页拖动、同名安装、取消、重启、点击切换与跨页排序通过')


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    with TemporaryDirectory() as temp:
        test(parser.parse_args().exe, Path(temp))
