"""在隔离的 Release 副本中，用两个持续申请额度的模拟安装进程检查总限速，不下载游戏。"""
import argparse
from contextlib import closing
import json
from pathlib import Path
import shutil
import sqlite3
import subprocess
from tempfile import TemporaryDirectory
import time
from types import SimpleNamespace

from PIL import Image
import storage_fixture as storage
from window_test import run, click, capture

WORKER = r"""
use std::{fs, io::{self, Write}, time::Instant};
fn main() {
    let mut line=String::new();
    io::stdin().read_line(&mut line).unwrap();
    assert!(line.contains(r#""metered":true"#));
    let name=if line.contains("hkrpg_cn") {"rail"} else {"genshin"};
    fs::write(format!("{name}.json"), &line).unwrap();
    let mut log=fs::OpenOptions::new().create(true).append(true).open(name).unwrap();
    let mut last=Instant::now();
    for _ in 0..30000 {
        println!("{}",r#"{"kind":"budget"}"#);
        io::stdout().flush().unwrap();
        line.clear();
        if io::stdin().read_line(&mut line).unwrap()==0 || line.trim()=="pause" {
            println!("{}",r#"{"kind":"paused"}"#);
            return;
        }
        let n=line.trim().strip_prefix(r#"{"grant":"#).unwrap().strip_suffix('}').unwrap();
        writeln!(log,"{n}").unwrap();
        if last.elapsed().as_millis()>350 {
            println!("{}",r#"{"kind":"progress","step":"Downloading","percent":0.25,"speed":524288,"finished":1048576,"total":4194304}"#);
            last=Instant::now();
        }
    }
}
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    args = parser.parse_args()
    shots = Path("target/bandwidth-qa").resolve()
    shots.mkdir(exist_ok=True)
    with TemporaryDirectory(dir=shots) as tmp:
        root = Path(tmp)
        exe = root / 'ninix.exe'
        shutil.copyfile(args.exe, exe)
        source = root / 'fixture.rs'
        source.write_text(WORKER, encoding='utf8')
        subprocess.run(['rustc', '--edition=2024', source, '-o', root / 'ninix-install.exe'], check=True)
        profile = root / 'profile'
        poster = root / 'poster.png'
        Image.new('RGB', (1184, 668), '#305270').save(poster)
        storage.seed(profile, dict(games=[dict(name='测试', path=str(root / 'mock.exe'), cover=str(poster))]))
        settings = storage.data(profile) / 'settings.json'
        settings.write_text(json.dumps(dict(downloads=dict(limit_kib=1024, threads=3))))
        with closing(sqlite3.connect(storage.database(profile))) as db, db:
            for game in ['genshin', 'star_rail']:
                path = str(root / game)
                db.execute("INSERT INTO download_tasks VALUES(?,?,0,1,?,0,'pre','1.0','Downloading',0.25,1048576,4194304)",
                           (path.lower(), game, path))

        def totals():
            return [sum(int(x) for x in (root / game).read_bytes().split(b'\n')[:-1] if x)
                    for game in ['genshin', 'rail']]

        def sample(limit, both=True):
            time.sleep(.35)
            before, start = totals(), time.monotonic()
            time.sleep(1.8)
            after, elapsed = totals(), time.monotonic() - start
            rates = [(a - b) / elapsed / 1048576 for a, b in zip(after, before)]
            print('每项速度与总速度 MiB/s', *(round(n, 3) for n in [*rates, sum(rates)]), flush=True)
            assert .80 * limit <= sum(rates) <= limit * 1.06
            if both:
                assert min(rates) > limit * .32
            else:
                assert rates[0] == 0

        def exercise(_, hwnd):
            def press(x, y):
                click(hwnd, x, y)
                time.sleep(.4)
            capture(hwnd).save(shots / 'list.png')
            press(755, 310)
            press(755, 410)
            capture(hwnd).save(shots / 'both.png')
            sample(1)
            for name in ('genshin', 'rail'):
                assert json.loads((root / (name + '.json')).read_text())['threads'] == 3
            press(790, 233)
            capture(hwnd).save(shots / 'tuning.png')
            press(444, 392)
            press(918, 332)
            press(916, 500)
            capture(hwnd).save(shots / 'changed.png')
            assert json.loads(settings.read_text())['downloads'] == {'limit_kib': 5120, 'threads': 4}
            sample(5)
            press(755, 310)
            sample(5, False)
            press(755, 310)
            sample(5)
            assert json.loads((root / 'genshin.json').read_text())['threads'] == 4
            press(755, 310)
            press(755, 410)

        run(SimpleNamespace(exe=exe, profile=profile, output=shots, client=(1184, 668),
                            reference=None, delay=2, steps=['800,606', 'delay=.4', exercise], open=[]))
        assert len(storage.downloads(profile)) == 2
    print('双任务共享限速、修改上限、暂停让出带宽与恢复线程数通过')


if __name__ == '__main__':
    main()
