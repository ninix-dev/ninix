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
from window_test import toolbar, click, run, capture, user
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
    parser.add_argument('--pulls', type=int, default=0, help='加入模拟抽卡记录并测量启动时的窗口消息延迟')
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
    accounts = []
    if args.pulls:
        pull = dict(pool='301', name='普通武器', time='2026-01-01 12:00:00', item_type='武器',
                    raw_pool='301', item_id='11111', gacha_id='1', count='1', name_is_fallback=False,
                    rank=3, raw_rank='3')
        records = [dict(pull, id=str(i + 1)) for i in range(args.pulls)]
        accounts.append(dict(id='genshin:demo', game='genshin', uid='demo', uid_is_number=False,
                             timezone=8, lang='zh-cn', records=records))
    library.write_text(json.dumps(dict(games=[game], selected=0, accounts=accounts, wallpaper=None),
                                  ensure_ascii=False, separators=(',', ':')), encoding='utf-8')
    (profile / 'appearance.json').write_text('{"offline":true}', encoding='utf-8')

    def wait_for_background(_, hwnd):
        if args.video:
            return
        # 限制 CPU 后，测试图片可能晚于窗口首帧。只比较同一张背景上的控件。
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            if capture(hwnd).getpixel((540, 190)) == (145, 182, 228):
                return
            time.sleep(.15)
        raise AssertionError('Test background did not load')

    def exercise(proc, hwnd):
        width, height = capture(hwnd).size
        # 首页启动键与齿轮共用右下方的 188 × 44 圆角按钮。
        right = width - 40
        launch = (right - 112, height - 62)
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
                region = shot.crop((right-155, height-74, right-68, height-50))
                return region.convert('L').point(lambda v: 255 if v >= 145 else 0)

            pid = next(fixture.glob('started-*')).name.split('-')[1]
            print('Expected process label', helper.name, f'({pid})', flush=True)
            away = hover('running-away', 550, 180)
            first = hover('running-hover', *launch)
            edge = hover('running-edge', right - 54, height - 62)
            if not args.video:
                box = (right-260, height-203, right, height-140)
                diff = ImageChops.difference(away.crop(box), first.crop(box))
                assert diff.getbbox() == (30, 10, 230, 53), ('Process hint geometry', diff.getbbox())
                assert first.crop(box).tobytes() == edge.crop(box).tobytes(), 'Hint missing at timer edge'
            click(hwnd, *toolbar(hwnd, 'game-settings'))
            time.sleep(.45)
            per_game = capture(hwnd)
            per_game.save(profile / 'screens/running-game-settings.png')
            if not args.video:
                assert ImageChops.difference(away.crop(sample), per_game.crop(sample)).getbbox(), 'Game settings did not open'
            user.PostMessageW(hwnd, 0x100, 27, 0)
            user.PostMessageW(hwnd, 0x101, 27, 0)
            time.sleep(.3)
            click(hwnd, *toolbar(hwnd, 'settings'))
            time.sleep(.4)
            capture(hwnd).save(profile / 'screens/running-settings.png')
            click(hwnd, *toolbar(hwnd, 'home'))
            time.sleep(.4)
            time.sleep(max(0, 5.2 - (time.time() - next(fixture.glob('started-*')).stat().st_mtime)))
            later = hover('running-five', *launch)
            assert digits(first).getbbox() and digits(later).getbbox(), 'Missing running timer'
            assert ImageChops.difference(digits(first), digits(later)).getbbox(), 'Frozen running timer'
            hidden = hover('running-hidden', 550, 180)
            if not args.video:
                assert hidden.crop(box).tobytes() == away.crop(box).tobytes(), 'Stale process hint'
                total = (right-286, height-80, right-203, height-44)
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
            if args.pulls:
                # 从松开鼠标起采样，避免 click 的末尾等待跳过最初的存档。
                pos = (launch[1] << 16) | launch[0]
                for message, key in [(0x200, 0), (0x201, 1)]:
                    user.PostMessageW(hwnd, message, key, pos)
                    time.sleep(.04)
                user.PostMessageW(hwnd, 0x202, 0, pos)
                worst = 0
                until = time.perf_counter() + .6
                while time.perf_counter() < until:
                    start = time.perf_counter_ns()
                    if not user.SendMessageTimeoutW(hwnd, 0, 0, 0, 2, 1000, None):
                        raise RuntimeError('Window unresponsive')
                    worst = max(worst, time.perf_counter_ns() - start)
                    time.sleep(.001)
                print(f'{args.pulls} pulls, launch WM_NULL max {worst / 1e6:.2f} ms', flush=True)
            else:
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
                    area = (right-188, height-84, right, height-40)
                    with Image.open(profile / 'screens/home.png') as initial:
                        assert initial.crop(area).tobytes() == restored.crop(area).tobytes(), 'Launch button did not return'
            assert len(list(fixture.glob('started-*'))) == attempt
            print('Launch', attempt, 'seconds recorded', saved['seconds'], flush=True)
            if args.video:
                time.sleep(.65)
                check_video('after game exit')

    run(SimpleNamespace(exe=args.exe, profile=profile, output=profile / 'screens', reference=None,
                        size=None, delay=1.6, steps=[wait_for_background, 'home', exercise, '@album', 'album'], open=[]))
    assert json.loads(library.read_text('utf-8'))['accounts'] == accounts
    print('Launch checks passed')


if __name__ == '__main__':
    main()
