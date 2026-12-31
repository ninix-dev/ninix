"""Exercise the home download flow in a disposable copy with a scripted installer."""
import argparse
import json
import os
from pathlib import Path
import storage_fixture as storage
import shutil
import subprocess
import tempfile
import time
from types import SimpleNamespace

from window_test import capture, click, run, user


# Simulate only the installer's line protocol. Never write to the requested game folder.
WORKER = r'''
use std::{fs, io::{self, Write}, path::Path, sync::mpsc, thread, time::Duration};
fn main() {
    let mut request = String::new();
    io::stdin().read_line(&mut request).unwrap();
    if request.contains(r#""op":"plugininfo""#) {
        fs::write("check.json", request).unwrap();
        println!("{}", r#"{"kind":"info","latest":"3.10.0","local":"3.10.0","pre":"","cached":false,"resume":false,"bytes":131072,"disk":262144,"free":247819927552,"audio":0,"plugin_update":true,"plugin_target":"3.10.0@fixture","plugins":[{"id":"Example","local":"1.0","version":"2.0","bytes":65536},{"id":"Test","local":"1.1","version":"1.1","bytes":65536}]}"#);
        return;
    }
    if request.contains(r#""op":"repairinfo""#) || (request.contains(r#""op":"info""#) && request.contains(r#""fresh":false"#)) {
        let local = if Path::new("current").exists() { "3.10.0" } else { "3.9.0" };
        let plugins = Path::new("plugins").exists();
        let check_hot = request.contains(r#""check_hot":true"#);
        let hot = check_hot && Path::new("hot").exists() && local == "3.10.0" && !plugins;
        if check_hot && Path::new("hot-done").exists() {
            fs::write("rechecked.json", &request).unwrap();
        }
        println!(r#"{{"kind":"info","latest":"3.10.0","local":"{local}","plugin_update":{plugins},"hot_update":{hot},"pre":"","cached":false,"resume":false,"bytes":0,"disk":0,"free":247819927552,"audio":1}}"#);
        fs::write("check.json", request).unwrap();
        return;
    }
    if request.contains(r#""op":"info""#) {
        fs::write("info.json", request).unwrap();
        println!("{}", r#"{"kind":"info","latest":"3.4.0","local":"","pre":"","cached":false,"resume":false,"bytes":91709359931,"disk":93261984001,"free":247819927552,"audio":1}"#);
        return;
    }
    fs::write("request.json", &request).unwrap();
    println!("{}", r#"{"kind":"progress","step":"Downloading","percent":0.125,"speed":14800000,"finished":11463669991,"written":11811160064,"total":91709359931}"#);
    io::stdout().flush().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut cmd = String::new();
        io::stdin().read_line(&mut cmd).unwrap();
        let _ = tx.send(cmd);
    });
    loop {
        if let Ok(cmd) = rx.recv_timeout(Duration::from_millis(50)) {
            assert_eq!(cmd.trim(), "pause");
            fs::write("paused", []).unwrap();
            println!("{}", r#"{"kind":"paused"}"#);
            break;
        }
        if Path::new("finish").exists() {
            if request.contains(r#""op":"hot""#) {
                fs::remove_file("hot").unwrap();
                fs::write("hot-done", []).unwrap();
            }
            let exe = if request.contains(r#""game":"wuwa""#) {
                fs::write("launcherDownloadConfig.json",r#"{"version":"3.4.0","appId":"10003"}"#).unwrap();
                std::env::current_dir().unwrap().join("Wuthering Waves.exe")
            } else {
                std::env::current_dir().unwrap().join("ZenlessZoneZero.exe")
            };
            fs::write(&exe, []).unwrap();
            println!(r#"{{"kind":"done","executable":{:?}}}"#, exe.to_str().unwrap());
            break;
        }
    }
}
'''


def wait_for(condition, label):
    deadline = time.monotonic() + 10
    while not condition():
        if time.monotonic() > deadline:
            raise AssertionError(label)
        time.sleep(.1)
    time.sleep(.4)


