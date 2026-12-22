"""依次切换八套深色主题，每次重启后检查主题恢复情况和原有设置。"""
import argparse
import json
from pathlib import Path
import storage_fixture as storage
from tempfile import mkdtemp
from types import SimpleNamespace

from PIL import Image, ImageChops, ImageStat
from window_test import run

# 顺序与设置页的两行主题卡片一致，便于对照窗口截图和配置文件。
THEMES = {
    'LV.999': ('A78BFA', '67E8F9'),
    'PhiLia093': ('E6A4C9', 'B6A0EF'),
    'Castorice': ('B9A2F1', 'E4CC9D'),
    'Furina': ('83ABF5', 'D4E4F8'),
    'Shorekeeper': ('7CD5DC', '91B8F5'),
    'Miyabi': ('9FDDEB', 'E68C99'),
    'Aemeath': ('F2A0A4', 'F5CE98'),
    'Acheron': ('DE839A', 'A394CB'),
}


def check_color(image, box, expected, minimum):
    colors = image.crop(box).getcolors(100000)
    target = tuple(bytes.fromhex(expected))
    count = sum(n for n, color in colors if max(abs(a - b) for a, b in zip(color, target)) <= 2)
    assert count >= minimum, f'Expected {expected} in {box}, found only {count} pixels'


def check_picker(path, theme, compact=False):
    with Image.open(path) as shot:
        assert shot.size == ((960, 620) if compact else (1280, 720))
        check_color(shot, (7, 12, 34, 42), THEMES[theme][0], 80)
        x0, dx, y0, height = (100, 211, 155, 60) if compact else (108, 287, 159, 70)
        for i, (name, (primary, secondary)) in enumerate(THEMES.items()):
            left, top = x0 + (i % 4) * dx, y0 + (i // 4) * (height + 10)
            right = left + dx - 12
            center = top + height // 2
            swatch = (left + 12, center - 22, left + 60, center + 22)
            check_color(shot, swatch, primary, 300)
            check_color(shot, swatch, secondary, 300)
            if name == theme:
                check_color(shot, (right - 40, center - 12, right - 12, center + 12), primary, 100)
            mean = ImageStat.Stat(shot.crop((left, top, right, top + height)).convert('L')).mean[0]
            assert 12 < mean < 110, f'Expected a dark preview for theme {i + 1}, got {mean}'


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    args = parser.parse_args()
    root = Path('target').resolve()
    root.mkdir(exist_ok=True)
    profile = Path(mkdtemp(prefix='theme-qa-', dir=root))
    print('Profile', profile, flush=True)
    shots = profile / 'screens'
    path = storage.data(profile) / 'settings.json'
    original = dict(offline=True, modes={'demo.exe': 'Picture'})
    path.write_text(json.dumps(original), encoding='utf-8')

    def session(steps, client=(1280, 720)):
        run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                            client=client, delay=1.25, steps=steps, open=[]))

    names = list(THEMES)
    # 每次重启应先显示上次选中的主题。
    for i, name in enumerate(names):
        j = (i + 1) % len(names)
        next_name = names[j]
        x, y = 245 + 287 * (j % 4), 194 + 80 * (j // 4)
        steps = [f'{name}-home', '@settings', 'delay=.4', f'{name}-settings',
                 f'{x},{y}', 'delay=.4', f'{next_name}-selected']
        steps.extend(['@menu', '114,122', 'delay=.4', f'{next_name}-tools'])
        session(steps)
        prefs = json.loads(path.read_text(encoding='utf-8'))
        assert prefs['theme'] == next_name, prefs.get('theme')
        assert all(prefs[key] == value for key, value in original.items())
        check_picker(shots / f'{name}-settings.png', name)
        check_picker(shots / f'{next_name}-selected.png', next_name)
        with Image.open(shots / f'{next_name}-tools.png') as tools:
            check_color(tools, (4, 4, 48, 48), THEMES[next_name][0], 42)
            assert 12 < ImageStat.Stat(tools.convert('L')).mean[0] < 145
        with Image.open(shots / f'{name}-home.png') as home, Image.open(shots / 'LV.999-home.png') as base:
            check_color(home, (25, 75, 74, 130), THEMES[name][0], 32)
            assert not ImageChops.difference(home, base).crop((430, 160, 1120, 552)).getbbox(), 'Artwork changed'
        with Image.open(shots / f'{name}-settings.png') as before, Image.open(shots / f'{next_name}-selected.png') as after:
            assert not ImageChops.difference(before, after).crop((345, 55, 1015, 66)).getbbox(), 'Theme tinted the blur'
        print(name, 'restored and switched to', next_name)

    session(['@settings', 'delay=.4', 'compact-settings', '838,255', 'delay=.4', 'compact-selected'], (960, 620))
    check_picker(shots / 'compact-settings.png', names[0], compact=True)
    check_picker(shots / 'compact-selected.png', names[-1], compact=True)
    assert json.loads(path.read_text(encoding='utf-8'))['theme'] == names[-1]
    assert not list(profile.glob('feed/*'))
    print('Theme checks passed. Captures:', shots)


if __name__ == '__main__':
    main()
