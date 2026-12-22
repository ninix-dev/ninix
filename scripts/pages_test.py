"""用随附样例和独立游戏库离线测试相册与各类记录页面。

Windows 桌面缩放设为 100%，并留出 1280 × 720 的客户区。
无需安装游戏或登录真实账号，测试不访问剪贴板，也不点击游戏启动区。
"""
from pathlib import Path
import storage_fixture as storage
from tempfile import mkdtemp
from types import SimpleNamespace
import argparse
import json
import os
import shutil
import subprocess
import time

from PIL import Image, ImageChops, ImageStat
from theme_test import THEMES, check_picker
from window_test import toolbar, run, capture, click, window_for, resize_client, user, c, w


def check_chronicle(exe, profile, sample, delay=1.3, button_x=1108):
    proc = subprocess.Popen([exe.resolve(), sample], env={**os.environ, 'NINIX_DATA_DIR': str(profile.resolve())})
    windows = []

    @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def collect(handle, _):
        pid = w.DWORD()
        user.GetWindowThreadProcessId(handle, c.byref(pid))
        if pid.value == proc.pid and user.IsWindowVisible(handle):
            title = c.create_unicode_buffer(80)
            user.GetWindowTextW(handle, title, 80)
            if title.value == '战绩 · Ninix':
                windows.append(handle)
        return True

    main_window = None
    try:
        time.sleep(2.5)
        main_window = window_for(proc)
        assert main_window
        resize_client(main_window)
        time.sleep(.25)
        click(main_window, button_x, 88)
        time.sleep(delay)
        user.EnumWindows(collect, 0)
        assert len(windows) == 1, 'Missing portrait window'
        portrait = windows[0]
        before = capture(portrait)
        before.save(profile / 'screens' / 'portrait.png')
        click(portrait, 141, 343)
        time.sleep(.5)
        after = capture(portrait)
        after.save(profile / 'screens' / 'selected.png')
        assert ImageChops.difference(before.crop((16, 397, 480, 487)), after.crop((16, 397, 480, 487))).getbbox(), 'Hero did not change'
        click(main_window, *toolbar(main_window, 'album'))
        time.sleep(.5)
        assert not user.IsWindow(portrait), 'Leaving records should close the portrait'
    finally:
        for hwnd in windows:
            if user.IsWindow(hwnd):
                user.PostMessageW(hwnd, 0x10, 0, 0)
        if main_window:
            user.PostMessageW(main_window, 0x10, 0, 0)
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.terminate()
            proc.wait()
    assert proc.returncode == 0