def leave(_, hwnd):
    user.PostMessageW(hwnd, 0x200, 0, (310 << 16) | 500)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--kuro', action='store_true', help='只验证鸣潮安装和更新')
    parser.add_argument('--output', type=Path, default=Path('target/home-download-qa'))
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=Path('target').resolve()) as scratch:
        root = Path(scratch)
        exe = root / 'ninix.exe'
        try:
            os.link(args.exe.resolve(), exe)
        except OSError:
            shutil.copyfile(args.exe, exe)
        worker = root
        source = worker / 'fixture.rs'
        source.write_text(WORKER, encoding='utf-8')
        subprocess.run(['rustc', source, '-o', worker / 'ninix-install.exe'], check=True)
        profile = root / 'profile'
        profile.mkdir()

        games = []
        for name, filename in [('原神', 'YuanShen.exe'), ('崩坏：星穹铁道', 'StarRail.exe')]:
            path = profile / filename
            path.touch()
            games.append(dict(name=name, path=str(path), seconds=0, last_played=None))
        storage.seed(profile, dict(games=games, selected=0, accounts=[], wallpaper=None))
        modes = {g['path']: 'Picture' for g in games}
        modes[str(worker / 'ZenlessZoneZero.exe')] = 'Picture'
        (storage.data(profile) / 'settings.json').write_text(json.dumps(dict(mute_game_notifications=True, modes=modes, preview_modes={'zenless':'Picture'})), encoding='utf-8')

        def options(_, hwnd):
            wait_for((worker / 'info.json').is_file, 'No version request')
            request = json.loads((worker / 'info.json').read_text())
            assert request['biz'] == 'nap_cn' and request['fresh'] and request['audio'] == 1
            assert storage.download(profile) is None
            shot = capture(hwnd)
            shot.save(args.output / 'options.png')
            # Locate the primary action below the size estimate.
            ys = [y for y in range(400, 550) if shot.getpixel((841, y)) == (167, 139, 250)]
            assert len(ys) > 15, 'Install confirmation button missing'
            click(hwnd, 810, ys[len(ys) // 2])

        def transfer(_, hwnd):
            request = worker / 'request.json'
            wait_for(request.is_file, 'No install request')
            sent = json.loads(request.read_text())
            assert sent['op'] == 'install' and sent['target'] == '3.4.0'
            row = storage.download(profile)
            assert row['game'] == 'zenless' and row['queued'] == 1
            assert row['disk_bytes'] == 93261984001
            assert len(storage.read(profile)['games']) == 2
            request.unlink()
            shot = capture(hwnd)
            shot.save(args.output / 'transfer.png')
            # An eighth of the ring spans 45 degrees from the top clockwise.
            arc = [(x, y) for y in range(590, 622) for x in range(900, 1000)
                   if max(abs(a - b) for a, b in zip(shot.getpixel((x, y)), (167, 139, 250))) < 6]
            assert len(arc) >= 5, ('Missing progress arc', arc)
            xs, ys = zip(*arc)
            assert 7 <= max(xs) - min(xs) <= 13 and 2 <= max(ys) - min(ys) <= 7, arc

        def paused(_, hwnd):
            wait_for((worker / 'paused').is_file, 'Pause command not received')
            assert storage.download(profile) is not None
            capture(hwnd).save(args.output / 'paused.png')

        def complete(_, hwnd):
            (worker / 'finish').touch()
            wait_for(lambda: storage.download(profile) is None and len(storage.read(profile)['games']) == 3,
                     'Install did not finish')
            state = storage.read(profile)
            assert state['selected'] == 2 and state['games'][2]['name'] == '绝区零'
            time.sleep(.6)
            capture(hwnd).save(args.output / 'installed.png')

        def session(steps):
            run(SimpleNamespace(exe=exe, profile=profile, output=args.output,
                                client=(1184, 668), reference=None, delay=2, open=[], steps=steps))

        if args.kuro:
            settings = storage.data(profile) / 'settings.json'
            modes[str(worker / 'Wuthering Waves.exe')] = 'Picture'
            settings.write_text(json.dumps(dict(mute_game_notifications=True, modes=modes, preview_modes={'wuwa': 'Picture'})), encoding='utf8')

            def kuro_confirm(op):
                fresh = op == 'install'

                def check(_, hwnd):
                    result = worker / ('info.json' if fresh else 'check.json')
                    wait_for(result.is_file, '未收到鸣潮版本请求')
                    query = json.loads(result.read_text())
                    assert query['biz'] == 'wuwa_cn' and query['fresh'] == fresh and query['audio'] == 0
                    assert not storage.downloads(profile)
                    shot = capture(hwnd)
                    shot.save(args.output / f'kuro-{op}.png')
                    rows = [y for y in range(350, 540) if shot.getpixel((841, y)) == (167, 139, 250)]
                    assert len(rows) > 12, '未找到鸣潮任务确认按钮'
                    click(hwnd, 810, rows[len(rows) // 2])
                    request = worker / 'request.json'
                    wait_for(request.is_file, '未收到鸣潮下载请求')
                    sent = json.loads(request.read_text())
                    task = storage.download(profile)
                    assert sent['op'] == task['op'] == op and sent['game'] == task['game'] == 'wuwa'
                    assert sent['target'] == ('3.4.0' if fresh else '3.10.0')
                    assert len(storage.read(profile)['games']) == (2 if fresh else 3)
                    (worker / 'finish').touch()
                    wait_for(lambda: not storage.downloads(profile), '鸣潮任务未完成')
                    state = storage.read(profile)
                    assert len(state['games']) == 3 and state['selected'] == 2
                    assert state['games'][2]['name'] == '鸣潮'
                    (worker / 'finish').unlink()
                    request.unlink()
                return check

            session(['@home-add2', '@catalog7', 'delay=1', '1045,606', leave, 'delay=.7', kuro_confirm('install')])
            session(['delay=1', 'kuro-update-home', '1045,606', leave, 'delay=.7', kuro_confirm('update')])
            print('鸣潮安装、完成入库和更新检查通过')
            return

        session(['delay=1', 'home', '@home-add2', '@catalog3', 'delay=3', 'preview', '1045,606', leave, options,
                 leave, transfer, '@home-game1', 'delay=1', 'background',
                 '800,606', leave, 'delay=.55', 'task-list', '892,198', leave, paused,
                 '946,198', leave, 'delay=.35', 'details', '40,450', leave])
        # The saved library index still points at Genshin. The new install must
        # remain selectable after restarting the launcher.
        assert storage.read(profile)['selected'] == 0
        session(['@home-add2', '@catalog3', 'delay=1', 'restored', '930,606', leave, transfer, complete])
        # 已安装游戏的后台探测不创建任务。主按钮只打开更新确认，不应启动空白测试文件。
        (worker / 'finish').unlink()
        (worker / 'request.json').unlink(missing_ok=True)
        (profile / 'config.ini').write_text('[General]\ngame_biz=hk4e_cn\n', encoding='utf8')
        storage.seed(profile, dict(games=games[:1]))
        def checked(_, hwnd):
            wait_for((worker / 'check.json').is_file, '没有版本检查')
            assert storage.download(profile) is None
            assert not (worker / 'request.json').exists()
            (worker / 'check.json').unlink()
            time.sleep(.35)

        def confirm(operation):
            def check(_, hwnd):
                assert storage.download(profile) is None
                result = worker / 'check.json'
                wait_for(result.is_file, '未显示确认页')
                expected = 'info' if operation in ('update', 'hot') else operation + 'info'
                query = json.loads(result.read_text())
                assert query['op'] == expected
                if operation == 'hot':
                    assert query['check_hot'] and not query['fresh']
                    assert not (worker / 'request.json').exists()
                shot = capture(hwnd)
                shot.save(args.output / f'{operation}-confirm.png')
                rows = [y for y in range(350, 540) if shot.getpixel((841, y)) == (167, 139, 250)]
                assert len(rows) > 12, '未发现确认按钮'
                if operation == 'repair':
                    # 已装中文不可取消，日语可额外勾选。
                    click(hwnd, 416, 328)
                    click(hwnd, 544, 328)
                    time.sleep(.25)
                    assert storage.download(profile) is None
                click(hwnd, 810, rows[len(rows) // 2])
                wait_for((worker / 'request.json').is_file, '未收到安装器请求')
                task = storage.download(profile)
                target = '3.10.0@fixture' if operation == 'plugin' else '3.10.0'
                assert task['op'] == operation and task['target'] == target
                if operation == 'plugin':
                    assert task['audio'] == 0 and not task['fresh']
                    return
                if operation == 'repair':
                    assert task['audio'] == 5
                if operation == 'hot':
                    sent = json.loads((worker / 'request.json').read_text())
                    assert sent['op'] == 'hot' and sent['biz'] == 'hk4e_cn' and not sent['fresh']
                (worker / 'finish').touch()
                wait_for(lambda: storage.download(profile) is None, '任务未完成')
                assert len(storage.read(profile)['games']) == 1
                for name in ('finish', 'request.json', 'check.json'):
                    (worker / name).unlink(missing_ok=True)
            return check

        session([checked, 'update-home', '1045,606', 'delay=.7', confirm('update')])
        (worker / 'current').touch()
        session([checked, '@game-settings', 'repair-settings', '798,447', 'delay=.7', confirm('repair')])
        # 游戏主版本相同时，手动检查和首页入口都只显示确认页。
        (worker / 'plugins').touch()
        (worker / 'paused').unlink(missing_ok=True)

        def manual(_, hwnd):
            result = worker / 'check.json'
            wait_for(result.is_file, '未收到插件检查请求')
            assert json.loads(result.read_text())['op'] == 'plugininfo'
            assert storage.download(profile) is None and not (worker / 'request.json').exists()
            result.unlink()

        def finish_plugin(_, hwnd):
            sent = worker / 'request.json'
            wait_for(sent.is_file, '插件没有恢复下载')
            job = json.loads(sent.read_text())
            assert job['op'] == 'plugin' and job['target'] == '3.10.0@fixture'
            (worker / 'finish').touch()
            wait_for(lambda: storage.download(profile) is None, '插件任务未完成')
            assert len(storage.read(profile)['games']) == 1

        session([checked, '@game-settings', 'plugins-settings', '675,447', 'delay=.7', manual])
        session([checked, 'plugin-home', '1045,606', 'delay=.7', confirm('plugin'),
                 '930,606', leave, paused])
        (worker / 'request.json').unlink()
        session(['plugin-restored', '930,606', leave, finish_plugin])

        # 默认检查热更新。手动关闭后重启仍关闭，重新开启立即复查，确认后才写入任务。
        for name in ('finish', 'plugins', 'request.json', 'check.json'):
            (worker / name).unlink(missing_ok=True)
        (worker / 'hot').touch()

        def hot_checked(enabled):
            def check(_, hwnd):
                result = worker / 'check.json'
                wait_for(result.is_file, '未收到版本请求')
                query = json.loads(result.read_text())
                assert query['op'] == 'info' and query.get('check_hot', False) == enabled, query
                prefs = json.loads((storage.data(profile) / 'settings.json').read_text('utf-8'))
                assert prefs.get('hot_update_checks', {}).get(games[0]['path'], True) == enabled
                checked(_, hwnd)
            return check

        def hot_finished(_, hwnd):
            wait_for((worker / 'rechecked.json').is_file, '热更新完成后未重新检查')
            assert storage.download(profile) is None and not (worker / 'request.json').exists()
            assert not (worker / 'hot').exists()
            (worker / 'check.json').unlink(missing_ok=True)

        session([hot_checked(True), '@game-settings', 'hot-settings', '860,532', leave,
                 hot_checked(False), 'hot-disabled'])
        session([hot_checked(False), '@game-settings', '860,532', leave,
                 hot_checked(True), 'hot-enabled'])
        session([hot_checked(True), 'hot-home', '1045,606', 'delay=.7', confirm('hot'),
                 hot_finished, 'hot-current'])
    print('Home download checks passed')


if __name__ == '__main__':
    main()
