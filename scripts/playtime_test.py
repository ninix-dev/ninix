"""通过离线的同名游戏和虚构会话验证统计、日期切换和下载设置。"""
from contextlib import closing
from datetime import date, timedelta
import json
from pathlib import Path
import shutil
import sqlite3
import subprocess
import time
from tempfile import TemporaryDirectory
from types import SimpleNamespace

from PIL import Image, ImageChops
import storage_fixture as storage
from window_test import run, user


def external_games(root, games, session):
    # 甲先于 Ninix 启动，乙在窗口打开后启动。重开 Ninix 时甲仍是同一进程。
    first, second = [Path(g['path']) for g in games]
    first.parent.mkdir()
    shutil.copyfile(second, first)
    storage.seed(root, dict(games=games, selected=1))

    def records():
        with closing(sqlite3.connect(storage.database(root))) as db:
            return db.execute('SELECT id,path_key,seconds,finished FROM play_sessions ORDER BY path_key').fetchall()

    def wait_until(condition):
        deadline = time.monotonic() + 5
        while not condition(records()):
            assert time.monotonic() < deadline, records()
            time.sleep(.1)

    def detected(*_):
        wait_until(lambda rows: len(rows) == 1 and rows[0][2] >= 2)
        assert records()[0][1] == str(first).lower()
        assert storage.read(root)['selected'] == 1

    def resumed(_, hwnd):
        wait_until(lambda rows: len(rows) == 1 and rows[0][2] > saved[2])
        assert records()[0][0] == saved[0]
        user.PostMessageW(hwnd, 0x8362, 0, 0)
        wait_until(lambda _: not user.IsWindowVisible(hwnd))
        with subprocess.Popen([second]) as other:
            wait_until(lambda rows: len(rows) == 2 and not rows[1][3])
            assert not user.IsWindowVisible(hwnd)
            game.terminate()
            game.wait(timeout=5)
            other.wait(timeout=10)
        wait_until(lambda rows: len(rows) == 2 and all(row[3] for row in rows))
        user.PostMessageW(hwnd, 0x8361, 1, 0x202)
        wait_until(lambda _: user.IsWindowVisible(hwnd))

    with subprocess.Popen([first]) as game:
        time.sleep(2.1)
        session([detected])
        saved, = records()
        assert game.poll() is None and not saved[3]
        time.sleep(1.1)
        session([resumed])
    rows = records()
    assert rows[0][0] == saved[0] and rows[0][2] >= saved[2] + 1, rows
    assert 6 <= rows[1][2] <= 8, rows
    for base, now, row in zip(games, storage.read(root)['games'], rows, strict=True):
        assert row[1] == base['path'].lower() and now['seconds'] == base['seconds'] + row[2], rows
    print('外部启动、重开接管、托盘检测、同名安装独立计时与去重通过')


