"""在独立目录使用已编译的 launcher_test.py --probe 副本，联网验证真实签名包和更新后重启。"""
import argparse
import ctypes as c
from ctypes import wintypes as w
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
import zipfile

import storage_fixture as storage
from launcher_test import wait
from window_test import capture, click, user, window_for

kernel = c.WinDLL('kernel32', use_last_error=True)
kernel.OpenProcess.restype = w.HANDLE
kernel.CloseHandle.argtypes = [w.HANDLE]
kernel.QueryFullProcessImageNameW.argtypes = [w.HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD)]
kernel.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]


def restarted(exe):
    """只识别当前临时路径下的新进程。"""
    found = []

    @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def collect(hwnd, _):
        if not user.IsWindowVisible(hwnd):
            return True
        title = c.create_unicode_buffer(80)
        user.GetWindowTextW(hwnd, title, len(title))
        if title.value != 'Ninix':
            return True
        pid = w.DWORD()
        user.GetWindowThreadProcessId(hwnd, c.byref(pid))
        handle = kernel.OpenProcess(0x101000, False, pid.value)
        if handle:
            path = c.create_unicode_buffer(32768)
            length = w.DWORD(len(path))
            if kernel.QueryFullProcessImageNameW(handle, 0, path, c.byref(length)) and Path(path.value) == exe:
                found.append((hwnd, handle))
                return False
            kernel.CloseHandle(handle)
        return True

    user.EnumWindows(collect, 0)
    return found[0] if found else None


def check(root, manifest, output):
    release = json.loads(manifest.read_text(encoding='utf-8'))[0]
    version = release['tag_name'].removeprefix('v')
    label = f'Ninix-{version}-windows-x64'
    archive = manifest.parent / 'releases' / release['tag_name'] / f'{label}.zip'
    digest = next(a['digest'] for a in release['assets'] if a['name'] == archive.name)
    assert 'sha256:' + sha256(archive.read_bytes()).hexdigest() == digest
    exe = root / 'Ninix.exe'
    shutil.copyfile('target/shell-probe-build/release/ninix.exe', exe)
    (root / 'ninix-install.exe').write_bytes(b'old')
    (root / 'config.ini').write_bytes(b'fixture')
    profile = root / '模拟用户'
    game = root / 'Demo.exe'
    game.touch()
    storage.seed(profile, dict(games=[dict(name='演示游戏', path=str(game), seconds=12345)]))
    (storage.data(profile) / 'settings.json').write_text('{"include_prereleases":true}')
    (profile / 'test-self-update').touch()
    release['body'] = '验证自动下载和更新。' + '\n' + '更新完成后自动重启。'
    (profile / 'release.json').write_text(json.dumps([release]))
    proc = subprocess.Popen([exe], env={**os.environ, 'NINIX_DATA_DIR': str(profile)})
    try:
        wait(lambda: window_for(proc), '未打开测试程序')
        hwnd = window_for(proc)
        time.sleep(1.6)
        assert (profile / 'checked').exists(), '请先重新运行 launcher_test.py --probe'
        click(hwnd, 184, 27)
        time.sleep(.5)
        capture(hwnd).save(output / 'before.png')
        click(hwnd, 782, 463)
        time.sleep(.35)
        if proc.poll() is None:
            capture(hwnd).save(output / 'updating.png')
        deadline = time.monotonic() + 220
        while proc.poll() is None and time.monotonic() < deadline:
            time.sleep(.45)
            if proc.poll() is None:
                capture(hwnd).save(output / 'progress.png')
        assert proc.poll() == 0, '更新未正常退出，请检查 progress.png'
        result = None
        deadline = time.monotonic() + 20
        while not result and time.monotonic() < deadline:
            result = restarted(exe)
            time.sleep(.2)
        assert result, '没有启动新版'
        hwnd, handle = result
        try:
            time.sleep(1.5)
            capture(hwnd).save(output / 'restarted.png')
            with zipfile.ZipFile(archive) as package:
                for name in package.namelist():
                    assert (root / Path(name).relative_to(label)).read_bytes() == package.read(name), name
            assert storage.read(profile)['games'][0]['seconds'] == 12345
            assert (root / 'config.ini').read_bytes() == b'fixture'
            assert not list(root.glob('.ninix-update-*')), '旧程序备份未清理'
            print('真实更新包下载、签名校验、文件替换、自动重启、保留配置和清理备份通过')
        finally:
            user.PostMessageW(hwnd, 0x10, 0, 0)
            assert kernel.WaitForSingleObject(handle, 12000) == 0
            kernel.CloseHandle(handle)
    finally:
        if proc.poll() is None:
            hwnd = window_for(proc)
            if hwnd:
                user.PostMessageW(hwnd, 0x10, 0, 0)
            proc.wait(timeout=15)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('manifest', type=Path)
    args = parser.parse_args()
    output = Path('target/self-update-qa').resolve()
    output.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as scratch:
        check(Path(scratch), args.manifest, output)
