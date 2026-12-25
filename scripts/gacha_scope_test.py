"""用跨游戏重号的离线样例，验证切换游戏和 UID 时各游戏能分别记住选中的账号。"""
import argparse
import json
from pathlib import Path
import storage_fixture as storage
from tempfile import mkdtemp
from types import SimpleNamespace
import time

from PIL import ImageChops, ImageStat
from window_test import toolbar, run, click, capture, user


def draws(uid, pool, count, name):
    return dict(uid=uid, timezone=8, lang='zh-cn', list=[
        dict(id=str(i + 1), uid=uid, gacha_id='123', gacha_type=pool, rank_type='5' if not i % 5 else '4',
             name=name, item_id='1000', time=f'2026-11-01 10:00:{i:02d}') for i in range(count)])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    args = parser.parse_args()
    Path('target').mkdir(exist_ok=True)
    root = Path(mkdtemp(prefix='scopes-qa-', dir=Path('target').resolve()))
    print('Scope test directory', root, flush=True)
    shots = root / 'screens'
    genshin, rail, zenless = storage.gacha_games(root)
    other = root / 'BH3.exe'
    other.touch()
    # 不支持的游戏与已丢失的安装夹在有效条目之间，验证可见下标到游戏库下标的映射。
    games = [dict(name='崩坏3', path=str(other)), genshin,
             dict(name='原神', path=str(root / 'missing' / 'YuanShen.exe')), rail, zenless]
    storage.seed(root, dict(games=games, selected=1, accounts=[], wallpaper=None))
    (storage.data(root) / 'settings.json').write_text(json.dumps(dict(offline=True, theme='Furina', modes={})))
    multi = root / 'draws.json'
    multi.write_text(json.dumps(dict(hk4e=[draws('100000001','301',11,'月光'),draws('200000002','301',21,'清风')],
                                     hkrpg=[draws('100000001','11',16,'星光')])))
    opts = dict(exe=args.exe, profile=root, output=shots, reference=None, client=(1280,720), delay=2.1)
    frames = {}

    def shot(hwnd, name):
        # 等切页结束后再移出记录行，避免布局变化触发的悬停高亮影响像素比较。
        time.sleep(.4)
        user.PostMessageW(hwnd, 0x200, 0, (40 << 16) | 510)
        time.sleep(.16)
        frames[name] = capture(hwnd)
        frames[name].save(shots / (name + '.png'))

    def switch(_, hwnd):
        shot(hwnd, 'first')
        click(hwnd, 760, 90)
        shot(hwnd, 'genshin-uids')
        click(hwnd, 760, 128)
        shot(hwnd, 'second')
        click(hwnd, *toolbar(hwnd, 'game2'))
        shot(hwnd, 'rail')
        assert storage.read(root, records=False)['selected'] == 3
        click(hwnd, 760, 90)
        shot(hwnd, 'rail-uids')
        click(hwnd, 600, 322)
        click(hwnd, *toolbar(hwnd, 'game3'))
        shot(hwnd, 'empty')
        assert storage.read(root, records=False)['selected'] == 4
        click(hwnd, *toolbar(hwnd, 'home'))
        time.sleep(.4)
        click(hwnd, *toolbar(hwnd, 'home-game1', games=len(games)))
        time.sleep(.4)
        click(hwnd, *toolbar(hwnd, 'gacha'))
        shot(hwnd, 'unsupported')
        assert storage.read(root, records=False)['selected'] == 0
        # 不支持抽卡的游戏没有 UID 菜单，点击原来的账号位置也不能打开其他游戏的记录。
        click(hwnd, 760, 90)
        shot(hwnd, 'unsupported-click')
        click(hwnd, *toolbar(hwnd, 'game1'))
        shot(hwnd, 'back')
        assert storage.read(root, records=False)['selected'] == 1

    run(SimpleNamespace(**opts, open=[str(multi)], steps=[switch]))
    data = storage.read(root)
    selected = json.loads((storage.data(root) / 'gacha-selection.json').read_text('utf8'))
    assert len(data['accounts']) == 3 and sorted(len(a['records']) for a in data['accounts']) == [11,16,21]
    assert selected['uids']['genshin'] == '200000002', selected
    assert selected['uids']['star_rail'] == '100000001', selected
    assert 'zenless' not in selected['uids']
    run(SimpleNamespace(**opts, open=[], steps=['@gacha', lambda _,hwnd: shot(hwnd,'restart')]))
    # 比较账号和统计区，右侧记录行的悬停底色取决于桌面指针位置。
    def difference(a, b, box=(84,58,803,558)):
        return max(ImageStat.Stat(ImageChops.difference(frames[a].crop(box),frames[b].crop(box))).mean)
    assert difference('first', 'second') > .35
    assert difference('rail', 'empty') > 1
    assert difference('second', 'unsupported') > 1
    assert difference('unsupported', 'unsupported-click', (680, 68, 970, 320)) < .35
    assert difference('second', 'back') < .35
    assert difference('second', 'restart') < .35
    # 为星铁导入更小的 UID，检查原神和星铁是否仍选中各自原来的账号。
    later = root / 'later.json'
    later.write_text(json.dumps(dict(hkrpg=[draws('100000000', '11', 9, '露珠')])))
    run(SimpleNamespace(**opts, open=[str(later)], steps=[lambda _,h: shot(h, 'imported'),
                                                          lambda _,h: click(h, *toolbar(h, 'game2')),
                                                          lambda _,h: shot(h, 'rail-again')]))
    assert difference('second', 'imported') < .35
    assert difference('rail', 'rail-again') < .35
    for old, new in [('second', 'back'), ('second', 'restart'), ('second', 'imported'), ('rail', 'rail-again')]:
        assert difference(old, new, (712, 80, 822, 102)) < .35, (old, new)
    assert json.loads((storage.data(root) / 'gacha-selection.json').read_text('utf8')) == selected
    assert len(storage.read(root)['accounts']) == 4
    # 第四份有效安装打开网格。选择第二行右侧的国际服原神，不能误选到星铁。
    data = storage.read(root)
    global_client = root / 'GenshinImpact.exe'
    global_client.touch()
    data['games'].append(dict(name='原神', path=str(global_client)))
    storage.seed(root, data)
    run(SimpleNamespace(**opts, open=[], steps=['@gacha', '1234,693', 'delay=.4', 'grid',
                                                '1110,630', lambda _,h: shot(h,'global')]))
    assert storage.read(root, records=False)['selected'] == 5
    assert difference('second', 'global') < .35

    # 保留备份并移除所有安装。空库不能恢复上次的游戏，旧的切换按钮也不能再切号。
    data['games'], data['selected'] = [], 0
    storage.seed(root, data)
    opts['client'] = (960,620)
    run(SimpleNamespace(**opts, open=[], steps=['@gacha',lambda _,h: shot(h,'no-install'),
                                                '260,136',lambda _,h: shot(h,'still-empty')]))
    state = json.loads((storage.data(root) / 'gacha-selection.json').read_text('utf8'))
    assert state == selected and 'manual_game' not in state, state
    assert difference('no-install', 'still-empty') < .35
    assert len(storage.read(root)['accounts']) == 4
    data['games'] = [rail]
    storage.seed(root, data)

    # 当前星铁账号补齐六个卡池。首池缺少一条稀有度，小窗口应能筛出这条记录并翻到后续卡池。
    extra = draws('100000001', '11', 6, '测试物品')
    for i, (record, pool) in enumerate(zip(extra['list'], ('11', '12', '1', '2', '21', '22'))):
        record.update(id=str(30 + i), gacha_type=pool, name=f'测试物品 {i + 1}')
    del extra['list'][0]['rank_type']
    pools = root / 'pools.json'
    pools.write_text(json.dumps(dict(hkrpg=[extra])))

    def compare(_, hwnd):
        shot(hwnd, 'six-pools')
        for x, y, name in [(882, 201, 'unknown'), (875, 90, 'compare'),
                           (251, 90, 'next'), (215, 90, 'previous'), (180, 148, 'returned')]:
            click(hwnd, x, y)
            shot(hwnd, name)

    run(SimpleNamespace(**opts, open=[str(pools)], steps=[compare]))
    records = (627, 221, 922, 482)
    assert difference('six-pools', 'unknown', records) > 1
    assert difference('compare', 'next', (110, 170, 368, 485)) > 1
    assert difference('compare', 'previous', (110, 170, 920, 485)) < .35
    assert difference('unknown', 'returned', records) < .35
    assert json.loads((storage.data(root) / 'gacha-selection.json').read_text('utf8')) == state
    print('Installed games, filtered slots and grid, overlapping UIDs, empty library and restoration passed')


if __name__ == '__main__':
    main()
