"""检查正式战绩组件的预热、首次打开和取消。只走本机管道，不传账号、不导航。"""
import argparse
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import time


def visible(pid):
    user = c.WinDLL('user32')
    found = False

    @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def collect(hwnd, _):
        nonlocal found
        owner = w.DWORD()
        user.GetWindowThreadProcessId(hwnd, c.byref(owner))
        if owner.value == pid and user.IsWindowVisible(hwnd):
            name = c.create_unicode_buffer(80)
            user.GetClassNameW(hwnd, name, len(name))
            found = found or name.value == 'WinUIDesktopWin32WindowClass'
        return True

    user.EnumWindows(collect, 0)
    return found


def check(exe, folder, open_window):
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith('WEBVIEW2_')}
    env['WEBVIEW2_USER_DATA_FOLDER'] = folder
    with subprocess.Popen([exe], cwd=exe.parent, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, env=env) as proc:
        try:
            time.sleep(1.5)
            assert proc.poll() is None and not visible(proc.pid), '预热时应保持隐藏'
            if open_window:
                start = time.monotonic()
                proc.stdin.write(b'open\n')
                proc.stdin.flush()
                while not visible(proc.pid):
                    assert proc.poll() is None and time.monotonic() - start < 10, '未显示战绩窗口'
                    time.sleep(.01)
                print(f'等待设备信息前已显示窗口，用时 {(time.monotonic() - start) * 1000:.0f} ms')
            # 关闭输入管道，模拟释放预热进程或在发送账号资料前取消。
            data, _ = proc.communicate(b'profile\n' if open_window else b'', timeout=10)
            assert proc.returncode == 0, f'正常取消时退出码为 {proc.returncode}'
            if open_window:
                profile = json.loads(data)
                assert profile['app_name'] == 'bbs_cn' and profile['platform'] == '2'
                assert profile['bbs_device_id'] and json.loads(profile['ext_fields'])['model']
            else:
                assert not data
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, default=Path('target/release/records/Ninix.Records.exe'))
    component = parser.parse_args().exe.resolve(strict=True)
    with TemporaryDirectory(prefix='ninix-records-') as directory:
        check(component, directory, False)
        check(component, directory, True)
    print('战绩组件预热、首次打开和取消检查通过')
