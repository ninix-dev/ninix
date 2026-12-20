"""Exercise the home download flow in a disposable copy with a scripted installer."""
import argparse
import json
import os
from pathlib import Path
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
    if request.contains(r#""op":"info""#) {
        fs::write("info.json", request).unwrap();
        println!("{}", r#"{"kind":"info","latest":"3.4.0","local":"","pre":"","cached":false,"resume":false,"bytes":91709359931,"disk":93261984001,"free":247819927552,"audio":1}"#);
        return;
    }
    fs::write("request.json", request).unwrap();
    println!("{}", r#"{"kind":"progress","step":"Downloading","percent":0.125,"speed":14800000,"finished":11463669991,"total":91709359931}"#);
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
            let exe = std::env::current_dir().unwrap().join("ZenlessZoneZero.exe");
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
        worker = root / 'installer'
        worker.mkdir()
        source = worker / 'fixture.rs'
        source.write_text(WORKER, encoding='utf-8')
        subprocess.run(['rustc', source, '-o', worker / 'Ninix.Install.exe'], check=True)
        profile = root / 'profile'
        profile.mkdir()
        library = profile / 'library.json'
        task = profile / 'download.json'
        games = []
        for name, filename in [('原神', 'YuanShen.exe'), ('崩坏：星穹铁道', 'StarRail.exe')]:
            path = profile / filename
            path.touch()
            games.append(dict(name=name, path=str(path), seconds=0, last_played=None))
        library.write_text(json.dumps(dict(games=games, selected=0, accounts=[], wallpaper=None)), encoding='utf-8')
        modes = {g['path']: 'Picture' for g in games}
        modes[str(worker / 'ZenlessZoneZero.exe')] = 'Picture'
        (profile / 'appearance.json').write_text(json.dumps(dict(modes=modes)), encoding='utf-8')

        def options(_, hwnd):
            wait_for((worker / 'info.json').is_file, 'No version request')
            request = json.loads((worker / 'info.json').read_text())
            assert request['biz'] == 'nap_cn' and request['fresh'] and request['audio'] == 1
            assert not task.exists()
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
            assert json.loads(task.read_text())['game'] == 'zenless'
            assert len(json.loads(library.read_text())['games']) == 2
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
            assert task.is_file()
            capture(hwnd).save(args.output / 'paused.png')

        def complete(_, hwnd):
            (worker / 'finish').touch()
            wait_for(lambda: not task.exists() and len(json.loads(library.read_text())['games']) == 3,
                     'Install did not finish')
            state = json.loads(library.read_text())
            assert state['selected'] == 2 and state['games'][2]['name'] == '绝区零'
            time.sleep(.6)
            capture(hwnd).save(args.output / 'installed.png')

        def session(steps):
            run(SimpleNamespace(exe=exe, profile=profile, output=args.output,
                                client=(1184, 668), reference=None, delay=2, open=[], steps=steps))

        session(['delay=1', 'home', '@home-game3', 'delay=3', 'preview', '1045,606', leave, options,
                 leave, transfer, '@home-game1', 'delay=1', 'background',
                 '800,606', leave, 'delay=.55', 'return', '930,606', leave, paused,
                 '1122,606', leave, 'delay=.35', 'details', '40,450', leave])
        # The saved library index still points at Genshin. The new install must
        # remain selectable after restarting the launcher.
        assert json.loads(library.read_text())['selected'] == 0
        session(['@home-game3', 'delay=1', 'restored', '930,606', leave, transfer, complete])
    print('Home download checks passed')


if __name__ == '__main__':
    main()
