"""隔离游戏库和模拟安装器，检查批量查询、取消、勾选、预下载和更新入队。"""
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
from window_test import capture, click, run

WORKER = r"""
use std::{fs,io::{self,Write},path::Path};
fn main() {
    let mut request=String::new();
    io::stdin().read_line(&mut request).unwrap();
    let id=["uc-cn","uc-os","uc-kuro","uc-hot","uc-plugin","uc-pre1","uc-pre2",
        "uc-cached","uc-fail","uc-paused","uc-off"]
        .into_iter().find(|name| request.contains(name)).unwrap();
    let plugins=request.contains(r#""op":"plugininfo""#);
    if request.contains(r#""op":"info""#) || plugins {
        if Path::new("hold").exists() {
            fs::write(format!("{id}.hold"),request).unwrap();
            let mut cmd=String::new();
            io::stdin().read_line(&mut cmd).unwrap();
            assert_eq!(cmd.trim(),"pause");
            fs::write(format!("{id}.cancel"),[]).unwrap();
            println!("{}",r#"{"kind":"paused"}"#);
            return;
        }
        let suffix=if plugins {"plugins"} else {"info"};
        let mut log=fs::OpenOptions::new().append(true).create(true).open(format!("{id}.{suffix}")).unwrap();
        write!(log,"{request}").unwrap();
        if id=="uc-fail" {
            println!("{}",r#"{"kind":"error","message":"模拟服务暂不可用"}"#);
        } else if plugins {
            println!("{}",r#"{"kind":"info","local":"4.0.0","latest":"4.0.0","pre":"","resume":false,"cached":false,"bytes":777,"disk":888,"audio":0,"free":1000000000,"plugin_target":"4.0.0@fixture","plugins":[{"id":"test","local":"1","version":"2","bytes":777}]}"#);
        } else {
            let local=if matches!(id,"uc-cn"|"uc-os"|"uc-kuro") {"3.8.0"} else {"4.0.0"};
            let pre=if matches!(id,"uc-pre1"|"uc-pre2"|"uc-cached") {"4.1.0"} else {""};
            let plugin=id=="uc-plugin";
            let hot=request.contains(r#""check_hot":true"#);
            let cached=id=="uc-cached";
            println!(r#"{{"kind":"info","local":"{local}","latest":"4.0.0","pre":"{pre}","resume":false,"cached":{cached},"bytes":8388608,"disk":4194304,"audio":1,"free":1000000000,"plugin_update":{plugin},"hot_update":{hot}}}"#);
        }
        return;
    }
    fs::write(format!("{id}.run"),request).unwrap();
    let (tx,rx)=std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut cmd=String::new();
        let _=io::stdin().read_line(&mut cmd);
        let _=tx.send(());
    });
    while !Path::new("finish").exists() {
        if rx.recv_timeout(std::time::Duration::from_millis(50)).is_ok() {
            println!("{}",r#"{"kind":"paused"}"#);
            return;
        }
    }
    if id=="uc-os" {
        println!("{}",r#"{"kind":"error","message":"模拟更新失败"}"#);
    } else {
        println!("{}",r#"{"kind":"done","executable":"mock.exe"}"#);
    }
}
"""


