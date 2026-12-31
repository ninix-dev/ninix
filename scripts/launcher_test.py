"""验证独立数据目录的桌面入口与实例转交。--probe 还在临时桌面创建链接，并模拟发行页。"""

import argparse
import json
import os
import re
import shutil
import sqlite3
import subprocess
import tempfile
import time
from contextlib import closing
from pathlib import Path
from types import SimpleNamespace

import storage_fixture as storage
from PIL import Image
from profile_test import protected_fixture
from window_test import capture, click, run, user
from workspace import copy_probe


def build_probe(root):
    source = copy_probe(Path.cwd(), root)
    src = source / 'crates/app/src'

    def replace(file, before, after):
        path = src / file
        code = path.read_text(encoding='utf8')
        assert code.count(before) == 1, before
        path.write_text(code.replace(before, after), encoding='utf8')

    # 不写真实桌面、不访问发布服务，也不打开真实浏览器。
    replace('shortcut.rs', 'dirs::desktop_dir()', 'crate::profile::override_root().map(|p|p.join("desktop"))')
    replace(
        'ui/updates.rs',
        'fn fetch() -> Result<Vec<Release>> {',
        """
fn fetch() -> Result<Vec<Release>> {
    let dir = crate::profile::override_root().unwrap();
    std::fs::write(dir.join("checked"), [])?;
    let current = if dir.join("test-self-update").is_file() { "0.0.0" } else { CURRENT };
    Release::parse(&std::fs::read(dir.join("release.json"))?,current)
}
#[allow(dead_code)]
fn disabled_fetch() -> Result<Vec<Release>> {""",
    )
    replace(
        'ui/updates.rs',
        'cx.open_url(&r.page())',
        'std::fs::write(crate::profile::override_root().unwrap().join("opened"),r.page())?',
    )
    replace(
        'ui/updates.rs',
        'cx.open_url(WEBSITE)',
        'std::fs::write(crate::profile::override_root().unwrap().join("opened"),WEBSITE)?',
    )
    replace(
        'feed/http.rs',
        'pub(crate) fn new(deadline: Instant) -> Result<Self> {',
        'pub(crate) fn new(deadline: Instant) -> Result<Self> { if crate::profile::override_root().is_some_and(|p| !p.join("test-self-update").is_file()) { anyhow::bail!("离线测试"); }',
    )
    target = Path('target/shell-probe-build').resolve()
    subprocess.run(
        ['cargo', 'build', '--release', '--locked', '--offline', '-p', 'ninix', '--target-dir', target],
        cwd=source,
        check=True,
    )
    return target / 'release/ninix.exe'


