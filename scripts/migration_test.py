"""离线迁移两份同名模拟安装中的一份，检查空间预览、取消、路径更新和重启。"""
import argparse
import _winapi
import json
import sqlite3
import tempfile
import time
from contextlib import closing
from pathlib import Path
from types import SimpleNamespace

import storage_fixture as storage
from library_test import mock_dialog_build, wait
from window_test import capture, choose, click, run, toolbar, user


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path)
    parser.add_argument('--mock-dialogs', action='store_true')
    args = parser.parse_args()
    shots = Path('target/migration-qa').resolve()
    shots.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=shots) as tmp, tempfile.TemporaryDirectory() as dest:
        root, parent = Path(tmp), Path(dest).resolve()
        exe = args.exe or (mock_dialog_build(root) if args.mock_dialogs else Path('target/release/ninix.exe'))
        profile = root / 'profile'
        old, other = root / '模拟游戏', root / '其他安装'
        new = parent / old.name
        games = []
        for folder, region in [(old, 'cn'), (other, 'global')]:
            (folder / 'StarRail_Data').mkdir(parents=True)
            (folder / 'StarRail.exe').write_bytes(b'game')
            (folder / 'config.ini').write_text(f'game_biz=hkrpg_{region}\n')
            games.append(dict(name='崩坏：星穹铁道', path=str(folder / 'StarRail.exe'), seconds=1200))
        files = {
            'StarRail_Data/base.bin': b'g' * 204800,
            'StarRail_Data/StreamingAssets/Audio/Windows/Chinese/a.pck': b'v' * 81920,
            'StarRail_Data/ScreenShots/1.png': b'p' * 16384,
            '自选相册/2.jpg': b'c' * 8192,
            'chunk/part': b'd' * 40960,
            '备注.txt': b'notes',
        }
        for rel, content in files.items():
            path = old / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content)
        storage.seed(profile, dict(games=games))
        data = storage.data(profile)
        (data / 'settings.json').write_text('{"offline":true}')
        albums = data / 'screenshot-folders.json'
        external = root / 'external'
        external.mkdir()
        (external / 'keep.jpg').write_bytes(b'keep')
        albums.write_text(json.dumps({games[0]['path']: [str(old / '自选相册'), str(external)]}))

        def session(steps):
            run(SimpleNamespace(exe=exe, profile=profile, output=shots,
                                client=(1184, 668), reference=None, delay=1.4, open=[], steps=steps))

        def shoot(hwnd, name):
            user.PostMessageW(hwnd, 0x200, 0, (310 << 16) | 8)
            time.sleep(.5)
            image = capture(hwnd)
            image.save(shots / (name + '.png'))
            return image

        def verify_bar(image):
            # 四段宽度应分别与游戏、语音、缓存和相册的文件大小成正比。
            for y in range(194, 296):
                colors = image.crop((321, y, 863, y + 1)).getcolors(8)
                if colors and len(colors) == 4:
                    widths = sorted(n for n, _ in colors)
                    if all(abs(actual - expected) < 5 for actual, expected in zip(widths, [34, 64, 128, 316])):
                        return
            raise AssertionError('未显示预期的空间分类')

        def escape(hwnd):
            user.PostMessageW(hwnd, 0x100, 27, 0)
            user.PostMessageW(hwnd, 0x101, 27, 0)
            time.sleep(.5)

        def check(folder):
            state = storage.read(profile)
            a, b = state['games']
            assert state['selected'] == 0 and a['seconds'] == 1200
            assert Path(a['path']) == folder / 'StarRail.exe'
            assert Path(b['path']) == other / 'StarRail.exe'
            assert (other / 'StarRail.exe').read_bytes() == b'game'
            assert json.loads(albums.read_text('utf8')) == {
                a['path']: [str(folder / '自选相册'), str(external)]}
            assert (external / 'keep.jpg').read_bytes() == b'keep'
            assert all((folder / rel).read_bytes() == content for rel, content in files.items())
            assert not (folder / '.ninix-lock').exists()

        def open_panel(hwnd):
            click(hwnd, *toolbar(hwnd, 'game-settings'))
            shoot(hwnd, 'settings')
            click(hwnd, 664, 416)
            verify_bar(shoot(hwnd, 'preview'))

        def select(proc, hwnd):
            click(hwnd, 664, 416)
            time.sleep(.5)
            if args.mock_dialogs:
                (data / 'fixture-path').write_text(str(parent), encoding='utf8')
            click(hwnd, 364, 482)
            if not args.mock_dialogs:
                choose(proc, parent)
            shoot(hwnd, 'confirm')
            assert not new.exists()

        def exercise(proc, hwnd):
            open_panel(hwnd)
            escape(hwnd)
            check(old)
            select(proc, hwnd)
            # 确认前把一个指向外部相册的联接点放入原目录，必须在写入前拦截。
            link = old / 'junction'
            _winapi.CreateJunction(str(external), str(link))
            try:
                click(hwnd, 829, 516)
                shoot(hwnd, 'junction')
                check(old)
                assert not new.exists()
            finally:
                link.rmdir()
            escape(hwnd)
            select(proc, hwnd)
            click(hwnd, 829, 516)
            shoot(hwnd, 'complete')
            wait(lambda: not old.exists(), '迁移完成后原目录未清理')
            check(new)

        def blocked(_, hwnd):
            open_panel(hwnd)
            shoot(hwnd, 'blocked')
            check(old)
            assert storage.download(profile)['op'] == 'pre'

        with closing(sqlite3.connect(storage.database(profile))) as db, db:
            db.execute("INSERT INTO download_tasks VALUES(?,?,0,1,?,0,'pre','2.0.0',NULL,NULL,NULL,NULL)",
                       (str(old).lower(), 'star_rail', str(old)))
        session([blocked])
        with closing(sqlite3.connect(storage.database(profile))) as db, db:
            db.execute('DELETE FROM download_tasks')
        session([exercise])
        session(['@menu', '114,84', 'delay=.5', 'library', '679,206', 'delay=.5',
                 lambda _, hwnd: verify_bar(shoot(hwnd, 'reopened'))])
        check(new)
        print(f'迁移回归通过，{root.drive} → {parent.drive}')


if __name__ == '__main__':
    main()
