"""离线检查游戏设置和过场动画管理。只有临时目录内的合成样本会被移除。"""
import argparse
import hashlib
import json
from pathlib import Path
import storage_fixture as storage
from tempfile import mkdtemp
import time
from types import SimpleNamespace

from PIL import Image, ImageChops, ImageStat
from window_test import capture, click, run, toolbar, user


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--global-server', action='store_true', help='使用国际服样本，避开正在运行的国服进程')
    args = parser.parse_args()
    stem, biz, region = ('GenshinImpact', 'hk4e_global', 'os') if args.global_server else ('YuanShen', 'hk4e_cn', 'cn')
    root = Path(mkdtemp(prefix='resources-qa-', dir=Path('target').resolve()))
    print('Profile', root, flush=True)
    game = root / 'test-game'
    videos = game / f'{stem}_Data/StreamingAssets/VideoAssets/StandaloneWindows64'
    videos.mkdir(parents=True)
    (game / f'{stem}.exe').write_bytes(b'fixture')
    (game / 'config.ini').write_text(f'game_biz={biz}\ngame_version=7.3.0\n')
    games = [dict(name='原神', path=str(game / f'{stem}.exe'), seconds=900, last_played=None)]
    storage.seed(root, dict(games=games, selected=0, accounts=[], wallpaper=None))
    (storage.data(root) / 'settings.json').write_text('{"offline":true}')
    package, tags = [], []
    paths = []
    for i in range(12):
        path = videos / f'Cutscene_{i}.usm'
        paths.append(path)
        data = bytes([i]) * 8192
        if i != 11:
            path.write_bytes(data if i != 9 else b'changed')
        entry = dict(remoteName=path.relative_to(game).as_posix(), fileSize=len(data),
                     md5=hashlib.md5(data).hexdigest())
        package.append(json.dumps(entry))
        tags.append(dict(path=entry['remoteName'], size=len(data), md5=entry['md5'],
                         version='7.3' if i < 2 else '7.2', character='荧' if i % 2 else '空',
                         category='魔神任务', quest=f'测试剧情 {i}', chapter='测试章节', act='第一幕'))
    (game / 'pkg_version').write_text('\n'.join(package))
    (root / 'cache').mkdir(exist_ok=True)
    (root / f'cache/cutscenes-{region}relwin7.3.0.json').write_text(json.dumps(tags))
    other = videos / 'unlisted.usm'
    other.write_bytes(b'keep')
    original = {p: p.read_bytes() for p in videos.iterdir()}
    screens = root / 'screens'

    def changed(before, after, box=(184, 154, 984, 570)):
        return max(ImageStat.Stat(ImageChops.difference(before.crop(box), after.crop(box))).mean)

    def exercise(_, hwnd):
        def shoot(name):
            user.PostMessageW(hwnd, 0x200, 0, (310 << 16) | 8)
            time.sleep(.45)
            frame = capture(hwnd)
            frame.save(screens / (name + '.png'))
            return frame

        def esc():
            user.PostMessageW(hwnd, 0x100, 27, 0)
            user.PostMessageW(hwnd, 0x101, 27, 0)
            time.sleep(.3)

        home = shoot('home')
        click(hwnd, *toolbar(hwnd, 'game-settings'))
        info = shoot('info')
        assert changed(home, info) > 10
        click(hwnd, 896, 115)
        manager = shoot('manager')
        assert changed(manager, info) > 4
        click(hwnd, 650, 240)
        time.sleep(.25)
        click(hwnd, 651, 316)
        filtered = shoot('past')
        assert changed(manager, filtered, (594, 220, 725, 264)) > 1
        click(hwnd, 216, 295)
        selected = shoot('selected')
        assert changed(selected, filtered, (201, 274, 970, 312)) > 3
        click(hwnd, 936, 551)
        confirm = shoot('confirm')
        assert changed(confirm, selected) > 4
        esc()
        cancelled = shoot('cancelled')
        assert changed(cancelled, selected) < 0.5
        assert original == {p: p.read_bytes() for p in videos.iterdir()}
        click(hwnd, 930, 551)
        time.sleep(.35)
        # 二次确认时原位置是「返回」，避免双击连带删除。
        click(hwnd, 930, 551)
        time.sleep(.3)
        assert changed(selected, shoot('double-click-safe')) < .5
        assert original == {p: p.read_bytes() for p in videos.iterdir()}
        click(hwnd, 930, 551)
        time.sleep(.35)
        click(hwnd, 820, 551)
        time.sleep(.65)
        shoot('after')
        assert not paths[2].exists(), 'Expected the first previous-version movie to be removed'
        assert {p: data for p, data in original.items() if p != paths[2]} == {
            p: p.read_bytes() for p in videos.iterdir()}
        esc()
        assert changed(home, shoot('closed'), (185, 161, 985, 435)) < .5
        print('Settings, past versions, selection, cancel, targeted removal and close passed')

    opts = dict(exe=args.exe, profile=root, output=screens, reference=None, delay=2, open=[])
    run(SimpleNamespace(**opts, client=(1184, 668), steps=[exercise]))
    run(SimpleNamespace(**opts, client=(960, 620), steps=[
        '@game-settings', 'compact', '783,91', 'delay=.5', 'compact-list',
        '175,215', 'delay=.45', 'compact-restore']))
    with Image.open(screens / 'compact-list.png') as local, Image.open(screens / 'compact-restore.png') as restore:
        assert changed(local, restore, (63, 201, 210, 229)) > 10, '未切换到待恢复列表'
    assert other.read_bytes() == b'keep' and not paths[2].exists()
    print('Resource checks passed')


if __name__ == '__main__':
    main()
