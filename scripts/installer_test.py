"""以空白的临时目录检查安装进程。只有 --transfer 会请求实际游戏分块。"""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import threading

ROOT = Path(__file__).resolve().parents[1]
DEFAULT = ROOT / 'target/release/ninix-install.exe'


def request(exe, data, pause=False):
    with subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                          encoding='utf-8', creationflags=subprocess.CREATE_NO_WINDOW) as proc:
        def stop():
            try:
                proc.stdin.write('pause\n')
                proc.stdin.flush()
            except (BrokenPipeError, OSError, ValueError):
                pass

        timeout = threading.Timer(60, stop)
        deadline = threading.Timer(90, proc.kill)
        timeout.start()
        deadline.start()
        try:
            proc.stdin.write(json.dumps(data) + '\n')
            proc.stdin.flush()
            started = False
            granted = False
            for line in proc.stdout:
                msg = json.loads(line)
                if msg['kind'] == 'budget':
                    assert data.get('metered')
                    if not started:
                        proc.stdin.write('{"grant":262144}\n')
                        proc.stdin.flush()
                        granted = True
                    continue
                if msg['kind'] != 'progress':
                    if pause:
                        assert started and granted and msg['kind'] == 'paused', msg
                    assert proc.wait(10) == int(msg['kind'] == 'error'), msg
                    return msg
                if pause and not started and msg['step'] == 'Downloading' and msg['finished'] > 0:
                    assert msg['total'] > 0
                    started = True
                    stop()
            raise AssertionError('Missing terminal message')
        finally:
            timeout.cancel()
            deadline.cancel()
            if proc.poll() is None:
                stop()
                try:
                    proc.wait(10)
                except subprocess.TimeoutExpired:
                    proc.kill()


