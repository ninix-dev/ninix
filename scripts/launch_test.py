"""点击启动器的「开始游戏」按钮，只运行短时本地测试程序。"""
import argparse
import json
import shutil
import subprocess
import time
from pathlib import Path
from tempfile import mkdtemp
from types import SimpleNamespace

from PIL import Image, ImageChops
from window_test import click, run, capture, user
from workspace import copy_probe


def shell_probe(source, scratch):
    """构建测试版，在不触发 UAC 的情况下模拟嵌套的 Win32 消息循环。"""
    root = copy_probe(source, scratch)
    store = root / 'crates/app/src/store.rs'
    code = store.read_text(encoding='utf-8')
    before = 'match command.current_dir(dir).stdin(stdin).spawn() {'
    assert code.count(before) == 1
    # 模拟 Windows 外壳扩展等待响应时在调用线程分发消息的行为。测试程序不请求提权。
    probe = '''if path.file_name().is_some_and(|s| s == "mock.exe") {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            std::fs::write(dir.join("shell-probe"), b"entered")?;
            // 等待一秒，留出重复点击和视频采样的时间。
            let until = Instant::now() + Duration::from_secs(1);
            while Instant::now() < until {
                let mut msg = MSG::default();
                unsafe {
                    if PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            return Self::shell_open(path, dir, None);
        }
        '''
    store.write_text(code.replace(before, probe + before), encoding='utf-8')
    # 显式指定构建目录，避免共享的 CARGO_TARGET_DIR 混入测试版产物。
    target = Path('target/shell-probe-build').resolve()
    subprocess.run(['cargo', 'build', '--release', '--locked', '--offline', '-p', 'ninix',
                    '--target-dir', target], cwd=root, check=True)
    return Path(shutil.copyfile(target / 'release/ninix.exe', scratch / 'probe.exe'))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--video', type=Path)
    parser.add_argument('--repeat', type=int, default=2)
    parser.add_argument('--shell-probe', type=Path, metavar='SOURCE',
                        help='Build a disposable copy of SOURCE for the nested message loop regression')
    args = parser.parse_args()
    if args.shell_probe and not args.video:
        parser.error('--shell-probe requires --video to exercise the active GPUI callback')
    base = Path('target').resolve()
    base.mkdir(exist_ok=True)
    profile = Path(mkdtemp(prefix='launch-qa-', dir=base))
    print('Profile', profile, flush=True)
    if args.shell_probe:
        args.exe = shell_probe(args.shell_probe.resolve(), profile)
    fixture = profile / '本地 游戏'
    fixture.mkdir()
    helper = fixture / 'mock.exe'
    src = fixture / 'fixture.rs'
    src.write_text('''#![windows_subsystem = "windows"]
fn main() {
    let id = std::process::id();
    std::fs::write(format!("started-{id}"), b"start").unwrap();
    let ms = if std::path::Path::new("inspect-timer").exists() { 7850 } else { 1850 };
    std::thread::sleep(std::time::Duration::from_millis(ms));
    std::fs::write(format!("stopped-{id}"), b"stop").unwrap();
}
''', encoding='utf-8')
    subprocess.run(['rustc', src, '-o', helper], check=True)
    game = dict(name='测试游戏', path=str(helper), seconds=621120, last_played=None)
    if args.video:
        game['cover'] = str(args.video.resolve(strict=True))
    else:
        poster = profile / 'background.png'
        Image.new('RGB', (1184, 668), '#91b6e4').save(poster)
        game['cover'] = str(poster)
    library = profile / 'library.json'
    library.write_text(json.dumps(dict(games=[game], selected=0, accounts=[], wallpaper=None)), encoding='utf-8')
    (profile / 'appearance.json').write_text('{"offline":true}', encoding='utf-8')

    def exercise(proc, hwnd):
        width, height = capture(hwnd).size
        # 点击启动按钮主区域的中心，避开右侧宽 44 像素的齿轮按钮。
        launch = (width - 40 - 44 - (180 - 44) // 2, height - 40 - 22)
        sample = (width // 4, height // 3, 3 * width // 4, 2 * height // 3)

        def inspect_timer():
            # 只比较计时数字，避免动态背景干扰判断。
            def hover(name, x, y):
                user.PostMessageW(hwnd, 0x200, 0, (y << 16) | x)
                time.sleep(.3)
                frame = capture(hwnd)
                frame.save(profile / 'screens' / (name + '.png'))
                return frame

            def digits(shot):
                region = shot.crop((width-170, height-74, width-100, height-50))
                return region.convert('L').point(lambda v: 255 if v >= 145 else 0)

            pid = next(fixture.glob('started-*')).name.split('-')[1]
            print('Expected process label', helper.name, f'({pid})', flush=True)
            away = hover('running-away', 550, 180)
            first = hover('running-hover', *launch)
            gear = hover('running-gear', width - 62, height - 62)
            if not args.video:
                box = (width-260, height-150, width, height-86)
                diff = ImageChops.difference(away.crop(box), first.crop(box))
                assert diff.getbbox() == (30, 19, 230, 62), ('Process hint geometry', diff.getbbox())
                assert first.crop(box).tobytes() == gear.crop(box).tobytes(), 'Hint missing on gear'
            click(hwnd, width-62, height-62)
            time.sleep(.4)
            capture(hwnd).save(profile / 'screens/running-settings.png')
            click(hwnd, 27, 83)
            time.sleep(.4)
            time.sleep(max(0, 5.2 - (time.time() - next(fixture.glob('started-*')).stat().st_mtime)))
            later = hover('running-five', *launch)
            assert digits(first).getbbox() and digits(later).getbbox(), 'Missing running timer'
            assert ImageChops.difference(digits(first), digits(later)).getbbox(), 'Frozen running timer'
            hidden = hover('running-hidden', 550, 180)
            if not args.video:
                assert hidden.crop(box).tobytes() == away.crop(box).tobytes(), 'Stale process hint'
                total = (width-350, height-84, width-232, height-40)
                assert hidden.crop(total).tobytes() == away.crop(total).tobytes(), 'Cumulative time changed early'

        def check_video(stage):
            if not args.video:
                return
            first = capture(hwnd).crop(sample).tobytes()
            time.sleep(.35)
            assert first != capture(hwnd).crop(sample).tobytes(), f'Video stopped {stage}'

        check_video('before launch')
        # 正常启动后，临时修改文件名来模拟程序丢失，再恢复原名并在同一窗口重试。
        for attempt in range(1, args.repeat + 2):
            previous = json.loads(library.read_text('utf-8'))['games'][0]
            if attempt == 1:
                (fixture / 'inspect-timer').touch()
            if attempt == args.repeat + 1:
                unavailable = helper.rename(fixture / 'unavailable.exe')
                click(hwnd, *launch)
                time.sleep(.4)
                assert proc.poll() is None, 'Crashed on missing path'
                capture(hwnd).save(profile / 'screens/missing.png')
                check_video('after failed launch')
                assert json.loads(library.read_text('utf-8'))['games'][0] == previous
                assert len(list(fixture.glob('started-*'))) == attempt - 1
                unavailable.rename(helper)
                print('Retrying after missing path', flush=True)
            click(hwnd, *launch)
            if args.shell_probe:
                marker = fixture / 'shell-probe'
                deadline = time.monotonic() + 2
                while not marker.exists() and proc.poll() is None and time.monotonic() < deadline:
                    time.sleep(.02)
                assert marker.exists(), 'Probe was not executed'
                marker.rename(fixture / f'pending-{attempt}')
                click(hwnd, *launch)
                check_video('while waiting for Windows')
                assert len(list(fixture.glob('started-*'))) == attempt - 1, 'Missed pending state'
            deadline = time.monotonic() + 4
            while proc.poll() is None and len(list(fixture.glob('started-*'))) < attempt and time.monotonic() < deadline:
                time.sleep(.04)
            assert proc.poll() is None, f'Launcher exited on click: {proc.returncode:#x}'
            assert len(list(fixture.glob('started-*'))) == attempt, 'Did not start fixture'
            click(hwnd, *launch)
            check_video('while the game was running')
            if attempt == 1:
                inspect_timer()
                (fixture / 'inspect-timer').rename(fixture / 'inspected')
            assert len(list(fixture.glob('stopped-*'))) == attempt - 1, 'Missed running state'
            until = time.monotonic() + 6
            while time.monotonic() < until and proc.poll() is None:
                saved = json.loads(library.read_text('utf-8'))['games'][0]
                if len(list(fixture.glob('stopped-*'))) == attempt and saved['seconds'] >= previous['seconds'] + 2:
                    break
                time.sleep(.1)
            assert proc.poll() is None, 'Launcher exited while tracking process'
            assert len(list(fixture.glob('stopped-*'))) == attempt, 'Fixture did not exit'
            assert saved['last_played'] and saved['seconds'] >= previous['seconds'] + 2
            if attempt == 1:
                assert 7 <= saved['seconds'] - previous['seconds'] <= 9, 'Session counted incorrectly'
                time.sleep(.3)
                restored = capture(hwnd)
                restored.save(profile / 'screens/restored.png')
                if not args.video:
                    area = (width-220, height-84, width-40, height-40)
                    with Image.open(profile / 'screens/home.png') as initial:
                        assert initial.crop(area).tobytes() == restored.crop(area).tobytes(), 'Launch button did not return'
            assert len(list(fixture.glob('started-*'))) == attempt
            print('Launch', attempt, 'seconds recorded', saved['seconds'], flush=True)
            if args.video:
                time.sleep(.65)
                check_video('after game exit')

    run(SimpleNamespace(exe=args.exe, profile=profile, output=profile / 'screens', reference=None,
                        size=None, delay=1.6, steps=['home', exercise, '27,127', 'album'], open=[]))
    print('Launch checks passed')


if __name__ == '__main__':
    main()
