"""只对临时目录内的两份同名安装测试改绑、取消、区服冲突、排序和重启。"""
import argparse
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import time
from types import SimpleNamespace

from PIL import Image
import storage_fixture as storage
from window_test import capture, choose, click, run, user
from workspace import copy_probe


def mock_dialog_build(root):
    """系统选择器被替换时，在测试副本中只替换文件选择的返回值。"""
    source = copy_probe(Path.cwd(), root)
    for name, variable in [('location', 'answer'), ('migration', 'picker')]:
        view = source / f'crates/app/src/ui/library/{name}.rs'
        code = view.read_text(encoding='utf8')
        start = code.index(f'let {variable} = cx.prompt_for_paths(')
        end = code.index('cx.spawn(', start)
        view.write_text((code[:start] + f"""
            let file = self.lib.dir.join("fixture-path");
            let path = std::path::PathBuf::from(std::fs::read_to_string(file)?);
            let {variable} = std::future::ready(Ok::<_, ()>(Ok::<_, ()>(Some(vec![path]))));
        """ + code[end:]).replace('KeyDownEvent, PathPromptOptions', 'KeyDownEvent'), encoding='utf8')
    picker = source / 'crates/app/src/files.rs'
    code = picker.read_text(encoding='utf8')
    start = code.index('let folder = matches!(kind, Pick::Folder);')
    end = code.index('cx.spawn(', start)
    picker.write_text((code[:start] + """
        let file = self.lib.dir.join("fixture-path");
        let path = std::path::PathBuf::from(std::fs::read_to_string(file).unwrap());
        let receiver = std::future::ready(Ok::<_, ()>(Ok::<_, String>(Some(vec![path]))));
    """ + code[end:]).replace('Context, PathPromptOptions', 'Context'), encoding='utf8')
    target = Path('target/shell-probe-build').resolve()
    subprocess.run(['cargo', 'build', '--release', '--offline', '--locked', '-p', 'ninix',
                    '--target-dir', target], cwd=source, check=True)
    return target / 'release/ninix.exe'