def test(args, base):
    folder = base / '游戏'
    folder.mkdir()
    data = dict(path=str(folder), fresh=True, audio=1,
                op='info', biz='hk4e_cn', target='')

    def query(**changes):
        return request(args.exe, {**data, **changes})

    sentinel = folder / 'preserve.txt'
    sentinel.write_text('preserve')
    assert '线程' in query(threads=17)['message']
    for changes in [dict(biz='wuwa_cn', audio=0), dict(biz='wuwa_global', audio=0, fresh=False),
                    dict(biz='wuwa_cn', op='plugininfo', fresh=False, audio=0), {}, dict(biz='unsupported'), dict(op='repair'), dict(op='repairinfo'),
                    dict(op='plugin'), dict(op='plugininfo'), dict(op='plugininfo', fresh=False),
                    dict(op='voiceinfo'), dict(op='voiceadd'), dict(op='voiceremove'),
                    dict(op='voiceinfo', biz='bh3_cn', fresh=False, audio=0),
                    dict(op='voiceinfo', biz='wuwa_cn', fresh=False, audio=0),
                    dict(op='plugin', fresh=False), dict(audio=0), dict(op='hot', biz='nap_cn'),
                    dict(path=str(base.anchor)), dict(op='update', fresh=False)]:
        assert query(**changes)['kind'] == 'error'
    assert list(folder.iterdir()) == [sentinel] and sentinel.read_text() == 'preserve'
    print('Directory, operation and channel guards passed')
    if args.kuro:
        for biz, app_id in [('wuwa_cn', '10003'), ('wuwa_global', '50004')]:
            root = base / biz
            setup = dict(path=str(root), biz=biz, audio=0)
            info = query(**setup)
            assert info['kind'] == 'info' and info['bytes'] == info['disk'] > 0 and not root.exists(), info
            print(biz, info['latest'], info['bytes'], flush=True)
            root.mkdir()
            (root / 'Wuthering Waves.exe').touch()
            config = root / 'launcherDownloadConfig.json'
            original = json.dumps(dict(appId=app_id, version='1.0.0'))
            config.write_text(original)
            existing = query(**setup, fresh=False)
            assert existing['local'] == '1.0.0' and existing['latest'] == info['latest'], existing
            assert config.read_text() == original
            if args.transfer and biz == 'wuwa_cn':
                setup['path'] = str(base / 'download')
                for attempt in range(2):
                    assert query(**setup)['resume'] == bool(attempt)
                    request(args.exe, {**data, **setup, 'op': 'install', 'target': info['latest'],
                                       'threads': 1, 'metered': True}, pause=True)
                    assert (base / 'download/.ninix-install').is_file()
                    assert not (base / 'download/launcherDownloadConfig.json').exists()
                    assert not (base / 'download/.ninix-lock').exists()
        return
    if not args.online and not args.transfer:
        return
    data['path'] = str(base / 'empty')
    candidates = []
    for biz in ['hk4e_cn', 'hk4e_global', 'hkrpg_cn', 'hkrpg_global', 'nap_cn', 'nap_global',
                'bh3_cn', 'bh3_global', 'hyg_cn', 'hyg_global']:
        audio = 0 if biz.startswith('bh3_') else 1
        result = query(biz=biz, audio=audio)
        if biz.startswith(('bh3_', 'hyg_')):
            install = base / biz
            install.mkdir()
            (install / ('BH3.exe' if not audio else 'PetitPlanet.exe')).touch()
            config = install / 'config.ini'
            server = 'game_id=5TIVvvcwtM\n' if biz == 'bh3_global' else ''
            config.write_text(f'[General]\ngame_biz={biz}\nchannel=1\nsub_channel=1\n{server}game_version=1.0.0\n')
            original = config.read_bytes()
            existing = query(biz=biz, audio=audio, path=str(install), fresh=False)
            assert existing['kind'] == 'info' and existing['local'] == '1.0.0', existing
            assert existing['latest'] == result['latest'] and config.read_bytes() == original
        assert result['kind'] == 'info' and result['bytes'] > 0 and result['disk'] > 0, result
        assert not Path(data['path']).exists()
        print(biz, result['latest'], result['bytes'], result['disk'], flush=True)
        if biz.endswith('_cn') and result['free'] >= result['disk'] + (256 << 20):
            candidates.append((result['disk'], biz, audio, result['latest']))
        if biz == 'hk4e_cn':
            latest = result['latest']
    assert query(biz='bh3_cn', audio=1)['kind'] == 'error'
    assert query(biz='hyg_cn', audio=0)['kind'] == 'error'
    assert query(biz='hyg_cn', audio=15)['bytes'] > query(biz='hyg_cn', audio=1)['bytes']
    for biz in ('abc_cn', 'abc_global'):
        info = query(biz=biz)
        assert (info['kind'] == 'error' and '暂未开放' in info['message']) or (
            info['kind'] == 'info' and info['bytes'] > 0), info
    exe = folder / 'YuanShen.exe'
    exe.touch()
    ini = folder / 'config.ini'
    ini.write_text('[General]\ngame_biz=hk4e_cn\nchannel=1\nsub_channel=1\ngame_version=' + latest + '\n')
    before = ini.read_bytes()
    existing = dict(fresh=False, path=str(folder))
    status = query(**existing)
    assert status['kind'] == 'info' and status['local'] == latest, status
    assert query(**existing, op='pre', target='0.0.0')['kind'] == 'error'
    assert query(**existing, op='update', target=latest)['kind'] == 'error'
    assert query(**existing, biz='hk4e_global')['kind'] == 'error'
    assert ini.read_bytes() == before and sentinel.read_text() == 'preserve'
    print('Existing install and stale targets passed, available pre-download', status['pre'] or 'none')
    if args.transfer:
        assert candidates, 'No game fits the test drive'
        _, biz, audio, target = min(candidates)
        print('Testing verified chunks in a temporary directory', biz, flush=True)
        for attempt in range(2):
            if attempt:
                assert query(biz=biz, audio=audio)['resume']
            request(args.exe, {**data, 'biz': biz, 'audio': audio, 'op': 'install', 'target': target,
                               'threads': 3, 'metered': True}, pause=True)
            root = Path(data['path'])
            assert (root/'.ninix-install').is_file() and not (root/'config.ini').exists()
            assert not (root/'.ninix-lock').exists()
        print('Install, pause, reopen and pause passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=DEFAULT)
    parser.add_argument('--online', action='store_true')
    parser.add_argument('--kuro', action='store_true', help='联网检查鸣潮两区服，配合 --transfer 测试短暂传输')
    parser.add_argument('--transfer', action='store_true')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=ROOT/'target') as tmp:
        test(args, Path(tmp))
