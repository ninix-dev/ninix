"""离线测量 1184 × 668 客户区内的控件尺寸，检查各页的背景模糊效果。"""
import argparse
import json
from pathlib import Path
from tempfile import mkdtemp
from types import SimpleNamespace

from PIL import Image, ImageChops
from window_test import run, user


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    args = parser.parse_args()
    root = Path('target').resolve()
    root.mkdir(exist_ok=True)
    profile = Path(mkdtemp(prefix='layout-qa-', dir=root))
    print('Profile', profile, flush=True)
    shots = profile / 'screens'
    library = [dict(name=name, path=str(profile / str(i) / 'missing.exe'), seconds=621120, last_played=None)
               for i, name in enumerate(['原神', '崩坏：星穹铁道', '绝区零'])]
    (profile / 'library.json').write_text(json.dumps(dict(games=library, selected=0, accounts=[], wallpaper=None)), encoding='utf-8')
    (profile / 'appearance.json').write_text('{"offline":true}', encoding='utf-8')
    cache = profile / 'feed'
    cache.mkdir()
    poster = Image.new('RGB', (1920, 1080), '#671422')
    poster.paste('#143994', (960, 0, 1920, 1080))
    poster.save(cache / 'media-1111111111111111.png')
    pink, mint = '#f1336d', '#21faa4'
    banner = 'media-2222222222222222.png'
    Image.new('RGB', (690, 320), pink).save(cache / banner)
    feed = dict(background='media-1111111111111111.png', icons=[], posts=[],
                banners=[dict(image=banner, title='', url='')])
    (cache / 'genshin.json').write_text(json.dumps(feed), encoding='utf-8')
    album = profile / '0' / 'ScreenShot'
    album.mkdir(parents=True)
    for i, day in enumerate((14, 13, 13, 12, 11, 10)):
        Image.new('RGB', (320, 180), mint).save(album / f'202612{day:02}08300{i}.png')
    pages = ['album', 'gacha', 'battle', 'ledger', 'odes', 'library', 'tools', 'background', 'settings']
    def leave_control(_, hwnd):
        user.PostMessageW(hwnd, 0x200, 0, (346 << 16) | 648)

    steps = ['home', '27,29', 'menu', '1122,606', leave_control, 'delay=.35', 'dismissed',
             '27,127', leave_control, 'delay=.65', 'album', '904,70', 'multi', '904,70',
             '1095,70', 'folders', '27,171', 'gacha', '27,215', 'battle', '27,259', 'ledger',
             '27,303', 'odes', '27,29', '130,33', 'library', '27,29', '130,71', 'tools',
             '27,29', '130,109', 'background', '27,645', 'settings', '27,83', 'back',
             '1122,606', 'gear', '27,83', '893,606', 'clock']
    run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                        size=None, delay=1.75, open=[], steps=steps))

    def get(name):
        with Image.open(shots / (name + '.png')) as shot:
            assert shot.size == (1184, 668), (name, shot.size)
            return shot.convert('RGB')

    def measure(shot, area, color, expected):
        error = ImageChops.difference(shot.crop(area), Image.new('RGB', (area[2]-area[0], area[3]-area[1]), color))
        r, g, b = error.split()
        box = ImageChops.lighter(ImageChops.lighter(r, g), b).point(lambda x: 255 if x <= 3 else 0).getbbox()
        assert box, (color, area)
        box = tuple(x + area[i % 2] for i, x in enumerate(box))
        print('Measured', color, box, flush=True)
        assert box == expected, (box, expected)

    home = get('home')
    assert ImageChops.difference(home, get('menu')).crop((64, 30, 246, 165)).getbbox()
    assert not ImageChops.difference(home, get('dismissed')).getbbox(), 'Menu click reached the gear'
    measure(home, (85, 255, 554, 626), pink, (116, 324, 496, 500))
    measure(home, (815, 530, 1175, 662), '#a78bfa', (964, 584, 1144, 628))
    measure(home, (812, 568, 960, 650), home.getpixel((841, 606)), (834, 584, 952, 628))
    for x in [67, 117, 167]:
        measure(home, (x-4, 5, x+44, 56), home.getpixel((x+4, 30)), (x, 10, x+40, 50))
    for x, width in [(878, 52), (942, 80), (1034, 122)]:
        buttons = get('album')
        measure(buttons, (x-3, 48, x+width+3, 92), buttons.getpixel((x+4, 70)), (x, 54, x+width, 86))
    for x, y in [(80, 96), (80, 272), (298, 272), (80, 448)]:
        measure(get('album'), (x-7, y-10, x+212, y+122), mint, (x, y, x+206, y+116))
    assert get('multi').getpixel((88, 106)) != get('album').getpixel((88, 106))
    assert get('folders').getpixel((88, 106)) != get('album').getpixel((88, 106))
    # 取一段无遮挡的红蓝分界线。高斯模糊应让两色平滑过渡，且各副页的过渡一致。
    strip = (440, 12, 740, 38)
    sample = get('album').crop(strip)
    for name in (*pages, 'gear', 'clock'):
        assert not ImageChops.difference(get(name).crop(strip), sample).getbbox(), name
    line = [sample.getpixel((i, 8))[2] for i in range(sample.width)]
    assert line[-1] - line[0] > 40 and len(set(line)) > 30
    assert max(abs(a - b) for a, b in zip(line, line[1:])) < 6
    assert home.getpixel((390, 158)) == (103, 20, 34) and home.getpixel((840, 158)) == (20, 57, 148)
    assert not ImageChops.difference(home.crop(strip), get('back').crop(strip)).getbbox()
    for a, b in [('settings', 'gear'), ('library', 'clock')]:
        assert not ImageChops.difference(get(a), get(b)).crop((320, 120, 930, 510)).getbbox(), (a, b)
    print('Layout and blur checks passed')


if __name__ == '__main__':
    main()
