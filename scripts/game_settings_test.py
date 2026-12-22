"""在隔离目录用短时虚构程序检查两页设置、重启和托盘恢复。"""
import ctypes as c
from ctypes import wintypes as w
import json
import subprocess
import tempfile
import time
from pathlib import Path
from types import SimpleNamespace

from PIL import Image, ImageChops, ImageStat
import storage_fixture as storage
from window_test import capture, click, run, user


def wait(check):
    end = time.monotonic() + 8
    while time.monotonic() < end:
        if check():
            return
        time.sleep(.1)
    raise AssertionError('等待窗口或启动结果超时')


def main():
    output = Path('target/settings-qa').resolve()
    output.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as tmp:
        profile = Path(tmp)
        folder = profile / '模拟游戏'
        folder.mkdir()
        helper = folder / 'YuanShen.exe'
        source = profile / 'fixture.rs'
        source.write_text(r'''#![windows_subsystem = "windows"]
fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a|a == "-popupwindow")
        && args.windows(2).any(|a| a == ["-screen-width", "1920"])
        && args.windows(2).any(|a| a == ["-screen-height", "1080"]) {
        std::fs::write("ok", []).unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(1600));
}
''', encoding='utf8')
        subprocess.run(['rustc', source, '-o', helper], check=True)
        poster = profile / 'poster.png'
        Image.new('RGB', (1184, 668), '#6186ac').save(poster)
        storage.seed(profile, dict(games=[dict(name='原神', path=str(helper), cover=str(poster))]))
        (storage.data(profile) / 'settings.json').write_text('{"offline":true}')

        def session(steps, client=(1184, 668)):
            run(SimpleNamespace(exe=Path('target/release/ninix.exe'), profile=profile,
                                output=output, client=client, reference=None, delay=1, open=[], steps=steps))

        def restore(proc, hwnd):
            wait(lambda: not user.IsWindowVisible(hwnd))
            assert proc.poll() is None
            wait((folder / 'ok').is_file)
            # 模拟 Explorer 的托盘单击通知，只发送给本次创建的测试窗口。
            user.PostMessageW(hwnd, 0x8361, 1, 0x202)
            wait(lambda: user.IsWindowVisible(hwnd))
            time.sleep(2.5)
            assert storage.read(profile)['games'][0]['seconds'] >= 1

        session(['@game-settings', 'overview', '715,115', 'launch', '872,230',
                 '809,115', 'display', '906,230', '506,350', '959,553', 'saved'])
        prefs, = (storage.data(profile) / 'credentials').glob('launch-*.bin')
        saved = prefs.read_bytes()
        # 小窗口展开自定义分辨率和 HDR 亮度后直接关闭，确认未改写已保存的偏好。
        session(['@game-settings', 'compact', '710,91', 'compact-display', '394,372',
                 '853,371', '603,415', 'delay=.4', 'compact-custom', '882,91'], (960, 620))
        with Image.open(output / 'compact-display.png') as before, Image.open(output / 'compact-custom.png') as after:
            diff = ImageChops.difference(before, after)
            for box in [(79, 399, 400, 447), (506, 433, 877, 488)]:
                assert max(ImageStat.Stat(diff.crop(box)).mean) > 2, '自定义分辨率或亮度控件未展开'
        assert prefs.read_bytes() == saved, '关闭弹窗时保存了草稿'
        session(['1045,606', restore])

        def close_to_tray(proc, hwnd):
            capture(hwnd).save(output / 'tray.png')
            prefs = storage.data(profile) / 'settings.json'
            click(hwnd, 451, 477)
            wait(lambda: json.loads(prefs.read_text(encoding='utf8')).get('close_to_tray'))
            user.PostMessageW(hwnd, 0x10, 0, 0)
            wait(lambda: not user.IsWindowVisible(hwnd))
            assert proc.poll() is None
            user.PostMessageW(hwnd, 0x8361, 1, 0x202)
            wait(lambda: user.IsWindowVisible(hwnd))
            # 恢复后切换回退出模式，确保正常的关闭路径仍可用。
            click(hwnd, 390, 477)
            wait(lambda: not json.loads(prefs.read_text(encoding='utf8')).get('close_to_tray'))
            # 即使默认行为为退出，「立即隐藏」也应能临时收进托盘。
            click(hwnd, 551, 477)
            wait(lambda: not user.IsWindowVisible(hwnd))
            user.PostMessageW(hwnd, 0x8361, 1, 0x202)
            wait(lambda: user.IsWindowVisible(hwnd))
            assert not json.loads(prefs.read_text(encoding='utf8')).get('close_to_tray')

        session(['@settings', 'delay=.6', close_to_tray])

        def exit_from_menu(proc, hwnd):
            user.PostMessageW(hwnd, 0x10, 0, 0)
            wait(lambda: not user.IsWindowVisible(hwnd))
            assert proc.poll() is None
            # 只查找测试窗口所属线程的菜单，避免向其他应用发送输入。
            thread = user.GetWindowThreadProcessId(hwnd, None)
            menus = []
            @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
            def collect(window, _):
                name = c.create_unicode_buffer(32)
                user.GetClassNameW(window, name, len(name))
                if name.value == '#32768' and user.IsWindowVisible(window):
                    menus.append(window)
                return True

            user.PostMessageW(hwnd, 0x8361, 1, 0x205)
            wait(lambda: user.EnumThreadWindows(thread, collect, 0) and menus)
            menu = user.SendMessageW(menus[0], 0x1e1, 0, 0)
            label = c.create_unicode_buffer(32)
            user.GetMenuStringW(menu, 2, label, len(label), 0x400)
            assert label.value == '退出 Ninix'
            # 没有高亮项时按上键选中最后一项，确认高亮后再按回车。
            for _ in range(3):
                state = user.GetMenuState(menu, 2, 0x400)
                assert state >= 0, '系统菜单已被关闭'
                key = 0x0d if state & 128 else 0x26
                user.PostMessageW(hwnd, 0x100, key, 1)
                user.PostMessageW(hwnd, 0x101, key, 0xc0000001)
                if key == 0x0d:
                    break
                time.sleep(.05)
            assert proc.wait(timeout=5) == 0

        (storage.data(profile) / 'settings.json').write_text('{"offline":true,"close_to_tray":true}')
        session([exit_from_menu])
    print('游戏设置、启动选项与托盘恢复通过')


if __name__ == '__main__':
    main()
