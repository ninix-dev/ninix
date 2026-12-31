"""用模拟安装器验证下载排队、空间不足、暂停、拖动和重启，不写入真实游戏目录。"""
import json
import shutil
import sqlite3
import subprocess
import time
from contextlib import closing
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace

import storage_fixture as storage
from home_download_test import wait_for
from PIL import Image
from rail_sort_test import drag
from window_test import capture, click, run

WORKER = r"""
use std::{fs, io::{self,Write}, path::Path, sync::mpsc, thread, time::Duration};
fn main() {
    let mut request = String::new();
    io::stdin().read_line(&mut request).unwrap();
    let id = ["first", "second", "third", "fourth"].into_iter()
        .find(|s| request.contains(s)).unwrap();
    fs::write(format!("{id}.start"), &request).unwrap();
    if id == "fourth" {
        println!("{}", r#"{"kind":"error","message":"磁盘空间不足","required":9000000000000}"#);
        return;
    }
    fs::write(format!("{id}.active"), []).unwrap();
    println!("{}", r#"{"kind":"progress","step":"Downloading","percent":0.25,"speed":524288,"finished":1048576,"total":4194304}"#);
    io::stdout().flush().unwrap();
    let (tx,rx) = mpsc::channel();
    thread::spawn(move || {
        let mut line=String::new();
        let _=io::stdin().read_line(&mut line);
        let _=tx.send(());
    });
    let finish = format!("{id}.finish");
    while !Path::new(&finish).exists() {
        if rx.recv_timeout(Duration::from_millis(30)).is_ok() {break;}
    }
    fs::remove_file(format!("{id}.active")).unwrap();
    if id == "first" && Path::new(&finish).exists() {
        println!("{}",r#"{"kind":"error","message":"模拟连接中断"}"#);
    } else if Path::new(&finish).exists() {
        println!("{}",r#"{"kind":"done","executable":"fixture.exe"}"#);
    } else {
        println!("{}",r#"{"kind":"paused"}"#);
    }
}
"""


def main():
    shots = Path("target/queue-qa").resolve()
    shots.mkdir(exist_ok=True)
    with TemporaryDirectory(dir=shots) as tmp:
        root = Path(tmp)
        exe = root / 'ninix.exe'
        shutil.copyfile('target/release/ninix.exe', exe)
        source = root / 'worker.rs'
        source.write_text(WORKER, encoding='utf8')
        subprocess.run(['rustc', '--edition=2024', source, '-o', root / 'ninix-install.exe'], check=True)
        profile = root / 'profile'
        poster = root / 'poster.png'
        Image.new('RGB', (1184, 668), '#305270').save(poster)
        storage.seed(profile, {"games": [{"name": '测试', "path": str(root / 'mock.exe'), "cover": str(poster)}]})
        settings = storage.data(profile) / 'settings.json'
        settings.write_text('{"downloads":{"parallel":2}}', encoding='utf8')
        with closing(sqlite3.connect(storage.database(profile))) as db, db:
            for idx, name in enumerate(['first', 'second', 'third', 'fourth']):
                path = str(root / name)
                db.execute("""INSERT INTO download_tasks
                    (path_key,game,global,audio,path,fresh,op,target,position,queued,disk_bytes)
                    VALUES(?,'star_rail',0,1,?,0,'pre','1.0',?,?,?)""",
                           (path.lower(), path, idx, name != 'third', 9000000000000 if name == 'second' else 4194304))

        def check_queue(expected):
            actual = [(Path(row['path']).name, row['queued']) for row in storage.downloads(profile)]
            assert actual == expected, actual

        def active(*names):
            wait_for(lambda: {p.stem for p in root.glob('*.active')} == set(names), f'运行中的任务应为 {names}')

        def session(exercise):
            run(SimpleNamespace(exe=exe, profile=profile, output=shots, client=(1184, 668),
                                reference=None, delay=1.5, steps=['800,606', 'delay=.45', exercise], open=[]))

        def sort(_, hwnd):
            capture(hwnd).save(shots / 'initial.png')
            assert not list(root.glob('*.start'))
            click(hwnd, 284, 124)
            time.sleep(.4)
            assert json.loads(settings.read_text())['downloads']['parallel'] == 1
            drag(hwnd, (239, 390), (239, 198))
            capture(hwnd).save(shots / 'sorted.png')
            check_queue([('third', 0), ('first', 1), ('second', 1), ('fourth', 1)])

        def exercise(_, hwnd):
            check_queue([('third', 0), ('first', 1), ('second', 1), ('fourth', 1)])
            assert not list(root.glob('*.start'))
            click(hwnd, 681, 124)
            active('first')
            assert not (root / 'third.start').exists() and not (root / 'fourth.start').exists()
            click(hwnd, 911, 124)
            time.sleep(.4)
            active('first')
            capture(hwnd).save(shots / 'waiting.png')
            click(hwnd, 802, 124)
            active()
            check_queue([('third', 0), ('first', 0), ('second', 0), ('fourth', 0)])
            click(hwnd, 911, 124)
            active('third')
            (root / 'third.finish').touch()
            active('first')
            (root / 'first.finish').touch()
            wait_for((root / 'fourth.start').exists, '空间不足拦住了后续任务')
            active()
            assert not (root / 'second.start').exists()
            check_queue([('first', 0), ('second', 1), ('fourth', 1)])
            capture(hwnd).save(shots / 'space.png')
            click(hwnd, 246, 560)
            time.sleep(.7)
            capture(hwnd).save(shots / 'storage.png')
            # 从目标磁盘返回游戏库，验证独立入口和并行设置。
            click(hwnd, 1050, 100)
            time.sleep(.5)
            click(hwnd, 654, 100)
            time.sleep(.5)
            capture(hwnd).save(shots / 'from-library.png')
            click(hwnd, 365, 124)
            time.sleep(.35)
            assert json.loads(settings.read_text())['downloads'].get('parallel', 2) == 2
            check_queue([('first', 0), ('second', 1), ('fourth', 1)])

        session(sort)
        session(exercise)
    print('下载队列、拖动重排、暂停与重启隔离、完成及失败后补位、磁盘空间等待与游戏库入口通过')


if __name__ == '__main__':
    main()
