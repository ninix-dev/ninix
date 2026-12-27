"""Exercise first run and portable storage in an isolated, offline release copy."""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from workspace import copy_probe
from window_test import choose, window_for, capture, click, user, toolbar, resize_client
import storage_fixture as storage


def wait(check, seconds=12):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if value := check():
            return value
        time.sleep(.1)
    raise AssertionError(f'Timeout waiting for {check}')


@contextmanager
def session(root, *files):
    env = os.environ.copy()
    env.pop('NINIX_DATA_DIR', None)
    proc = subprocess.Popen([root / 'Ninix.exe', *files], env=env, cwd=root)
    try:
        hwnd = wait(lambda: window_for(proc))
        time.sleep(1)
        yield proc, hwnd
    finally:
        if proc.poll() is None and (hwnd := window_for(proc)):
            user.PostMessageW(hwnd, 0x10, 0, 0)
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.terminate()
            proc.wait()
        assert proc.returncode == 0, proc.returncode


def mock_dialog_build(root):
    """Return the test path directly when third-party dialogs replace the native file picker."""
    source = copy_probe(Path.cwd(), root)
    view = source / 'crates/app/src/ui/storage.rs'
    code = view.read_text(encoding='utf-8')
    start = code.index('let receiver = cx.prompt_for_paths(paths(')
    end = code.index('cx.spawn(', start)
    view.write_text(code[:start] + """
        let path = self.lib.dir.with_file_name("fixture-path");
        let selected = std::path::PathBuf::from(std::fs::read_to_string(path)?);
        let receiver = std::future::ready(
            Ok::<_,()>(Ok::<_,()>(Some(vec![selected]))));
        """ + code[end:], encoding='utf-8')
    target = Path('target/shell-probe-build').resolve()
    subprocess.run(['cargo', 'build', '--release', '--locked', '--offline', '-p', 'ninix',
                    '--target-dir', target], cwd=source, check=True)
    return target / 'release/ninix.exe'


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--mock-dialogs', action='store_true')
    parser.add_argument('--portable-only', action='store_true')
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix='storage-qa-', dir=Path('target').resolve()))
    print('Profile', root, flush=True)
    shutil.copyfile(mock_dialog_build(root) if args.mock_dialogs else args.exe, root / 'Ninix.exe')

    def select(proc, hwnd, y, path):
        if args.mock_dialogs:
            (root / 'fixture-path').write_text(str(path), encoding='utf-8')
        click(hwnd, 948, y)
        if not args.mock_dialogs:
            choose(proc, path)
        time.sleep(.45)

    prefs = storage.data(root) / 'settings.json'
    prefs.write_text('{"offline":true}', encoding='utf-8')
    legacy = storage.data(root) / 'library.json'
    legacy.write_bytes(b'legacy fixture')
    sample = Path('samples/demo.json').resolve()
    with session(root, sample) as (proc, first):
        resize_client(first, 1000, 600)
        time.sleep(.45)
        screen = capture(first)
        assert screen.size == (1000, 600)
        screen.save(root / 'first.png')
        # 只复制主程序，缺少下载组件仍应能进入。确认前不创建配置或数据库。
        assert not (root / 'config.ini').exists() and not storage.database(root).exists()
        # 默认位置属于当前用户。先明确切换到临时程序目录，检查第三项高亮后才允许确认。
        click(first, 770, 248)
        user.PostMessageW(first, 0x200, 0, (400 << 16) | 350)
        time.sleep(.55)
        portable = capture(first)
        portable.save(root / 'portable.png')
        # 比较选中框上边缘的蓝色分量，给像素舍入留出余量。
        local, docs, program, custom = (
            max(portable.getpixel((x, y))[2] for y in range(228, 233))
            for x in (568, 669, 770, 871)
        )
        if program < 130 or program < max(local, docs, custom) + 45:
            raise AssertionError('未能确认程序目录已选中，取消测试以保护当前用户目录')
        click(first, 832, 464)
        wait(lambda: (root / 'config.ini').exists())
        wait(lambda: not user.IsWindow(first))
        hwnd = wait(lambda: window_for(proc))
        time.sleep(1.5)
        capture(hwnd).save(root / 'imported.png')
        assert sum(len(a['records']) for a in storage.read(root)['accounts']) == 882
        assert legacy.read_bytes() == b'legacy fixture'
        assert 'data-dir=.' in (root / 'config.ini').read_text()

    def settings(hwnd):
        resize_client(hwnd, 1184, 668)
        time.sleep(.9)
        click(hwnd, *toolbar(hwnd, 'settings'))
        user.PostMessageW(hwnd, 0x200, 0, (520 << 16) | 360)
        time.sleep(.7)

    backups = storage.data(root) / 'backups'
    with session(root, sample) as (proc, hwnd):
        settings(hwnd)
        capture(hwnd).save(root / 'settings.png')
        assert sum(len(a['records']) for a in storage.read(root)['accounts']) == 882
        click(hwnd, 1071, 477)
        backup = wait(lambda: next(backups.glob('*.db'), None))
        time.sleep(.4)
        click(hwnd, 948, 549)
        wait(lambda: json.loads(prefs.read_text('utf-8')).get('cache_limit_gib') == 1)

    if args.portable_only:
        print('First run, restart, import and database backup passed')
        return

    with session(root, Path('samples/beyond.json').resolve()) as (proc, hwnd):
        settings(hwnd)
        assert storage.odes(root) == 6
        select(proc, hwnd, 477, backup)
        capture(hwnd).save(root / 'restore.png')
        click(hwnd, 1060, 557)
        proc.wait(timeout=5)
        assert storage.odes(root) == 0 and len(list(backups.glob('*.db'))) == 2

    # 旧备份没有区服记录。迁移时也要保留后续新增的识别缓存。
    channels = storage.data(root) / 'game-channels.json'
    channels.write_bytes(b'{}')
    journal = storage.data(root) / 'migrations' / 'fixture.jsonl'
    journal.parent.mkdir(exist_ok=True)
    journal.write_bytes(b'{"source":"fixture"}\n')
    target = root / '新位置'
    target.mkdir()
    with session(root) as (proc, hwnd):
        settings(hwnd)
        select(proc, hwnd, 405, target)
        capture(hwnd).save(root / 'move.png')
        click(hwnd, 1060, 557)
        proc.wait(timeout=5)
    with session(root) as (_, hwnd):
        assert str(target) in (root / 'config.ini').read_text(encoding='utf-8')
        assert storage.read(root) == storage.read(target)
        assert (storage.data(target) / channels.name).read_bytes() == channels.read_bytes()
        assert (storage.data(target) / 'migrations' / journal.name).read_bytes() == journal.read_bytes()
        assert not (storage.data(target) / 'library.json').exists()
        assert legacy.read_bytes() == b'legacy fixture'
    print('Portable profile checks passed')


if __name__ == '__main__':
    main()
