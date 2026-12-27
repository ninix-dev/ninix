"""用离线的临时安装验证清理预览、二次确认和缓存保护。"""
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import tempfile
import time
from types import SimpleNamespace

import storage_fixture as storage
from home_download_test import wait_for
from window_test import capture, click, run, toolbar, user


def main():
    shots = Path('target/cleanup-qa').resolve()
    shots.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=shots) as tmp:
        root = Path(tmp)
        game = root / '模拟游戏'
        profile = root / 'profile'
        exe = game / 'StarRail.exe'
        for directory in ['StarRail_Data', 'chunk', 'ldiff', '.ninix-parts', '相册']:
            (game / directory).mkdir(parents=True)
        exe.write_bytes(b'game')
        config = game / 'config.ini'
        settings = '[General]\ngame_biz=hkrpg_cn\ngame_version=1.2.0\nchannel=1\nsub_channel=1\n'
        config.write_text(settings)
        asset = '0123456789abcdef' * 2
        patch = game / 'ldiff' / asset
        chunk = game / 'chunk' / asset
        part = game / '.ninix-parts' / asset
        patch.write_bytes(b'HDIFF13&zstd\0' + b'x' * 1024 * 1024)
        chunk.write_bytes(b'\x28\xb5\x2f\xfd' + b'y' * 512 * 1024)
        part.write_bytes(b'z' * 256 * 1024)
        keep = [game / 'ldiff/user.zip', game / 'chunk/random.part', game / 'StarRail_Data/game.pck',
                game / '相册' / f'.ninix-{asset}-{asset}.part']
        for path in keep:
            path.write_bytes(b'keep')
        storage.seed(profile, dict(games=[dict(name='崩坏：星穹铁道', path=str(exe), seconds=60)]))
        data = storage.data(profile)
        (data / 'settings.json').write_text(json.dumps(dict(offline=True, skip_update_check=True)))
        (data / 'screenshot-folders.json').write_text(json.dumps({str(exe): [str(game / '相册')]}))

        def session(step):
            run(SimpleNamespace(exe=Path('target/release/ninix.exe'), profile=profile, output=shots,
                                client=(1184, 668), reference=None, delay=1.6, open=[], steps=[step]))

        def shot(hwnd, name):
            user.PostMessageW(hwnd, 0x200, 0, (310 << 16) | 8)
            time.sleep(.55)
            screen = capture(hwnd)
            screen.save(shots / f'{name}.png')
            return screen

        def panel(hwnd):
            click(hwnd, *toolbar(hwnd, 'game-settings'))
            time.sleep(.6)
            click(hwnd, 664, 416)
            time.sleep(.7)
            shot(hwnd, 'storage')
            click(hwnd, 659, 482)
            time.sleep(.5)

        def review(hwnd, name):
            screen = shot(hwnd, name)
            rows = [y for y in range(385, 550) if screen.getpixel((874, y)) == (167, 139, 250)]
            assert len(rows) > 15, '未找到清理所选按钮'
            click(hwnd, 830, rows[len(rows) // 2])
            time.sleep(.45)

        def clean(_, hwnd):
            panel(hwnd)
            shot(hwnd, 'preview')
            click(hwnd, 537, 345)
            review(hwnd, 'selected')
            shot(hwnd, 'confirm')
            assert patch.exists() and chunk.exists() and part.exists()
            click(hwnd, 735, 462)
            review(hwnd, 'back')
            assert patch.exists() and chunk.exists() and part.exists()
            click(hwnd, 826, 462)
            wait_for(lambda: not patch.exists() and not part.exists(), '所选缓存未清理')
            shot(hwnd, 'cleaned')
            assert chunk.exists() and config.read_text() == settings
            assert all(path.read_bytes() == b'keep' for path in keep)
            assert storage.download(profile) is None

        session(clean)
        print('分类选择、返回、二次确认、清理后刷新和自定义相册保护通过')

        def protect(_, hwnd):
            panel(hwnd)
            screen = shot(hwnd, 'protected')
            assert not any(screen.getpixel((874, y)) == (167, 139, 250) for y in range(385, 550))
            assert chunk.exists() and exe.read_bytes() == b'game'

        config.write_text(settings + 'predownload=1.2.0,1.3.0,Chinese\n')
        session(protect)
        print('有效预下载无可清理项，原文件保留')

        config.write_text(settings)
        with closing(sqlite3.connect(storage.database(profile))) as db, db:
            db.execute("INSERT INTO download_tasks VALUES(?,?,0,1,?,0,'pre','1.3.0',NULL,NULL,NULL,NULL)",
                       (str(game).lower(), 'star_rail', str(game)))

        def blocked(_, hwnd):
            panel(hwnd)
            screen = shot(hwnd, 'blocked')
            assert not any(screen.getpixel((874, y)) == (167, 139, 250) for y in range(385, 550))
            assert storage.download(profile)['op'] == 'pre' and chunk.exists()

        session(blocked)
        print('暂停的预下载任务仍然阻止资源清理')


if __name__ == '__main__':
    main()
