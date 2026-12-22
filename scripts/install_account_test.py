"""两份同名安装分别保存默认账号，重启后恢复，取消一份绑定不影响另一份。"""
import argparse
from pathlib import Path
import tempfile
from types import SimpleNamespace

from PIL import Image, ImageChops, ImageStat
import storage_fixture as storage
from profile_test import protected_fixture, sample
from window_test import run


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    args = parser.parse_args()
    output = Path('target/install-account-qa').resolve()
    output.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as tmp:
        profile = Path(tmp)
        poster = profile / 'poster.png'
        Image.new('RGB', (1184, 668), '#6186ac').save(poster)
        games = []
        for name in ['安装甲', '安装乙']:
            folder = profile / name
            folder.mkdir()
            exe = folder / 'YuanShen.exe'
            exe.touch()
            (folder / 'config.ini').write_text('[General]\ngame_biz=hk4e_cn\nchannel=1\nsub_channel=1\ngame_version=1.0.0\n')
            games.append(dict(name='原神', path=str(exe), cover=str(poster)))
        storage.seed(profile, dict(games=games))
        data = storage.data(profile)
        (data / 'settings.json').write_text('{"offline":true}')
        book = data / 'credentials/miyoushe.bin'
        users = [sample('123456789', '示例账号甲', True), sample('987654321', '示例账号乙', True)]
        for user in users:
            user['enabled'] = True
        saved = protected_fixture(book.name, dict(current=0, members=users))
        book.write_bytes(saved)

        def session(index, label, steps):
            run(SimpleNamespace(exe=args.exe, profile=profile,
                                output=output, client=(1184, 668), reference=None, delay=1.5, open=[],
                                steps=[f'@home-game{index}', 'delay=.35', '@game-settings',
                                       '715,115', 'delay=.4', label, *steps]))
            assert book.read_bytes() == saved, '设置默认账号更改了米游社登录状态'
            files = {p.name: p.read_bytes() for p in book.parent.glob('launch-*.bin')}
            assert all(u['id'].encode() not in blob for blob in files.values() for u in users)
            return files

        first = session(1, 'initial', ['623,299', '919,553', 'bound'])
        assert len(first) == 1
        both = session(2, 'other', ['425,299', '919,553', 'second'])
        assert len(both) == 2 and first.items() <= both.items()
        remaining = session(1, 'restored', ['275,299', '919,553', 'reset'])
        assert remaining.items() == both.items() - first.items()
        assert session(2, 'preserved', []) == remaining

        def diff(a, b):
            box = (205, 270, 770, 323)
            with Image.open(output / (a + '.png')) as left, Image.open(output / (b + '.png')) as right:
                return max(ImageStat.Stat(ImageChops.difference(left.crop(box), right.crop(box))).mean)

        assert diff('initial', 'bound') > 0.5 and diff('bound', 'second') > 0.5
        assert diff('restored', 'bound') < 0.5 and diff('preserved', 'second') < 0.5
        assert diff('initial', 'other') < 0.5 and diff('initial', 'reset') < 0.5
    print('同名安装账号绑定、重启恢复与独立取消通过')


if __name__ == '__main__':
    main()