def main():
    shots = Path('target/playtime-qa').resolve()
    shots.mkdir(exist_ok=True)
    with TemporaryDirectory(dir=shots) as tmp:
        root = Path(tmp)
        poster = root / 'poster.png'
        Image.new('RGB', (1184, 668), '#305270').save(poster)
        games = [dict(name='测试游戏', path=str(root / name / 'game.exe'),
                      cover=str(poster), seconds=sec) for name, sec in [('A', 72500), ('B', 600)]]
        storage.seed(root, dict(games=games))
        settings = storage.data(root) / 'settings.json'
        settings.write_text(json.dumps(dict(offline=True)))
        with closing(sqlite3.connect(storage.database(root))) as db, db:
            for i in [1, 2, 4, 6, 7, 10, 12, 13, 22, 42, 78, 95, 143, 205, 300]:
                day = date.today() - timedelta(days=i)
                db.execute('INSERT INTO play_sessions VALUES(?,?,?,?,1)',
                           (str(i), games[0]['path'].lower(), f'{day} 00:15:00', (i % 7 + 1) * 900))

        def session(steps, size=(1184, 668)):
            run(SimpleNamespace(exe=Path('target/release/ninix.exe'), profile=root, output=shots,
                                client=size, reference=None, delay=1.7, steps=steps, open=[]))

        def leave(_, hwnd):
            user.PostMessageW(hwnd, 0x200, 0, (260 << 16) | 212)
            time.sleep(.3)

        def keys(*codes):
            def send(_, hwnd):
                # 只发送给本脚本创建的窗口。
                for key in codes:
                    scan = user.MapVirtualKeyW(key, 0) << 16
                    user.PostMessageW(hwnd, 0x100, key, scan | 1)
                    user.PostMessageW(hwnd, 0x101, key, scan | 0xc0000001)
                    time.sleep(.1)
            return send

        def preset_saved(_, hwnd):
            assert json.loads(settings.read_text())['downloads'] == {'limit_kib': 10240, 'threads': 1}

        session(['891,606', leave, 'delay=.4', 'days', '775,137', leave, 'weeks', '867,137', leave, 'months',
                 '405,536', 'delay=.4', 'shifted', '895,535', 'delay=.5', 'library', '@settings', 'settings',
                 '950,88', 'download', '528,392', '740,392', 'edited', '916,500', 'delay=.5', 'saved', preset_saved,
                 # 清空限速后回车不提交，仍能直接输入 2.5 并再次回车保存。
                 '950,88', '528,434', keys(8, 13), 'invalid', preset_saved,
                 keys(ord('2'), 0xbe, ord('5')), 'custom', keys(13), 'delay=.5',
                 '950,88', '277,392', '656,392', '818,500', 'delay=.4'])
        # 第二份安装只运行短时测试程序，在计时中打开统计，并保持弹窗直到它退出。
        helper = Path(games[1]['path'])
        helper.parent.mkdir()
        source = root / 'fixture.rs'
        source.write_text('''#![windows_subsystem = "windows"]
fn main() {
    let first = std::env::current_exe().unwrap().parent().unwrap().ends_with("A");
    std::thread::sleep(std::time::Duration::from_secs(if first { 20 } else { 6 }));
}
''', encoding='utf8')
        subprocess.run(['rustc', source, '-o', helper], check=True)
        session(['@home-game2', 'delay=.6', '675,558', leave, 'delay=.4', 'empty',
                 '75,273', '810,558', 'delay=1.5', '675,558', leave, 'delay=.4', 'running',
                 'delay=1.4', 'tick', 'delay=4.5', 'finished', keys(27), 'delay=.25',
                 '@settings', '745,88', 'compact-download', '794,410', 'compact-edited', keys(27)], (960, 620))

        with Image.open(shots / 'compact-download.png') as before, Image.open(shots / 'compact-edited.png') as after:
            assert ImageChops.difference(before, after).crop((637, 285, 704, 333)).getbbox(), '未切换至 16 线程'

        def chart(name):
            with Image.open(shots / (name + '.png')) as shot:
                return shot.crop((246, 312, 934, 478))
        for a, b in [('days', 'weeks'), ('weeks', 'months')]:
            assert ImageChops.difference(chart(a), chart(b)).getbbox(), (a, b)
        # 日期列的底部有八根非空柱，第二份仅有累计时长，图表区没有高亮柱。
        def bars(name, size):
            with Image.open(shots / (name + '.png')) as image:
                width, height = size
                points = [image.getpixel((round(width/2 + (i - 7) * 704/15), height//2 + 114))
                          for i in range(15)]
                return sum(b > 220 and r < 200 for r, _, b in points)
        assert bars('days', (1184, 668)) == 8
        assert bars('empty', (960, 620)) == 0
        data = json.loads(settings.read_text())
        assert data['downloads'] == {'limit_kib': 2560, 'threads': 1} and data['offline'], data['downloads']
        assert data['day_start'] == 1
        for name in ('running', 'tick', 'finished'):
            assert bars(name, (960, 620)) == 1, name
        with Image.open(shots / 'running.png') as first, Image.open(shots / 'tick.png') as later:
            assert ImageChops.difference(first, later).crop((300, 185, 450, 230)).getbbox()
        with closing(sqlite3.connect(storage.database(root))) as db:
            rows = db.execute('SELECT seconds,finished FROM play_sessions WHERE path_key=?',
                              (games[1]['path'].lower(),)).fetchall()
        assert len(rows) == 1 and rows[0][1] == 1 and 6 <= rows[0][0] <= 8, rows
        assert storage.read(root)['games'][1]['seconds'] == 600 + rows[0][0]
        print('游玩统计、实时计时、切换时间范围和下载设置通过')
        external_games(root, games, session)


if __name__ == '__main__':
    main()
