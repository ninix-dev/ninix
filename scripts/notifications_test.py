"""使用临时游戏库和模拟安装器检查后台查询、托盘回调与通知设置。"""
import json
import shutil
import subprocess
import time
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace

import storage_fixture as storage
from home_download_test import wait_for
from PIL import Image
from update_center_test import WORKER
from window_test import capture, click, run, user


def main():
    shots = Path('target/notifications-qa').resolve()
    shots.mkdir(exist_ok=True)
    with TemporaryDirectory(dir=shots) as temp:
        root = Path(temp)
        exe = root / 'ninix.exe'
        shutil.copyfile('target/release/ninix.exe', exe)
        source = root / 'worker.rs'
        source.write_text(WORKER, encoding='utf8')
        subprocess.run(['rustc', '--edition=2024', source, '-o', root / 'ninix-install.exe'], check=True)
        poster = root / 'cover.png'
        Image.new('RGB', (1184, 668), '#305270').save(poster)
        games = [{'name': '本地游戏', 'path': str(root / 'mock.exe'), 'cover': str(poster)}]
        for key in ('cn', 'os', 'pre1', 'hot', 'fail'):
            folder = root / f'uc-{key}'
            folder.mkdir()
            hot = key == 'hot'
            path = folder / ('YuanShen.exe' if hot else 'StarRail.exe')
            path.touch()
            biz = 'hk4e_cn' if hot else ('hkrpg_global' if key == 'os' else 'hkrpg_cn')
            (folder / 'config.ini').write_text(f'game_biz={biz}\ngame_version=3.8.0\n')
            games.append({'name': '原神' if hot else '崩坏：星穹铁道', 'path': str(path)})
        profile = root / 'profile'
        storage.seed(profile, {'games': games})
        settings = storage.data(profile) / 'settings.json'
        settings.write_text('{"skip_update_check":true,"mute_game_notifications":true}', encoding='utf8')

        def prefs():
            return json.loads(settings.read_text(encoding='utf8'))

        def notices():
            return [n for w in prefs().get('game_updates', {}).values()
                    for n in w.get('notices', []) if n['active']]

        def session(check, delay=1.8):
            run(SimpleNamespace(exe=exe, profile=profile, output=shots, client=(1184, 668),
                                reference=None, delay=delay, steps=[check], open=[]))
            assert storage.read(profile)['selected'] == 0 and not storage.downloads(profile)
            assert not list(root.glob('*.run'))

        def press(hwnd, x, y):
            click(hwnd, x, y)
            time.sleep(.48)

        def count(key):
            log = root / f'uc-{key}.info'
            return len(log.read_text().splitlines()) if log.exists() else 0

        def hidden(_, hwnd):
            # 只向当前临时进程的主窗口发送托盘消息，避免在真实桌面弹出测试通知。
            user.PostMessageW(hwnd, 0x8362, 0, 0)
            wait_for(lambda: not user.IsWindowVisible(hwnd), '未收进托盘')
            wait_for(lambda: len(notices()) == 4 and count('fail') == 1, '隐藏时没有检查全库')
            assert all(n['unread'] for n in notices())
            assert sorted(n['kind'] for n in notices()) == ['game', 'game', 'hot', 'preload']
            assert not user.IsWindowVisible(hwnd) and not storage.downloads(profile)
            # WM_APP + 0x361，NIN_BALLOONUSERCLICK。
            user.PostMessageW(hwnd, 0x8361, 1, 1029)
            wait_for(lambda: user.IsWindowVisible(hwnd) and count('fail') == 2, '系统通知未打开更新中心')
            capture(hwnd).save(shots / 'from-tray.png')
            press(hwnd, 954, 90)
            capture(hwnd).save(shots / 'badges.png')
            press(hwnd, 1063, 26)
            user.PostMessageW(hwnd, 0x200, 0, (312 << 16) | 180)
            time.sleep(.3)
            capture(hwnd).save(shots / 'inbox.png')
            press(hwnd, 913, 202)
            wait_for(lambda: count('os') == 3 and count('fail') >= 3, '查看单条通知没有重新检查')
            assert sum(n['unread'] for n in notices()) == 3, '查看一条通知不应清空全部未读'
            press(hwnd, 954, 90)
            press(hwnd, 1063, 26)
            press(hwnd, 915, 130)
            assert len(notices()) == 4 and not any(n['unread'] for n in notices()), '全部已读没有保存'
            press(hwnd, 390, 130)
            capture(hwnd).save(shots / 'settings.png')
            press(hwnd, 920, 349)
            assert prefs()['game_updates'][games[1]['path']]['disabled']
            press(hwnd, 783, 191)
            assert prefs()['game_check_hours'] == 3
            press(hwnd, 926, 239)
            assert not prefs()['mute_game_notifications']
            press(hwnd, 926, 239)
            assert prefs()['mute_game_notifications']
            capture(hwnd).save(shots / 'saved.png')

        session(hidden, .18)
        assert count('cn') == count('os') == 3

        def restart(_, hwnd):
            wait_for(lambda: count('os') == 4 and count('hot') == 4, '重启后未按设置检查')
            assert count('cn') == 3 and count('os') == 4
            assert len(notices()) == 3 and not any(n['unread'] for n in notices())
            press(hwnd, 1063, 26)
            capture(hwnd).save(shots / 'restart.png')
            press(hwnd, 913, 202)
            wait_for(lambda: count('cn') == 4, '从通知打开更新中心未手动检查停用的安装')
            capture(hwnd).save(shots / 'review.png')

        session(restart)
        (root / 'hold').touch()

        def cancel(_, hwnd):
            wait_for(lambda: len(list(root.glob('*.hold'))) == 3, '在途查询数异常')
            press(hwnd, 1063, 26)
            press(hwnd, 390, 130)
            press(hwnd, 640, 191)
            assert prefs()['game_check_hours'] == 0
            wait_for(lambda: len(list(root.glob('*.cancel'))) == 3, '停用后仍在检查')

        session(cancel)
        for signal in root.glob('*.hold'):
            signal.unlink()

        def inactive(_, hwnd):
            assert not list(root.glob('*.hold'))

        session(inactive)
        settings.write_text(json.dumps({**prefs(), 'offline': True, 'game_check_hours': 1}), encoding='utf8')
        session(inactive)
    print('托盘后台检查、通知点击、已读和重启去重、按安装开关、检查周期、取消、离线与任务隔离通过')


if __name__ == '__main__':
    main()
