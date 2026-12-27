"""使用临时游戏目录验证迁移恢复和独立语音包管理。语音仅模拟安装器管道。"""
import ctypes as c
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
from types import SimpleNamespace

import storage_fixture as storage
from home_download_test import wait_for
from window_test import capture, click, run, toolbar, user


WORKER = r'''
use std::{fs, io};
fn main() {
    let mut line = String::new();
    io::stdin().read_line(&mut line).unwrap();
    if line.contains(r#""op":"voiceinfo""#) {
        fs::write("query.json", line).unwrap();
        println!("{}", r#"{"kind":"info","audio":5,"latest":"1.2.0","local":"1.2.0","pre":"","cached":false,"resume":false,"disk":0,"bytes":0,"free":219902325555,"voice_target":"1.2.0@5@fixture","voices":[
        {"bit":1,"local":5294302138,"bytes":4010000000,"disk":5294302138},
        {"bit":2,"local":0,"bytes":3910000000,"disk":5010000000},
        {"bit":4,"local":6160000000,"bytes":4910000000,"disk":6160000000},
        {"bit":8,"local":0,"bytes":4810000000,"disk":5900000000}]}"#.replace('\n',""));
    } else if line.contains(r#""op":"voiceadd""#) || line.contains(r#""op":"voiceremove""#) {
        if std::path::Path::new("operation.json").exists() {
            fs::write("continued.json", line).unwrap();
            println!("{}", r#"{"kind":"done","executable":"StarRail.exe","repaired":0}"#);
        } else {
            fs::write("operation.json", line).unwrap();
            println!("{}", r#"{"kind":"paused"}"#);
        }
    } else {
        println!("{}", r#"{"kind":"info","audio":5,"latest":"1.2.0","local":"1.2.0","pre":"","cached":false,"resume":false,"disk":0,"bytes":0,"free":219902325555}"#);
    }
}
'''


def identity(path):
    serial = c.c_ulong()
    assert c.windll.kernel32.GetVolumeInformationW(path.anchor, None, 0, c.byref(serial), None, None, None, 0)
    return [serial.value, path.stat().st_ino]


