"""只在临时目录中检查卸载和仅从游戏库移除，不启动任何游戏。"""
from contextlib import closing
import _winapi
import json
from pathlib import Path
import sqlite3
import tempfile
import time
from types import SimpleNamespace

import storage_fixture as storage
from window_test import capture, click, run, toolbar, user


def main():
    shots = Path('target/uninstall-qa').resolve()
    shots.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=shots) as tmp:
        root = Path(tmp)
        profile = root / 'profile'
        games = []
        for folder, region in [('甲', 'cn'), ('乙', 'global')]:
            game = root / folder
            resources = game / 'StarRail_Data'
            resources.mkdir(parents=True)
            (resources / 'main.bin').write_bytes(b'resources')
            (game / 'StarRail.exe').write_bytes(b'fixture')
            (game / 'config.ini').write_text(f'game_biz=hkrpg_{region}\ngame_version=1.0.0')
            games.append(dict(name='崩坏：星穹铁道', path=str(game / 'StarRail.exe'), seconds=1200))
        a, b = root / '甲', root / '乙'
        custom = a / 'StarRail_Data/自选相册'
        photos = [a / 'StarRail_Data/ScreenShots/a.png', custom / 'b.jpg', a / 'notes.txt']
        for path in photos:
            path.parent.mkdir(exist_ok=True)
            path.write_bytes(b'keep')
        storage.seed(profile, dict(games=games))
        data = storage.data(profile)
        (data / 'settings.json').write_text('{"offline":true}')
        (data / 'screenshot-folders.json').write_text(json.dumps({games[0]['path']: [str(custom)]}))

        def session(steps):
            run(SimpleNamespace(exe=Path('target/release/ninix.exe'), profile=profile, output=shots,
                                client=(1184, 668), reference=None, delay=1.4, open=[], steps=steps))

        def shoot(hwnd, name):
            user.PostMessageW(hwnd, 0x200, 0, (310 << 16) | 8)
            time.sleep(.5)
            capture(hwnd).save(shots / (name + '.png'))

        def paths():
            return [Path(g['path']) for g in storage.read(profile)['games']]

        def esc(hwnd):
            user.PostMessageW(hwnd, 0x100, 27, 0)
            user.PostMessageW(hwnd, 0x101, 27, 0)
            time.sleep(.4)

        def review(hwnd):
            click(hwnd, *toolbar(hwnd, 'game-settings'))
            shoot(hwnd, 'settings')
            click(hwnd, 841, 194)
            shoot(hwnd, 'confirm')

        def confirm(hwnd):
            # 路径换行时确认按钮会向下移动，选取两种布局都能点击的位置。
            click(hwnd, 756, 500)

        def exercise(_, hwnd):
            review(hwnd)
            esc(hwnd)
            shoot(hwnd, 'cancelled')
            assert paths() == [a / 'StarRail.exe', b / 'StarRail.exe']
            assert (a / 'StarRail_Data/main.bin').read_bytes() == b'resources'
            click(hwnd, 841, 194)
            shoot(hwnd, 'reopened')
            # 在预览之后、确认之前换入一个指向目录外的联接点，复查必须在删除前失败。
            outside = root / 'outside'
            outside.mkdir()
            (outside / 'keep.bin').write_bytes(b'keep')
            link = a / 'StarRail_Data/link'
            _winapi.CreateJunction(str(outside), str(link))
            confirm(hwnd)
            shoot(hwnd, 'junction')
            assert (outside / 'keep.bin').read_bytes() == b'keep'
            assert (a / 'StarRail_Data/main.bin').read_bytes() == b'resources'
            assert len(paths()) == 2
            link.rmdir()
            esc(hwnd)
            click(hwnd, 841, 194)
            time.sleep(.5)
            confirm(hwnd)
            shoot(hwnd, 'uninstalled')
            assert paths() == [b / 'StarRail.exe']
            assert not (a / 'StarRail.exe').exists() and not (a / 'config.ini').exists()
            assert not (a / 'StarRail_Data/main.bin').exists()
            assert all(p.read_bytes() == b'keep' for p in photos)

        def remove_only(_, hwnd):
            click(hwnd, 1114, 215)
            shoot(hwnd, 'remove-only')
            click(hwnd, 835, 227)
            shoot(hwnd, 'library-uninstall')
            click(hwnd, 734, 182)
            time.sleep(.4)
            click(hwnd, 756, 450)
            shoot(hwnd, 'empty')
            assert not paths()
            assert (b / 'StarRail.exe').read_bytes() == b'fixture'
            assert (b / 'StarRail_Data/main.bin').read_bytes() == b'resources'

        with closing(sqlite3.connect(storage.database(profile))) as db, db:
            db.execute("INSERT INTO download_tasks VALUES(?,?,0,1,?,0,'pre','2.0.0',NULL,NULL,NULL,NULL)",
                       (str(a).lower(), 'star_rail', str(a)))

        def blocked(_, hwnd):
            review(hwnd)
            confirm(hwnd)
            shoot(hwnd, 'blocked')
            assert (a / 'StarRail.exe').exists() and len(paths()) == 2
            assert storage.download(profile)['op'] == 'pre'

        session([blocked])
        with closing(sqlite3.connect(storage.database(profile))) as db, db:
            db.execute('DELETE FROM download_tasks')
        session([exercise])
        session(['@menu', '114,84', 'delay=.5', 'library', remove_only])
        assert not paths()
        print('暂停任务拦截、取消、联接点拦截、卸载、截图保护、同名安装隔离和仅移除通过')


if __name__ == '__main__':
    main()
