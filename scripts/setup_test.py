"""用独立应用标识和离线数据，验证安装窗口、托盘退出、取消更新和同名副本隔离。"""
from contextlib import contextmanager
import ctypes
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
import tomllib
from unittest.mock import patch
from uuid import uuid4
import winreg

import package
import storage_fixture as storage
from self_update_test import kernel, restarted
from storage_test import wait
from window_test import capture, click, user, window_for


def offline(profile, tray=False):
    (storage.data(profile) / 'settings.json').write_text(json.dumps(dict(offline=True, close_to_tray=tray)))
    return {**os.environ, 'NINIX_DATA_DIR': str(profile)}


@contextmanager
def launcher(exe, profile, tray):
    process = subprocess.Popen([exe], env=offline(profile, tray))
    hwnd = None
    try:
        hwnd = wait(lambda: window_for(process))
        time.sleep(.7)
        if tray:
            user.PostMessageW(hwnd, 0x10, 0, 0)
            wait(lambda: not user.IsWindowVisible(hwnd))
        yield process
    finally:
        if process.poll() is None:
            if hwnd:
                user.PostMessageW(hwnd, 0x10, 0x4e495855 if tray else 0, 0)
            try:
                process.wait(timeout=6)
            except subprocess.TimeoutExpired:
                process.terminate()
                process.wait()


@contextmanager
def dialog(setup, root, target, *, cancelled=False):
    # 只查找本次安装包在指定临时目录解压出的界面进程。
    temp = root / 'temp'
    temp.mkdir(exist_ok=True)
    env = dict(offline(root / '安装测试'), TEMP=str(temp), TMP=str(temp))
    proc = subprocess.Popen(f'"{setup}" /D={target}', env=env)
    hwnd = handle = None
    try:
        def find():
            assert proc.poll() is None, f'安装程序提前退出 {proc.returncode}'
            for path in temp.rglob('NinixSetup.exe'):
                if result := restarted(path):
                    return result
        hwnd, handle = wait(find)
        time.sleep(.75)
        assert capture(hwnd).size == (1000, 600)
        yield hwnd
    finally:
        if hwnd and user.IsWindow(hwnd):
            user.PostMessageW(hwnd, 0x10, 0, 0)
        if handle:
            kernel.CloseHandle(handle)
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.terminate()
            proc.wait()
    assert proc.returncode == int(cancelled), proc.returncode


def check(root, output):
    version = tomllib.loads(Path('Cargo.toml').read_text(encoding='utf8'))['workspace']['package']['version']
    bundle = root / '便携版'
    bundle.mkdir()
    for name in ('Ninix.exe', 'ninix-install.exe'):
        shutil.copyfile(Path('target/release') / name, bundle / name)
    marker = bundle / 'README.md'
    marker.write_bytes(b'new')
    setup = package.build_setup(bundle, [p.relative_to(bundle) for p in bundle.iterdir()], version)
    target = root / '临时 安装目录' / 'Ninix'
    installed = target / marker.name
    exe = target / 'Ninix.exe'
    main = (830, 421)
    with dialog(setup, root, target, cancelled=True) as hwnd:
        click(hwnd, 695, 421)
    assert not target.exists()
    with dialog(setup, root, target) as hwnd:
        capture(hwnd).save(output / 'install.png')
        assert not target.exists()
        click(hwnd, *main)
        wait(lambda: installed.is_file() and installed.read_bytes() == b'new')
        wait((target / 'Uninstall.exe').is_file)
        time.sleep(.8)
        capture(hwnd).save(output / 'installed.png')
        click(hwnd, 695, 358)
        wait(lambda: not user.IsWindow(hwnd))
    assert (target / 'Uninstall.exe').is_file()
    assert not (target / 'config.ini').exists()
    installed.write_bytes(b'old')
    # 模拟从旧版更新，确认路径来自独立卸载项。
    key = rf'Software\Microsoft\Windows\CurrentVersion\Uninstall\{package.APP_ID}'
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key, 0, winreg.KEY_WRITE | winreg.KEY_WOW64_64KEY) as entry:
        winreg.SetValueEx(entry, 'DisplayVersion', 0, winreg.REG_SZ, '0.1.0-beta.2')
    profile = root / '模拟账号'
    with launcher(bundle / 'Ninix.exe', root / '便携数据', False) as other, launcher(exe, profile, True) as app:
        assert subprocess.run([setup, '/S'], timeout=15).returncode == 4
        assert app.poll() is None and installed.read_bytes() == b'old'
        with dialog(setup, root, root / '另一目录') as hwnd:
            capture(hwnd).save(output / 'update.png')
            click(hwnd, *main)
            time.sleep(.7)
            capture(hwnd).save(output / 'confirm.png')
            assert app.poll() is None and installed.read_bytes() == b'old'
            click(hwnd, 680, 380)
            time.sleep(.5)
            capture(hwnd).save(output / 'declined.png')
            assert app.poll() is None and installed.read_bytes() == b'old'
            click(hwnd, *main)
            time.sleep(.65)
            assert app.poll() is None and installed.read_bytes() == b'old'
            click(hwnd, 830, 380)
            assert app.wait(timeout=8) == 0
            wait(lambda: installed.read_bytes() == b'new')
            time.sleep(1)
            capture(hwnd).save(output / 'updated.png')
            assert other.poll() is None
            click(hwnd, 830, 358)
            launched, handle = wait(lambda: restarted(exe))
            try:
                wait(lambda: not user.IsWindow(hwnd))
                assert not (root / '另一目录').exists()
            finally:
                user.PostMessageW(launched, 0x10, 0, 0)
                assert kernel.WaitForSingleObject(handle, 10000) == 0
                kernel.CloseHandle(handle)
        assert json.loads((storage.data(profile) / 'settings.json').read_text())['close_to_tray']
    print('安装、静默保护、取消、托盘退出、更新及便携实例隔离通过')


def main():
    output = Path('target/setup-qa').resolve()
    output.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as temp, patch.object(package, 'APP_ID', f'Ninix-Test-{uuid4().hex}'):
        programs = ctypes.create_unicode_buffer(260)
        assert ctypes.windll.shell32.SHGetFolderPathW(None, 2, None, 0, programs) == 0
        shortcut = Path(programs.value) / f'{package.APP_ID}.lnk'
        key = rf'Software\Microsoft\Windows\CurrentVersion\Uninstall\{package.APP_ID}'
        try:
            check(Path(temp), output)
        finally:
            shortcut.unlink(missing_ok=True)
            try:
                winreg.DeleteKeyEx(winreg.HKEY_CURRENT_USER, key)
            except FileNotFoundError:
                pass


if __name__ == '__main__':
    main()