def main():
    shots = Path('target/storage-management-qa').resolve()
    shots.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=shots) as tmp, tempfile.TemporaryDirectory() as destination:
        root = Path(tmp)
        exe = root / 'ninix.exe'
        shutil.copyfile('target/release/ninix.exe', exe)
        source = root / 'test.rs'
        source.write_text(WORKER, encoding='utf8')
        subprocess.run(['rustc', source, '-o', root / 'ninix-install.exe'], check=True)
        game = root / '模拟游戏'
        game_exe = game / 'StarRail.exe'
        assets = game / 'StarRail_Data'
        assets.mkdir(parents=True)
        game_exe.write_bytes(b'game')
        (game / 'config.ini').write_text('game_biz=hkrpg_cn\ngame_version=1.2.0\nchannel=1\nsub_channel=1\n')
        (assets / 'test.bin').write_bytes(b'0123456789')
        new = Path(destination).resolve() / game.name

        def session(profile, steps):
            run(SimpleNamespace(exe=exe, profile=profile, output=shots, client=(1184, 668),
                                reference=None, delay=1.6, open=[], steps=steps))

        def seed(profile, offline):
            storage.seed(profile, dict(games=[dict(name='崩坏：星穹铁道', path=str(game_exe), seconds=300)]))
            (storage.data(profile) / 'settings.json').write_text(json.dumps(
                dict(offline=offline, skip_update_check=True, modes={str(game_exe): 'Picture'})))

        def shoot(hwnd, name):
            user.PostMessageW(hwnd, 0x200, 0, (310 << 16) | 8)
            time.sleep(.5)
            capture(hwnd).save(shots / f'{name}.png')

        def panel(hwnd):
            click(hwnd, *toolbar(hwnd, 'game-settings'))
            time.sleep(.5)
            click(hwnd, 664, 416)
            time.sleep(.6)

        for op, bit, y in [('voiceadd', 2, 372), ('voiceremove', 4, 422)]:
            profile = root / op
            seed(profile, False)
            query = root / 'query.json'
            operation = root / 'operation.json'
            continued = root / 'continued.json'

            def select(_, hwnd):
                panel(hwnd)
                shoot(hwnd, 'storage')
                click(hwnd, 748, 483)
                wait_for(query.is_file, '未收到语音查询')
                assert json.loads(query.read_text('utf8'))['op'] == 'voiceinfo'
                shoot(hwnd, 'voices')
                click(hwnd, 600, y)
                shoot(hwnd, op)
                assert not storage.download(profile)
                click(hwnd, 791, 516)
                wait_for(operation.is_file, '未收到语音操作')
                task = json.loads(operation.read_text('utf8'))
                assert task['audio'] == bit and task['op'] == op and task['target'] == '1.2.0@5@fixture', task
                assert storage.download(profile)['op'] == op

            def restart(_, hwnd):
                shoot(hwnd, f'{op}-paused')
                assert not continued.exists()
                click(hwnd, 930, 606)
                wait_for(continued.is_file, '重启后未能继续语音任务')
                before = json.loads(operation.read_text('utf8'))
                after = json.loads(continued.read_text('utf8'))
                for key in ('op', 'biz', 'path', 'target', 'audio'):
                    assert after[key] == before[key], key
                wait_for(lambda: storage.download(profile) is None, '完成后任务未清除')

            session(profile, [select])
            assert storage.download(profile)['audio'] == bit
            session(profile, [restart])
            query.unlink()
            operation.unlink()
            continued.unlink()
        print('独立语音包查询、安装和卸载确认、暂停后重启续传及完成清理通过')

        profile = root / 'migration'
        seed(profile, True)
        records = storage.data(profile) / 'migrations'
        records.mkdir()
        key = hashlib.sha256(str(game_exe).lower().encode('utf8')).hexdigest()
        journal = records / f'{key}.jsonl'

        def interrupt():
            new.mkdir()
            marker = new / '.ninix-install'
            marker.touch()
            partial = new / 'StarRail.exe'
            partial.write_bytes(b'ga')
            header = dict(source=str(game_exe), target=str(new), original=identity(game),
                          folder=identity(new), marker=identity(marker))
            journal.write_text(json.dumps(header) + '\n' + json.dumps([partial.name, identity(partial)]) + '\n')

        def forget(_, hwnd):
            panel(hwnd)
            click(hwnd, 341, 513)
            shoot(hwnd, 'forget')
            click(hwnd, 778, 513)
            wait_for(lambda: not journal.exists(), '未清除恢复记录')
            assert (new / 'StarRail.exe').read_bytes() == b'ga'
            assert (new / '.ninix-install').exists() and game_exe.read_bytes() == b'game'

        def discard(_, hwnd):
            panel(hwnd)
            shoot(hwnd, 'recovery')
            click(hwnd, 660, 516)
            shoot(hwnd, 'cleanup')
            click(hwnd, 764, 505)
            wait_for(lambda: not new.exists() and not journal.exists(), '未清理未完成的副本')
            assert game_exe.read_bytes() == b'game'

        def resume(_, hwnd):
            panel(hwnd)
            click(hwnd, 772, 516)
            shoot(hwnd, 'resumed')
            wait_for(lambda: not game.exists() and not journal.exists(), '未完成恢复')
            assert (new / 'StarRail.exe').read_bytes() == b'game'
            assert (new / 'StarRail_Data/test.bin').read_bytes() == b'0123456789'

        interrupt()
        saved = journal.read_bytes()
        session(profile, [forget])
        journal.write_bytes(saved)
        session(profile, [discard])
        interrupt()
        session(profile, [resume])
        state = storage.read(profile)['games'][0]
        assert Path(state['path']) == new / 'StarRail.exe' and state['seconds'] == 300
        print('重启后忽略记录、清理未完成副本、续传及更新游戏库路径通过')


if __name__ == '__main__':
    main()