def check_prompt(exe, profile):
    shots = profile / 'screens'
    run(SimpleNamespace(exe=exe, profile=profile, output=shots, reference=None,
                         client=(1280, 720), delay=1.5, open=[],
                        steps=['@profile', 'delay=.4', 'login-options', '@cookie-login', 'delay=.4',
                               'prompt', '@home', 'delay=.4', 'occluded', '829,478', 'delay=.4', 'closed']))
    with Image.open(shots / 'prompt.png') as first, Image.open(shots / 'occluded.png') as second, \
            Image.open(shots / 'closed.png') as last:
        box = (392, 226, 882, 489)
        assert not ImageChops.difference(first.crop(box), second.crop(box)).getbbox()
        assert max(ImageStat.Stat(ImageChops.difference(first.crop(box), last.crop(box))).mean) > 3
    assert not (storage.data(profile) / 'credentials/miyoushe.bin').exists() and not (profile / 'cache/webview2/login').exists()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--samples', type=Path, default=Path('samples'))
    parser.add_argument('--theme', choices=THEMES, default='LV.999')
    args = parser.parse_args()
    root = Path('target').resolve()
    root.mkdir(exist_ok=True)
    profile = Path(mkdtemp(prefix='pages-qa-', dir=root))
    print('Test profile', profile, flush=True)
    shots = profile / 'screens'
    games = [dict(name=name, path=str(profile / str(i) / 'missing.exe'), seconds=0, last_played=None)
             for i, name in enumerate(['原神', '崩坏：星穹铁道', '绝区零'])]
    library = dict(games=games, selected=0, accounts=[], wallpaper=None)
    storage.seed(profile, library)
    (storage.data(profile) / 'settings.json').write_text(
        json.dumps(dict(offline=True, modes={}, theme=args.theme)), encoding='utf-8')
    check_prompt(args.exe, profile)
    source = profile / '0' / 'ScreenShot'
    source.mkdir(parents=True)
    assets = Path('crates/app/assets/images')
    for i, day in enumerate((7, 6, 6, 4, 4, 3)):
        name = ('default', 'sunset')[i % 2] + '_poster.jpg'
        shutil.copyfile(assets / name, source / f'202612{day:02}13210{i}.jpg')
    originals = {p:p.read_bytes() for p in source.iterdir()}

    def session(sample, steps, client=(1280, 720)):
        run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                            client=client, delay=1.5, steps=steps, open=[str(args.samples / (sample+'.json'))]))

    def changed(a, b, threshold=.8, box=(76, 64, 1240, 610)):
        with Image.open(shots / f'{a}.png') as first, Image.open(shots / f'{b}.png') as second:
            assert first.size == second.size == (1280, 720), 'Use 100% scaling and a larger desktop'
            diff = ImageChops.difference(first.crop(box), second.crop(box))
            delta = max(ImageStat.Stat(diff).mean)
            print(a, b, 'mean absolute difference', round(delta, 2))
            assert delta > threshold, f'Expected a different view in {b}'

    session('demo', ['@album','delay=0.9','album','148,182','delay=0.8','preview',
                     '@gacha','wishes','1020,205','four-star','1160,205','three-star',
                     '210,455','weapon','1190,82','compare','185,146','from-compare',
                     '870,205','five-star','640,270','pity-plan','@battle','welcome',
                     '126,96','collapsed','114,96','expanded','212,369','offline-checkin',
                     '212,242','native-abyss','@ledger','ledger',
                     '@odes','odes-empty','@menu','menu','114,122','tools','@menu','114,84','library',
                     '@menu','114,160','media',
                     '@settings','delay=.4','settings'])
    check_picker(shots / 'settings.png', args.theme)
    # 切换稀有度只替换右侧明细。对比页点击首列后应回到角色池，保留三星筛选。
    records = (805, 277, 1232, 590)
    changed('wishes', 'four-star', box=records)
    changed('four-star', 'three-star', box=records)
    changed('three-star', 'weapon', box=(380, 134, 764, 594))
    changed('weapon', 'compare')
    changed('compare', 'from-compare')
    with Image.open(shots / 'three-star.png') as a, Image.open(shots / 'from-compare.png') as b:
        assert max(ImageStat.Stat(ImageChops.difference(a.crop(records), b.crop(records))).mean) < .35
    changed('from-compare', 'five-star', box=records)
    changed('five-star', 'pity-plan', box=(103, 130, 765, 597))
    assert not (profile/'cache/webview2/records').exists()
    assert json.loads((storage.data(profile) / 'settings.json').read_text('utf8'))['records_collapsed'] is False
    changed('welcome','collapsed',box=(100,68,332,480))
    changed('expanded','offline-checkin',box=(93,350,332,387))
    changed('expanded','offline-checkin',box=(650,260,980,460))
    assert not (profile/'cache/record-avatars').exists()
    # 离线时右侧只有离线标记和空状态，分别检查选中项与内容区。
    changed('expanded','native-abyss',box=(93,222,332,260))
    changed('expanded','native-abyss',box=(780,260,942,400))
    session('beyond', ['delay=3','odes','@gacha','wishes-back','@game2','delay=.6','rail',
                       '@game3','delay=.6','zzz','@game1','delay=.6'])
    session('battle', ['delay=3','overview','152,234','note','152,274','diary','152,315','abyss',
                       '152,356','theater','152,397','challenge','@game2','delay=.6','other',
                       '@game1','delay=.6','back'])
    session('demo', ['compact-wishes','@battle','compact-battle','@odes','compact-odes'],client=(960,620))
    for a,b in [('album','preview'), ('wishes-back','rail'), ('rail','zzz'),
                ('welcome','ledger'), ('ledger','odes-empty'),('odes-empty','odes'),('tools','library'),
                ('library','media'),('media','settings'),('welcome','overview'),('overview','note'),
                ('note','diary'),('diary','abyss'),('abyss','theater'),('theater','challenge'),('other','back')]:
        changed(a,b)
    check_chronicle(args.exe, profile, args.samples / 'battle.json')
    def wait_for_conversion(proc, _):
        deadline = time.monotonic() + 45
        while proc.poll() is None and time.monotonic() < deadline:
            outputs = list(source.glob('Ninix-png-*/*.png'))
            if len(outputs) == 6:
                try:
                    for path in outputs:
                        with Image.open(path) as converted:
                            converted.verify()
                    return
                except (OSError, SyntaxError):
                    pass
            time.sleep(.15)
        raise RuntimeError('Screenshot conversion did not finish')

    session('demo', ['@album', 'delay=1.2', '1078,84', '127,128', '1000,128', 'multi',
                     '1213,128', wait_for_conversion, 'delay=.35', 'converted'])
    assert originals == {p:p.read_bytes() for p in source.iterdir() if p.is_file()}
    outputs = list(source.glob('Ninix-png-*/*.png'))
    assert len(outputs) == 6
    for path in outputs:
        with Image.open(path) as converted:
            assert converted.format == 'PNG'
            converted.verify()
    data = storage.read(profile)
    assert len(data['accounts']) == 3 and sum(len(a['records']) for a in data['accounts']) == 882
    assert storage.odes(profile) == 6
    assert not (profile / 'cache/webview2/login').exists()
    print('Page checks passed. Captures:', shots)


if __name__ == '__main__':
    main()