def wait(condition, reason):
    end = time.monotonic() + 12
    while time.monotonic() < end:
        if condition():
            return
        time.sleep(0.1)
    raise AssertionError(reason)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--probe', action='store_true')
    args = parser.parse_args()
    output = Path('target/launcher-qa').resolve()
    output.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as folder:
        root = Path(folder)
        profile = root / '模拟用户'
        data = storage.data(profile)
        desktop = profile / 'desktop'
        desktop.mkdir()
        exe = root / 'ninix.exe'
        shutil.copyfile(build_probe(root) if args.probe else args.exe, exe)
        env = {**os.environ, 'NINIX_DATA_DIR': str(profile)}
        prefs = data / 'settings.json'
        prefs.write_text('{"offline":true}')
        poster = root / 'poster.png'
        Image.new('RGB', (1184, 668), '#6186ac').save(poster)
        sample = root / 'fixture.rs'
        sample.write_text(
            """#![windows_subsystem = "windows"]
use std::io::Write;
fn main() {
    let path=std::env::current_exe().unwrap().with_file_name("runs");
    std::fs::OpenOptions::new().create(true).append(true).open(&path).unwrap().write_all(b"x").unwrap();
    std::thread::sleep(std::time::Duration::from_secs(3));
}
""",
            encoding='utf8',
        )
        a, b = [root / name / 'NinixDemo.exe' for name in ('副本甲', '副本乙')]
        a.parent.mkdir()
        b.parent.mkdir()
        subprocess.run(['rustc', sample, '-o', a], check=True)
        shutil.copyfile(a, b)
        games = [{'name': '示例游戏', 'path': str(p), 'cover': str(poster)} for p in (a, b)]
        storage.seed(profile, {'games': games})
        checked = profile / 'checked'

        def session(steps, arguments=()):
            run(
                SimpleNamespace(
                    exe=exe,
                    profile=profile,
                    output=output,
                    client=(1184, 668),
                    reference=None,
                    delay=1.4,
                    open=arguments,
                    steps=steps,
                )
            )

        if args.probe:
            session(
                [
                    '@home-game2',
                    '@game-settings',
                    'desktop-link',
                    '914,508',
                    'delay=.8',
                    'created',
                    '886,145',
                    'delay=.3',
                    'before-reset',
                    '824,524',
                    '924,524',
                    'delay=.5',
                    'reset',
                ]
            )
            links = list(desktop.glob('*.lnk'))
            assert len(links) == 1, '未在模拟桌面生成快捷方式'
            # 只读取本轮生成的链接，确认目标和参数，无需使用真实桌面。
            info = subprocess.check_output(
                [
                    'powershell.exe',
                    '-NoProfile',
                    '-NonInteractive',
                    '-Command',
                    (
                        '$link=(New-Object -ComObject WScript.Shell).CreateShortcut($env:NINIX_LINK);'
                        'if($link.TargetPath -ne $env:NINIX_BINARY) {exit 1}; Write-Output $link.Arguments'
                    ),
                ],
                env={**env, 'NINIX_LINK': str(links[0]), 'NINIX_BINARY': str(exe)},
                creationflags=subprocess.CREATE_NO_WINDOW,
            )
            arg = info.decode('ascii').strip()
            assert re.fullmatch('--launch [0-9a-f]{32}', arg)
            launch = arg.split()
            assert not checked.exists()
        else:
            import hashlib

            token = '0123456789abcdef0123456789abcdef'
            name = 'launch-' + hashlib.sha256(str(b).lower().encode()).hexdigest() + '.bin'
            (data / 'credentials' / name).write_bytes(protected_fixture(name, {'shortcut_id': token}))
            launch = ['--launch', token]
        storage.seed(profile, {'games': games, 'selected': 0})
        runs = b.with_name('runs')

        def count(n):
            return runs.exists() and len(runs.read_bytes()) == n

        def finished(n):
            with closing(sqlite3.connect(storage.database(profile))) as db:
                rows = db.execute(
                    'SELECT seconds,finished FROM play_sessions WHERE path_key=?', (str(b).lower(),)
                ).fetchall()
            return len(rows) == n and all(done and seconds >= 2 for seconds, done in rows)

        def forward(*arguments):
            subprocess.run([exe, *arguments], env=env, check=True, timeout=12)

        def verify(n):
            wait(lambda: count(n), '未启动指定安装或重复执行')
            assert not a.with_name('runs').exists()
            assert storage.read(profile)['selected'] == 1

        def cold(proc, hwnd):
            verify(1)
            forward(*launch)
            time.sleep(1.8)
            verify(1)
            wait(lambda: finished(1), '没有记录游玩时间')

        session([cold], launch)

        def handoff(proc, hwnd):
            forward('--launch', 'f' * 32)
            time.sleep(0.4)
            assert count(1)
            forward(*launch)
            verify(2)
            assert proc.poll() is None
            wait(lambda: finished(2), '转交后未计时')
            user.PostMessageW(hwnd, 0x8362, 0, 0)
            wait(lambda: not user.IsWindowVisible(hwnd), '未收进托盘')
            forward()
            wait(lambda: user.IsWindowVisible(hwnd), '重复启动未恢复窗口')
            assert count(2)
            user.PostMessageW(hwnd, 0x8362, 0, 0)
            wait(lambda: not user.IsWindowVisible(hwnd), '未再次收进托盘')
            forward(*launch)
            verify(3)
            wait(lambda: user.IsWindowVisible(hwnd), '托盘启动未恢复')
            assert proc.poll() is None
            wait(lambda: finished(3), '托盘启动未计时')

        session([handoff, 'forwarded'])
        assert count(3)
        with closing(sqlite3.connect(storage.database(profile))) as db, db:
            path = str(b.parent)
            db.execute(
                storage.INSERT_DOWNLOAD + "(?,?,0,0,?,0,'plugin','1.0@fixture',NULL,NULL,NULL,NULL)",
                (path.lower(), 'genshin', path),
            )
        session(['blocked'], launch)
        assert count(3) and storage.download(profile)['op'] == 'plugin'
        # 主程序已替换、版本配置尚未提交。移除任务后重启，离线和快捷方式均受目录标记保护。
        marker = b.parent / '.ninix-update'
        marker.write_text('2.0.0')
        with closing(sqlite3.connect(storage.database(profile))) as db, db:
            db.execute("UPDATE download_tasks SET op='update', target='2.0.0'")
        # 本地示例程序没有产品标识，从下载管理打开该目录的模拟更新任务。
        session(['@home-game2', 'delay=.4', '810,606', 'delay=.45', '945,199', 'delay=.5',
                 'update-detail', '716,400', 'delay=.5',
                 'forgotten', '1045,606', 'delay=.8', 'home-blocked'])
        assert storage.download(profile) is None and marker.is_file() and count(3)
        session(['shortcut-blocked'], launch)
        assert count(3) and marker.is_file()
        # 模拟安装器校验并写回版本后解除保护。暂停的预下载不应阻止启动。
        marker.unlink()
        with closing(sqlite3.connect(storage.database(profile))) as db, db:
            db.execute(
                storage.INSERT_DOWNLOAD + "(?,?,0,1,?,0,'pre','3.0.0',NULL,NULL,NULL,NULL)",
                (path.lower(), 'genshin', path),
            )
        session([lambda *_: verify(4), lambda *_: wait(lambda: finished(4), '恢复后未计时')], launch)
        storage.seed(profile, {'games': games[:1]})
        session(['removed'], launch)
        assert count(4) and not a.with_name('runs').exists()
        assert not checked.exists()
        print('快捷启动、实例转交、计时、移除更新任务后的启动保护、预下载和失效保护通过')
        if args.probe:
            versions(profile, session, output)