def wait(condition, message):
    end = time.monotonic() + 7
    while time.monotonic() < end:
        if condition():
            return
        time.sleep(.1)
    raise AssertionError(message)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--mock-dialogs', action='store_true')
    args = parser.parse_args()
    shots = Path('target/library-qa').resolve()
    shots.mkdir(exist_ok=True)
    # 工作区与系统临时目录位于不同盘符时，同一用例也覆盖跨盘改绑。
    with tempfile.TemporaryDirectory(dir=shots) as tmp, tempfile.TemporaryDirectory() as dest:
        root = Path(tmp)
        exe = mock_dialog_build(root) if args.mock_dialogs else args.exe
        profile = root / 'profile'
        data = storage.data(profile)

        def game(dir_name, region):
            path = root / dir_name / 'StarRail.exe'
            path.parent.mkdir()
            path.write_bytes(b'fixture')
            path.with_name('config.ini').write_text(
                f'[General]\ngame_biz=hkrpg_{region}\nchannel=1\nsub_channel=1\n', encoding='utf8')
            return path

        old = game('原目录', 'cn')
        other = game('国际服', 'global')
        new = game(Path(dest).resolve() / '迁移后', 'cn')
        bad = game('错服', 'global')
        cover = root / 'poster.png'
        Image.new('RGB', (1184, 668), '#305270').save(cover)
        storage.seed(profile, dict(games=[dict(name='崩坏：星穹铁道', path=str(p), cover=str(cover),
                                                seconds=secs) for p, secs in [(old, 1200), (other, 440)]]))
        settings = data / 'settings.json'
        settings.write_text(json.dumps(dict(offline=True, modes={str(old): 'Local'})))
        album = data / 'screenshot-folders.json'
        album.write_text(json.dumps({str(old): [str(old.parent / 'photos')]}))
        with closing(sqlite3.connect(storage.database(profile))) as db, db:
            db.execute("INSERT INTO play_sessions VALUES('fixture',?,'2026-04-11 12:00:00',1200,1)",
                       (str(old).lower(),))

        def session(steps, size=(1184, 668)):
            run(SimpleNamespace(exe=exe, profile=profile, output=shots, client=size,
                                reference=None, delay=1.4, open=[], steps=steps))

        def positions():
            state = storage.read(profile)
            return state['selected'], [Path(g['path']) for g in state['games']]

        def exercise(proc, hwnd):
            def select(path):
                if args.mock_dialogs:
                    (data / 'fixture-path').write_text(str(path), encoding='utf8')
                click(hwnd, 564, 360)
                if not args.mock_dialogs:
                    choose(proc, path)
                time.sleep(.6)

            def locate():
                click(hwnd, 816, 337)
                time.sleep(.4)

            wait(lambda: (data / 'game-channels.json').is_file(), '区服记录未建立')
            click(hwnd, 141, 224)
            wait(lambda: positions() == (1, [other, old]), '移动游戏后未跟随当前选择')
            capture(hwnd).save(shots / 'ordered.png')
            old.unlink()
            old.with_name('config.ini').unlink()
            locate()
            capture(hwnd).save(shots / 'choose.png')
            select(bad)
            mismatch = capture(hwnd)
            mismatch.save(shots / 'mismatch.png')
            error = mismatch.crop((306, 400, 817, 430))
            assert any(r > 200 and r > g + 70 and r > b + 55
                       for _, (r, g, b) in error.convert("RGB").getcolors(16000)), '未显示区服冲突提示'
            assert positions() == (1, [other, old])
            select(new)
            capture(hwnd).save(shots / 'confirm.png')
            user.PostMessageW(hwnd, 0x100, 27, 0)
            user.PostMessageW(hwnd, 0x101, 27, 0)
            time.sleep(.4)
            assert positions() == (1, [other, old])
            assert str(old) in json.loads(album.read_text())
            locate()
            select(new)
            click(hwnd, 822, 478)
            wait(lambda: positions() == (1, [other, new]), '未完成改绑')
            time.sleep(.4)
            capture(hwnd).save(shots / 'relocated.png')

        session(['@menu', '114,84', 'delay=.6', 'library', exercise])
        session(['@menu', '114,84', 'delay=.5', 'compact'], (960, 620))
        assert positions() == (1, [other, new])
        assert json.loads(settings.read_text())['modes'] == {str(new): 'Local'}
        assert json.loads(album.read_text()) == {str(new): [str(new.parent / 'photos')]}
        assert not (data / 'relocation.bin').exists()
        assert [g['seconds'] for g in storage.read(profile)['games']] == [440, 1200]
        with closing(sqlite3.connect(storage.database(profile))) as db:
            assert db.execute('SELECT path_key, seconds FROM play_sessions').fetchall() == [
                (str(new).lower(), 1200)]
        assert other.read_bytes() == new.read_bytes() == bad.read_bytes() == b'fixture'
        cache = json.loads((data / 'game-channels.json').read_text(encoding='utf8'))
        assert set(cache) == {str(other), str(new)}
        assert cache[str(new)]['biz'] == 'hkrpg_cn'
        print('原路径与新路径跨盘' if old.drive != new.drive else '在同一盘符测试')

        # 两份星铁安装排在目录最前面，鸣潮仍只出现一次。先选错游戏，再选对主程序。
        wuwa = root / 'Wuthering Waves Game' / 'Wuthering Waves.exe'
        photos = wuwa.parent / 'Client/Saved/ScreenShot'
        photos.mkdir(parents=True)
        wuwa.touch()
        Image.new('RGB', (600, 320), '#29d8b3').save(photos / 'demo.png')

        def selection_error(hwnd):
            area = capture(hwnd).crop((400, 70, 770, 120)).convert('RGB')
            return any(r > 200 and r > g + 70 and r > b + 55
                       for _, (r, g, b) in area.getcolors(area.width * area.height))

        def add_wuwa(proc, hwnd):
            for path in [other, wuwa]:
                if args.mock_dialogs:
                    (data / 'fixture-path').write_text(str(path), encoding='utf8')
                click(hwnd, 890, 606)
                if not args.mock_dialogs:
                    choose(proc, path)
                time.sleep(.6)
                if path == other:
                    assert selection_error(hwnd), '选错游戏时没有提示'
                    assert positions() == (1, [other, new])
            wait(lambda: positions() == (2, [other, new, wuwa]), '鸣潮定位后未选中新安装')
            assert not selection_error(hwnd), '定位成功后仍显示上一次的错误'
            assert not storage.downloads(profile)

        session(['@home-add2', '@catalog8', 'delay=.5', 'kuro-preview', add_wuwa, 'kuro-added'])
        session(['@album', 'delay=1', 'kuro-album'])
        assert positions() == (2, [other, new, wuwa])
        assert storage.read(profile)['games'][2]['name'] == '鸣潮'
        with Image.open(shots / 'kuro-album.png') as image:
            assert image.convert('RGB').getpixel((179, 172)) == (41, 216, 179)
    print('游戏库重新定位、改绑取消、区服校验、排序、跨厂商定位和重启后读取相册通过')


if __name__ == '__main__':
    main()
