"""用同名模拟安装、受保护的预下载和离线目录，检查全局存储空间与批量清理。"""
from pathlib import Path
from types import SimpleNamespace
import json
import tempfile
import time

from home_download_test import wait_for
import storage_fixture as storage
from window_test import capture, click, run, toolbar, user


def main():
    shots = Path('target/disk-space-qa').resolve()
    shots.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=shots) as tmp, tempfile.TemporaryDirectory() as second:
        root = Path(tmp)
        profile = root / 'profile'
        games = []
        caches = []
        chunks = []
        keep = []
        locations = [(root / '星铁 国服', 'cn'), (Path(second) / '星铁 国际服', 'global'), (root / '预下载', 'cn')]
        for i, (folder, region) in enumerate(locations):
            for directory in ['StarRail_Data/Audio/Chinese', 'StarRail_Data/ScreenShots', 'chunk', '.ninix-parts']:
                (folder / directory).mkdir(parents=True)
            exe = folder / 'StarRail.exe'
            exe.write_bytes(b'game')
            pre = 'predownload=1.0.0,1.1.0,Chinese\n' if i == 2 else ''
            (folder / 'config.ini').write_text(f'game_biz=hkrpg_{region}\ngame_version=1.0.0\n{pre}')
            games.append(dict(name='崩坏：星穹铁道', path=str(exe), seconds=300))
            voice = folder / 'StarRail_Data/Audio/Chinese/audio.pck'
            photo = folder / 'StarRail_Data/ScreenShots/photo.png'
            voice.write_bytes(b'v' * 262144)
            photo.write_bytes(b'p' * 32768)
            base = folder / 'StarRail_Data/game.bin'
            base.write_bytes(b'g' * (1 << (20 + i)))
            keep.extend([voice, photo, exe, base])
            key = '0123456789abcdef' * 2
            chunk = folder / 'chunk' / key
            chunk.write_bytes(b'\x28\xb5\x2f\xfd' + b'x' * 131072)
            chunks.append(chunk)
            if i < 2:
                part = folder / '.ninix-parts' / key
                part.write_bytes(b'w' * (65536 << i))
                caches.append(part)
        games.append(dict(name='原神', path=str(root / '已拔出' / 'YuanShen.exe'), seconds=0))
        storage.seed(profile, dict(games=games))
        (storage.data(profile) / 'settings.json').write_text(json.dumps(dict(offline=True, skip_update_check=True)))

        def shot(hwnd, name):
            user.PostMessageW(hwnd, 0x200, 0, (300 << 16) | 8)
            time.sleep(.55)
            screen = capture(hwnd)
            screen.save(shots / f'{name}.png')
            return screen

        def escape(hwnd):
            user.PostMessageW(hwnd, 0x100, 27, 0)
            user.PostMessageW(hwnd, 0x101, 27, 0)
            time.sleep(.45)

        def open_space(hwnd, compact=False):
            click(hwnd, *toolbar(hwnd, 'menu'))
            time.sleep(.45)
            click(hwnd, 114, 84)
            shot(hwnd, 'library-small' if compact else 'library')
            click(hwnd, 536 if compact else 731, 100)
            time.sleep(1)
            return shot(hwnd, 'compact' if compact else 'overview')

        def buttons(frame, red=False):
            def button(pixel):
                r, g, b = pixel
                return (r > g + 12 and r > b + 3) if red else pixel == (167, 139, 250)
            return [y for y in range(365, 600) if button(frame.getpixel((905, y)))]

        def next_step(hwnd, frame, red=False):
            rows = buttons(frame, red)
            assert len(rows) >= 15, '没有找到确认按钮'
            click(hwnd, 865, rows[len(rows) // 2])
            time.sleep(.5)

        def exercise(_, hwnd):
            screen = open_space(hwnd)
            assert screen.getpixel((1139, 96)) == (167, 139, 250), '没有找到批量清理入口'
            click(hwnd, 293, 201)
            filtered = shot(hwnd, 'filter')
            assert filtered.getpixel((293, 144)) == (167, 139, 250), '磁盘筛选未生效'
            click(hwnd, 293, 201)
            time.sleep(.4)
            click(hwnd, 1094, 100)
            assert buttons(shot(hwnd, 'selection')), '默认未选中可清理的安装'
            # 取消两份安装后无法进入确认。恢复其中一份，再取消有文件的两个类别。
            click(hwnd, 292, 303)
            time.sleep(.2)
            click(hwnd, 292, 378)
            assert not buttons(shot(hwnd, 'none')), '未勾选安装时仍能确认'
            click(hwnd, 292, 303)
            time.sleep(.2)
            click(hwnd, 441, 237)
            time.sleep(.2)
            click(hwnd, 580, 237)
            assert not buttons(shot(hwnd, 'empty-kinds')), '未选中缓存时仍能确认'
            escape(hwnd)
            assert all(p.exists() for p in caches + chunks)
            click(hwnd, 1094, 100)
            selection = shot(hwnd, 'reopened')
            next_step(hwnd, selection)
            shot(hwnd, 'review')
            escape(hwnd)
            assert all(p.exists() for p in caches + chunks)
            next_step(hwnd, shot(hwnd, 'back'))
            confirmed = shot(hwnd, 'confirm')
            # 国际服比国服大，在清理队列中排第一，让第一份失败后验证后续任务仍会执行。
            caches[1].write_bytes(b'changed')
            next_step(hwnd, confirmed, red=True)
            wait_for(lambda: not caches[0].exists(), '未继续清理另一份安装')
            shot(hwnd, 'result')
            assert caches[1].read_bytes() == b'changed'
            assert not chunks[0].exists() and chunks[1].exists() and chunks[2].exists()
            assert all(p.is_file() for p in keep)
            assert not storage.downloads(profile)
            escape(hwnd)
            time.sleep(.8)
            refreshed = shot(hwnd, 'refreshed')
            # 有多行磁盘时安装列表会下移。第一行是预下载安装，第二行是刚才失败的国际服。
            dots = [y for y in range(400, 600) if refreshed.getpixel((128, y)) == (167, 139, 250)]
            if dots:
                for x, name in [(981, 'manage'), (1114, 'uninstall')]:
                    click(hwnd, x, dots[0] - 40)
                    modal = shot(hwnd, name)
                    assert modal.getpixel((1139, 96)) != (167, 139, 250), f'未打开操作预览 {name}'
                    escape(hwnd)
            if dots and dots[-1] - dots[0] > 100:
                click(hwnd, 1050, dots[-1] - 44)
            else:
                click(hwnd, 1094, 100)
            assert buttons(shot(hwnd, 'retry')), '刷新后找不到可重试的安装'
            click(hwnd, 440, 274)
            next_step(hwnd, shot(hwnd, 'partial-only'))
            next_step(hwnd, shot(hwnd, 'partial-review'), red=True)
            wait_for(lambda: not caches[1].exists(), '未能按新清单清理续传残留')
            assert chunks[1].exists() and chunks[2].exists()
            assert all(p.is_file() for p in keep)
            escape(hwnd)
            time.sleep(.6)
            data = storage.read(profile)
            assert data['selected'] == 0
            assert [item['path'] for item in data['games']] == [item['path'] for item in games]

        def compact(_, hwnd):
            frame = open_space(hwnd, True)
            assert frame.getpixel((920, 96)) == (167, 139, 250), '紧凑窗口中找不到批量清理入口'

        for client, step in [((1184, 668), exercise), ((960, 620), compact)]:
            run(SimpleNamespace(exe=Path('target/release/ninix.exe'), profile=profile, output=shots,
                                client=client, reference=None, delay=1.6, open=[], steps=[step]))
        print('磁盘筛选、清理确认、同名安装隔离、失败后继续和刷新通过')


if __name__ == '__main__':
    main()