def versions(profile, session, output):
    prefs = storage.data(profile) / 'settings.json'
    checked = profile / 'checked'
    opened = profile / 'opened'
    release = profile / 'release.json'
    stable = {
        'tag_name': 'v1.2.0',
        'prerelease': False,
        'draft': False,
        'body': '改进同名游戏的启动体验。\n支持独立检查游戏插件。',
        'html_url': 'https://test.invalid/',
    }
    preview = {**stable, 'tag_name': 'v1.3.0-beta.2', 'prerelease': True}
    release.write_text(json.dumps([preview, stable]))
    session(['@settings', 'settings-offline', '1072,86', 'delay=.4', 'offline'])
    assert not checked.exists()
    prefs.write_text('{"offline":false}')

    def verify_link(hwnd, tag):
        opened.unlink(missing_ok=True)
        click(hwnd, 775, 463)
        wait(opened.is_file, '未获取发行版本下载地址')
        assert opened.read_text() == f'https://github.com/ninix-dev/ninix/releases/tag/{tag}'

    def available(_, hwnd):
        wait(checked.is_file, '未自动检查发行版')
        click(hwnd, 184, 27)
        time.sleep(0.45)
        capture(hwnd).save(output / 'new-release.png')
        verify_link(hwnd, stable['tag_name'])
        click(hwnd, 421, 416)
        wait(lambda: json.loads(prefs.read_text()).get('skip_update_check'), '未保存自动检查开关')
        click(hwnd, 810, 416)
        wait(lambda: json.loads(prefs.read_text()).get('include_prereleases'), '未开启测试版更新')
        verify_link(hwnd, preview['tag_name'])
        capture(hwnd).save(output / 'preview-release.png')

    session(['update-badge', available])
    checked.unlink()

    def manual(_, hwnd):
        assert not checked.exists()
        click(hwnd, 1072, 86)
        wait(checked.is_file, '未发起手动检查')
        time.sleep(0.4)
        verify_link(hwnd, preview['tag_name'])
        click(hwnd, 810, 416)
        wait(lambda: not json.loads(prefs.read_text())['include_prereleases'], '未关闭测试版更新')
        verify_link(hwnd, stable['tag_name'])
        assert json.loads(prefs.read_text())['skip_update_check']

    session(['@settings', 'settings-online', manual])
    checked.unlink()
    release.write_text(json.dumps([preview]))

    def current(_, hwnd):
        assert not checked.exists()
        click(hwnd, 1072, 86)
        wait(checked.is_file, '未重新检查')
        time.sleep(0.4)
        capture(hwnd).save(output / 'current.png')
        opened.unlink()
        click(hwnd, 775, 414)
        wait(opened.is_file, '未获取发行页地址')
        assert opened.read_text() == 'https://ninix.zhenxin.me/#release'

    session(['@settings', current])
    print('离线不请求、启动时检查、正式版与测试版切换、下载地址、偏好保存与手动重查通过')


if __name__ == '__main__':
    main()