def main():
    shots = Path('target/update-center-qa').resolve()
    shots.mkdir(exist_ok=True)
    with TemporaryDirectory(dir=shots) as tmp:
        root = Path(tmp)
        exe = root / 'ninix.exe'
        shutil.copyfile('target/release/ninix.exe', exe)
        source = root / 'worker.rs'
        source.write_text(WORKER, encoding='utf8')
        subprocess.run(['rustc', '--edition=2024', source, '-o', root / 'ninix-install.exe'], check=True)
        poster = root / 'cover.png'
        Image.new('RGB', (1184, 668), '#305270').save(poster)
        games = [{'name': '本地游戏', 'path': str(root / 'mock.exe'), 'cover': str(poster)}]

        def install(key, title='崩坏：星穹铁道', client='StarRail.exe', biz='hkrpg_cn'):
            path = root / f'uc-{key}' / client
            path.parent.mkdir(parents=True, exist_ok=True)
            path.touch()
            if biz:
                (path.parent / 'config.ini').write_text(f'game_biz={biz}\ngame_version=3.8.0\n')
            games.append({'name': title, 'path': str(path)})
            return path

        install('cn')
        install('os', biz='hkrpg_global')
        wuwa = install('kuro/Wuthering Waves Game', '鸣潮', 'Wuthering Waves.exe', None)
        wuwa.with_name('launcherDownloadConfig.json').write_text('{"version":"3.8.0","appId":"10003"}')
        install('kuro/Wuthering Waves Game', '鸣潮', 'Client/Binaries/Win64/Client-Win64-Shipping.exe', None)
        install('hot', '原神', 'YuanShen.exe', 'hk4e_cn')
        install('plugin', '绝区零', 'ZenlessZoneZero.exe', 'nap_cn')
        for key in ['pre1', 'pre2', 'cached', 'fail', 'paused']:
            install(key)
        disabled = install('off', '原神', 'GenshinImpact.exe', 'hk4e_global')

        def session(mode, exercise, client=(1184, 668)):
            profile = root / mode
            storage.seed(profile, {'games': games})
            settings = {'offline': mode == 'offline', 'game_check_hours': 0, 'skip_update_check': True,
                        'hot_update_checks': {str(disabled): False}, 'downloads': {'parallel': 1}}
            (storage.data(profile) / 'settings.json').write_text(json.dumps(settings), encoding='utf8')
            path = str(root / 'uc-paused')
            with closing(sqlite3.connect(storage.database(profile))) as db, db:
                db.execute(storage.INSERT_DOWNLOAD + "(?,'star_rail',0,1,?,0,'pre','4.1.0',NULL,NULL,NULL,NULL)",
                           (path.lower(), path))
            steps = ['@menu', 'delay=.35', '114,84', 'delay=.45', 'library-' + mode]
            if mode == 'preload':
                steps += ['656,100', 'delay=.45', 'manager', '829,76']
            else:
                steps += ['368,100' if client[0] == 960 else '584,100']
            steps += ['delay=.6', exercise]
            run(SimpleNamespace(exe=exe, profile=profile, output=shots, client=client,
                                reference=None, delay=1.6, steps=steps, open=[]))
            assert storage.read(profile)['selected'] == 0
            return storage.downloads(profile)

        def press(hwnd, x, y):
            click(hwnd, x, y)
            time.sleep(.45)

        def offline(_, hwnd):
            capture(hwnd).save(shots / 'offline.png')
            assert not list(root.glob('*.info')) and not list(root.glob('*.run'))

        assert len(session('offline', offline, (960, 620))) == 1
        (root / 'hold').touch()

        def update(_, hwnd):
            capture(hwnd).save(shots / 'checking.png')
            wait_for(lambda: len(list(root.glob('*.hold'))) == 3, '并行检查数量不符')
            press(hwnd, 916, 140)
            wait_for(lambda: len(list(root.glob('*.cancel'))) == 3, '停止检查未释放安装器')
            assert len(storage.downloads(root / 'update')) == 1
            for signal in [*root.glob('*.hold'), *root.glob('*.cancel')]:
                signal.unlink()
            press(hwnd, 916, 140)
            wait_for(lambda: len(list(root.glob('*.hold'))) == 3, '重新检查未启动')
            press(hwnd, 955, 90)
            wait_for(lambda: len(list(root.glob('*.cancel'))) == 3, '关闭弹窗未取消检查')
            (root / 'hold').unlink()
            press(hwnd, 584, 100)
            wait_for(lambda: len(list(root.glob('*.info'))) == 10 and (root / 'uc-plugin.plugins').exists(),
                     '未检查全部可用安装')
            capture(hwnd).save(shots / 'result.png')
            assert len((root / 'uc-kuro.info').read_text().splitlines()) == 1
            assert not (root / 'uc-paused.info').exists()
            assert json.loads((root / 'uc-hot.info').read_text())['check_hot']
            assert not json.loads((root / 'uc-off.info').read_text()).get('check_hot')
            assert not list(root.glob('*.run')) and len(storage.downloads(root / 'update')) == 1
            press(hwnd, 253, 577)
            press(hwnd, 925, 577)
            assert len(storage.downloads(root / 'update')) == 1
            press(hwnd, 253, 577)
            # 取消第一份国服安装，保留同名国际服、鸣潮、原神热更新和绝区零插件。
            press(hwnd, 236, 231)
            capture(hwnd).save(shots / 'selected.png')
            press(hwnd, 925, 577)
            wait_for((root / 'uc-os.run').exists, '国际服未启动')
            assert len(list(root.glob('*.run'))) == 1
            capture(hwnd).save(shots / 'queue.png')

            rows = storage.downloads(root / 'update')
            assert [(Path(r['path']).name, r['op'], r['queued']) for r in rows] == [
                ('uc-paused', 'pre', 0), ('uc-os', 'update', 1), ('Wuthering Waves Game', 'update', 1),
                ('uc-hot', 'hot', 1), ('uc-plugin', 'plugin', 1)]
            assert rows[1]['global'] == 1 and rows[1]['target'] == rows[2]['target'] == '4.0.0'
            assert rows[4]['target'] == '4.0.0@fixture' and rows[4]['disk_bytes'] == 888
            # 首项模拟更新失败，后续三项应继续完成，失败项留在队列中。
            (root / 'finish').touch()
            wait_for(lambda: len(storage.downloads(root / 'update')) == 2, '首项失败阻塞了后续更新')
            assert {p.stem for p in root.glob('*.run')} == {'uc-os', 'uc-kuro', 'uc-hot', 'uc-plugin'}
            capture(hwnd).save(shots / 'finished.png')

        rows = session('update', update)
        assert [(Path(r['path']).name, r['queued']) for r in rows] == [('uc-paused', 0), ('uc-os', 0)]
        (root / 'finish').unlink()

        def preload(_, hwnd):
            wait_for(lambda: len((root / 'uc-plugin.plugins').read_text().splitlines()) == 2, '未重新检查')
            press(hwnd, 385, 140)
            capture(hwnd).save(shots / 'preload.png')
            assert len(storage.downloads(root / 'preload')) == 1
            press(hwnd, 925, 577)
            wait_for((root / 'uc-pre1.run').exists, '预下载未启动')

            rows = storage.downloads(root / 'preload')
            assert [Path(row['path']).name for row in rows] == ['uc-paused', 'uc-pre1', 'uc-pre2']
            assert all(r['op'] == 'pre' and r['target'] == '4.1.0' and r['disk_bytes'] == 4194304 for r in rows[1:])
            (root / 'finish').touch()
            wait_for(lambda: len(storage.downloads(root / 'preload')) == 1, '预下载未依次完成')
            assert (root / 'uc-pre2.run').exists() and not (root / 'uc-cached.run').exists()

        assert len(session('preload', preload)) == 1
    print('更新中心离线、并发与取消、失败隔离、同名区服、双入口去重、插件与热更新、批量更新和预下载通过')


if __name__ == '__main__':
    main()
