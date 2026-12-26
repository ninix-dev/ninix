"""离线测量 1184 × 668 客户区内的控件尺寸，检查各页的背景模糊效果。"""
import argparse
import ctypes as c
from ctypes import wintypes as w
import json
import time
from pathlib import Path
import storage_fixture as storage
from tempfile import mkdtemp
from types import SimpleNamespace

from PIL import Image, ImageChops
from window_test import capture, run, user, toolbar, click


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    args = parser.parse_args()
    root = Path('target').resolve()
    root.mkdir(exist_ok=True)
    profile = Path(mkdtemp(prefix='layout-qa-', dir=root))
    print('Profile', profile, flush=True)
    shots = profile / 'screens'
    library = storage.gacha_games(profile, seconds=621120)
    storage.seed(profile, dict(games=library, selected=0, accounts=[], wallpaper=None))
    # 固定图片模式，避免视频回退提示覆盖待检查的下载状态区域。
    (storage.data(profile) / 'settings.json').write_text(json.dumps(dict(
        offline=True, modes={game['path']: 'Picture' for game in library})), encoding='utf-8')
    cache = profile / 'cache/official-feed'
    cache.mkdir(parents=True)
    poster = Image.new('RGB', (1920, 1080), '#671422')
    poster.paste('#143994', (960, 0, 1920, 1080))
    # 分界线穿过两个面板，用来验证各自的毛玻璃跟随海报的位置。
    poster.paste('#143994', (720, 690, 960, 1080))
    poster.paste('#671422', (1435, 690, 1920, 1080))
    poster.save(cache / 'media-1111111111111111.png')
    pink, mint = '#f1336d', '#21faa4'
    banner = 'media-2222222222222222.png'
    Image.new('RGB', (690, 320), pink).save(cache / banner)
    posts = [dict(title=f'{category} {i}', url='https://example.invalid/post', date='12/14', category=category)
             for category, size in [('活动', 3), ('公告', 4), ('资讯', 8)] for i in range(size)]
    shortcut = 'media-3333333333333333.png'
    Image.new('RGB', (48, 48), mint).save(cache / shortcut)
    feed = dict(backgrounds=[dict(image='media-1111111111111111.png',
                                  highlight=dict(image=shortcut, title='版本亮点', url='https://example.invalid/version'))],
                shortcuts=[dict(image=shortcut, title='米游社', url='https://example.invalid/community')],
                icons=[], posts=posts, banners=[dict(image=banner, title='', url='')])
    (cache / 'genshin.json').write_text(json.dumps(feed), encoding='utf-8')
    album = profile / '0' / 'ScreenShot'
    album.mkdir(parents=True)
    for i, day in enumerate((14, 13, 13, 12, 11, 10)):
        Image.new('RGB', (320, 180), mint).save(album / f'202612{day:02}08300{i}.png')
    pages = ['album', 'gacha', 'battle', 'ledger', 'odes', 'library', 'tools', 'background', 'settings']
    def leave_control(_, hwnd):
        user.PostMessageW(hwnd, 0x200, 0, (346 << 16) | 648)

    def hover(x, y):
        def move(_, hwnd):
            user.PostMessageW(hwnd, 0x200, 0, (y << 16) | x)
            time.sleep(.45)
        return move

    def wheel_at(hwnd, x, y):
        # WM_MOUSEWHEEL 的坐标相对于屏幕，仅向测试窗口投递消息。
        point = w.POINT(x, y)
        assert user.ClientToScreen(hwnd, c.byref(point))
        user.PostMessageW(hwnd, 0x200, 0, (y << 16) | x)
        time.sleep(.1)
        user.PostMessageW(hwnd, 0x20a, (-120 & 0xffff) << 16, (point.y << 16) | (point.x & 0xffff))
        time.sleep(.35)

    def wait_for_poster(_, hwnd):
        # 限制 CPU 时海报的解码与模糊可能晚于窗口首帧。
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            if capture(hwnd).getpixel((390, 158)) == (103, 20, 34):
                return
            time.sleep(.2)
        raise AssertionError('Timed out loading the test poster')

    # 首帧时鼠标可能停在导航栏上，先收起导航再记录对照图。
    steps = [wait_for_poster, leave_control, 'delay=.48', 'home', hover(45, 135), 'rail-open', hover(125, 135), 'rail-label',
             hover(125, 333), 'rail-gap', leave_control, 'delay=.48', 'rail-closed',
             '@daily', 'delay=.35', 'daily', '600,340', leave_control, 'delay=.35', 'daily-closed',
             '@menu', 'menu', '1122,606', leave_control, 'delay=.35', 'dismissed',
             '556,540', 'short', '340,540', '556,540', 'four', '386,515', 'six',
             '556,465', 'collapsed', '294,540', '585,540', leave_control, 'delay=.35', 'hidden',
             '78,618', leave_control, 'delay=.5', 'restored',
             '@album', leave_control, 'delay=.65', 'album', '900,84', 'multi', '900,84',
             '1095,84', 'folders', '@gacha', 'gacha', '@battle', 'battle', '@ledger', 'ledger',
             '@odes', 'odes', '@menu', '114,84', 'library', '@menu', '114,122', 'tools',
             '@menu', '114,160', 'background', '@settings', 'settings', '@home', 'back',
             '1102,466', leave_control, 'delay=.35', 'no-download',
             hover(45, 405), '126,405', leave_control, 'delay=.45', 'gear', '@home', '895,606', 'clock']
    run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                        size=None, delay=2.8, open=[], steps=steps))

    def get(name, size=(1184, 668)):
        with Image.open(shots / (name + '.png')) as shot:
            assert shot.size == size, (name, shot.size)
            return shot.convert('RGB')

    def measure(shot, area, color, expected):
        error = ImageChops.difference(shot.crop(area), Image.new('RGB', (area[2]-area[0], area[3]-area[1]), color))
        r, g, b = error.split()
        box = ImageChops.lighter(ImageChops.lighter(r, g), b).point(lambda x: 255 if x <= 3 else 0).getbbox()
        assert box, (color, area)
        box = tuple(x + area[i % 2] for i, x in enumerate(box))
        print('Measured', color, box, flush=True)
        assert box == expected, (box, expected)

    home = get('home')
    # 移到文字或两个区块之间也要保持展开，正文和右下角的启动区始终不动。
    labels = [(80, 73, 165, 326), (80, 345, 165, 421)]
    assert home.getpixel((154, 188)) == (103, 20, 34)

    def check_flyout(before, after, top, bottom, add_y=None):
        # 面板向左展开，右侧头像区只允许投影带来的轻微色差。
        width = before.width
        diff = ImageChops.difference(before, after)
        assert diff.crop((width - 399, 180, width - 100, 290)).getbbox()
        if add_y is not None:
            # 打开完整目录时「＋」转成「×」。单独核对其横线与斜线，其他区域仍须保持不动。
            x = width - 56
            def bright(shot, y):
                return shot.crop((x + 3, y - 1, x + 6, y + 2)).convert('L').getextrema()[1] > 160

            assert bright(before, add_y) and not bright(after, add_y)
            assert not bright(before, add_y + 4) and bright(after, add_y + 4)
            diff.paste(0, (x - 10, add_y - 10, x + 10, add_y + 10))
        rail = diff.crop((width - 70, top, width - 34, bottom))
        assert max(high for _, high in rail.getextrema()) <= 3, rail.getextrema()

    check_flyout(home, get('daily'), 228, 440)
    assert not ImageChops.difference(home, get('daily-closed')).crop((740, 70, 1160, 340)).getbbox()
    for name in ['rail-open', 'rail-label', 'rail-gap']:
        opened = get(name)
        for box in labels:
            assert opened.crop(box).convert('L').getextrema()[1] > 235, (name, box)
        assert not ImageChops.difference(home, opened).crop((200, 0, 1184, 668)).getbbox(), name
    assert not ImageChops.difference(home, get('rail-closed')).getbbox()
    assert ImageChops.difference(home, get('menu')).crop((64, 30, 246, 165)).getbbox()
    assert not ImageChops.difference(home, get('dismissed')).getbbox(), 'Menu click reached game settings'
    # 只有左侧面板随公告展开而增高，居中的轮播每多一行上移约 12.5 像素。
    for name, top in [('home', 526), ('short', 526), ('four', 513), ('six', 488),
                      ('collapsed', 526), ('restored', 526)]:
        measure(get(name), (28, 410, 274, 644), pink, (38, top, 262, top+104))
    measure(home, (834, 580, 1175, 662), '#a78bfa', (956, 584, 1144, 628))
    for name in ['home', 'four', 'six', 'hidden', 'restored']:
        shot = get(name)
        assert not ImageChops.difference(home, shot).crop((730, 480, 1170, 654)).getbbox(), name
        # 左右面板之间保留未被遮挡的海报。
        assert shot.crop((640, 520, 708, 636)).getextrema() == ((20, 20), (57, 57), (148, 148))
    hidden = get('hidden')
    assert hidden.getpixel((110, 572)) == (103, 20, 34)
    assert hidden.getpixel((40, 617)) != (103, 20, 34)
    assert not json.loads((storage.data(profile) / 'settings.json').read_text('utf-8'))['news_collapsed']
    # 面板下方可辨认背景分界线，且从两边逐渐向中间过渡。
    for edge, y, direction in [(445, 576, 1), (885, 593, -1)]:
        blue = [home.getpixel((edge + direction * dx, y))[2] for dx in (-36, -8, 8, 36)]
        assert blue[0] < blue[1] < blue[2] < blue[3] and blue[3] - blue[0] >= 35, (edge, blue)
    # 快捷入口与游戏栏共用一条中线。三款游戏加「＋」的总高度为 224 像素。
    measure(home, (1105, 79, 1151, 118), mint, (1115, 85, 1141, 111))
    assert home.crop((1118, 129, 1138, 151)).convert('L').getextrema()[1] > 210
    measure(home, (1099, 222, 1157, 285), '#a78bfa', (1102, 228, 1154, 280))
    for y in [254, 310, 366, 418]:
        assert home.crop((1106, y-22, 1150, y+22)).convert('L').getextrema()[1] > 195, y
    assert home.getpixel((83, 161)) == (103, 20, 34)
    assert home.getpixel((1128, 199)) == (20, 57, 148)
    assert home.getpixel((839, 550)) == (20, 57, 148)
    for x, width in [(874, 52), (938, 80), (1030, 122)]:
        buttons = get('album')
        # 含 1 像素描边，量取按钮的内部填充色。
        measure(buttons, (x-3, 62, x+width+3, 106), buttons.getpixel((x+4, 84)), (x+1, 69, x+width-1, 99))
    for x, y in [(100, 110), (100, 286), (318, 286), (100, 462)]:
        measure(get('album'), (x-7, y-10, x+212, y+122), mint, (x, y, x+206, y+116))
    assert get('multi').getpixel((108, 120)) != get('album').getpixel((108, 120))
    assert get('folders').getpixel((108, 120)) != get('album').getpixel((108, 120))
    # 取一段无遮挡的红蓝分界线。高斯模糊应让两色平滑过渡，且各副页的过渡一致。
    strip = (440, 55, 740, 67)
    sample = get('album').crop(strip)
    for name in (*pages, 'gear'):
        assert not ImageChops.difference(get(name).crop(strip), sample).getbbox(), name
    line = [sample.getpixel((i, 8))[2] for i in range(sample.width)]
    assert line[-1] - line[0] > 40 and len(set(line)) > 30
    assert max(abs(a - b) for a, b in zip(line, line[1:])) < 6
    assert home.getpixel((390, 158)) == (103, 20, 34) and home.getpixel((840, 158)) == (20, 57, 148)
    assert not ImageChops.difference(home.crop(strip), get('back').crop(strip)).getbbox()
    # 没有进行中的任务时，启动区上方不出现额外下载条。
    assert not ImageChops.difference(home, get('no-download')).getbbox()
    # 避开居中游戏栏的底部投影。
    assert home.crop((1050, 468, 1150, 496)).getextrema() == ((103, 103), (20, 20), (34, 34))
    assert storage.download(profile) is None
    assert not ImageChops.difference(get('settings'), get('gear')).crop((320, 120, 930, 510)).getbbox()
    # 首页时钟打开游玩统计，使用弹窗遮罩，不能切换成游戏库或停留在首页。
    assert get('clock').getpixel((390, 158)) not in [home.getpixel((390, 158)), get('library').getpixel((390, 158))]

    # 战绩样例默认打开角色总览。未展开便笺时就应显示树脂 94/200，切换游戏不沿用旧值。
    backup = Path(__file__).resolve().parents[1] / 'samples/battle.json'
    run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                        client=(1184, 668), delay=2, open=[str(backup)],
                        steps=['@home', wait_for_poster, 'delay=.6', 'resin',
                               '@daily', 'delay=.4', 'resin-details', '600,340', '@home-game2',
                               'delay=.5', 'no-note', '@home-game1', wait_for_poster, 'delay=.6', 'resin-back']))
    for name in ('resin', 'resin-details', 'resin-back'):
        # 便笺在入口左侧。首行是树脂与回满时间，下方是委托和宝钱两列数据。
        measure(get(name), (868, 106, 1081, 118), '#b7eaff', (875, 110, 969, 114))
        for box in [(980, 84, 1078, 103), (892, 141, 966, 158), (1002, 141, 1079, 158)]:
            assert get(name).crop(box).convert('L').getextrema()[1] > 210, (name, box)
    measure(get('resin-details'), (719, 299, 1075, 317), '#b7eaff', (727, 307, 884, 312))
    measure(get('resin-details'), (807, 362, 890, 393), '#6ee7b7', (826, 378, 864, 382))
    assert get('no-note').getpixel((910, 112)) != (183, 234, 255)
    check_flyout(get('resin'), get('resin-details'), 228, 440)
    diff = ImageChops.difference(home, get('resin'))
    assert not diff.crop((1104, 74, 1156, 164)).getbbox()
    assert not diff.crop((1100, 222, 1156, 446)).getbbox()

    # 小窗口内的长便笺只滚动卡片，角色栏和游戏列表留在原位。
    extra = json.loads(backup.read_text(encoding='utf-8'))
    note = next(r['data'] for r in extra['roles'][0]['records'] if r['api'] == 'dailyNote')
    note['archon_quest_progress'] = dict(is_open_archon_quest=True, list=[
        dict(chapter_num=f'第{i}章', chapter_title=f'测试长任务标题的换行显示 {i}', status='StatusOngoing')
        for i in range(1, 13)])
    # 同时提供周期积分和旧版拟合值，验证两种玩法共用的五位数上限。
    rail_role = json.loads(backup.with_name('star-rail.json').read_text(encoding='utf-8'))['roles'][0]
    rail_role['records'][0]['data'].update(
        rogue_tourn_weekly_unlocked=True, rogue_tourn_weekly_cur=18000, rogue_tourn_weekly_max=1000)
    extra['roles'].extend([
        rail_role,
        dict(game_biz='nap_cn', game_uid='123', region='prod_gf_cn', records=[dict(
            api='note', data=dict(energy=dict(progress=dict(current=100, max=240))))]),
    ])
    extended = profile / 'long-note.json'
    extended.write_text(json.dumps(extra), encoding='utf-8')
    run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                        client=(960, 620), delay=2, open=[str(extended)],
                        steps=['@home', wait_for_poster, 'delay=.6', '@daily', 'delay=.6', 'long-note',
                               lambda _, hwnd: wheel_at(hwnd, 705, 367), 'note-scroll', '336,388',
                               '@home-game2', '@daily', 'delay=.6', 'trailblaze', '336,388',
                               '@home-game3', '@daily', 'delay=.6', 'battery', '336,388', '@home-game1']))
    diff = ImageChops.difference(get('long-note', (960, 620)), get('note-scroll', (960, 620)))
    assert diff.crop((500, 250, 845, 580)).getbbox()
    assert not diff.crop((490, 180, 860, 232)).getbbox()
    assert not diff.crop((882, 202, 925, 418)).getbbox()

    # 彩色 SVG 若误用单色蒙版绘制，会丢失开拓力的紫蓝渐变、后备开拓力的青色和电池的黄色闪电。
    rail = get('trailblaze', (960, 620))
    battery = get('battery', (960, 620))
    def color_count(shot, box, matches):
        return sum(n for n, rgb in shot.crop(box).getcolors(1024) if matches(*rgb))

    # 完整上限的末位数字和右侧玩法说明均应落在同一张宽卡内。
    assert rail.crop((594, 515, 603, 531)).convert('L').getextrema()[1] > 210, 'period-score'
    for box in [(740, 490, 785, 505), (795, 490, 840, 505)]:
        assert rail.crop(box).convert('L').getextrema()[1] > 170, ('period-modes', box)

    resource = (510, 263, 536, 289)
    assert color_count(rail, resource, lambda r, g, b: b > 205 and r < 160 and g < 160) > 8
    assert color_count(rail, (824, 128, 844, 149), lambda r, g, b: r < 140 and g > 170 and b > 180) > 8
    assert color_count(battery, resource, lambda r, g, b: r > 215 and g > 145 and b < 85) > 8

    # 确保在首页和其他页面都能切换游戏，且菜单关闭时不会触发下方控件。
    def selected():
        return storage.read(profile)['selected']

    def exercise(_, hwnd):
        def choose(x, y, expected):
            click(hwnd, x, y)
            time.sleep(.45)
            current = selected()
            assert current == expected, (x, y, current, expected)

        choose(*toolbar(hwnd, 'home-game2'), 1)
        choose(*toolbar(hwnd, 'gacha'), 1)
        choose(*toolbar(hwnd, 'game3'), 2)
        choose(*toolbar(hwnd, 'home'), 2)
        choose(*toolbar(hwnd, 'home-game1'), 0)
        choose(*toolbar(hwnd, 'album'), 0)
        choose(*toolbar(hwnd, 'game2'), 1)

    run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                        client=(960, 620), delay=1.5, open=[], steps=[exercise]))
    # 未安装的游戏可以切换、查看安装选项，预览不会在游戏库生成占位记录。
    storage.seed(profile, dict(games=library[:2], selected=0, accounts=[]))
    run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                        client=(1184, 668), delay=1.5, open=[],
                        steps=[wait_for_poster, 'two-games', '@home-add2', '@catalog3', 'delay=2', 'preview',
                               '987,603', leave_control, 'delay=.4', 'options',
                               '40,450', leave_control, 'delay=.4', 'closed',
                               '@home-add2', '@catalog4', '987,603', leave_control, 'delay=.4', 'honkai3',
                               '40,450', '@home-add2', '@catalog5', '987,603', leave_control, 'delay=.4', 'petit-planet',
                               '40,450', '@home-add2', '@catalog7', leave_control, 'delay=1', 'kuro-preview',
                               '987,603', leave_control, 'delay=.4', 'kuro-options', '40,450',
                               '@home-game1', wait_for_poster, 'delay=.45', 'preview-back']))
    assert ImageChops.difference(get('preview'), get('options')).crop((240, 215, 944, 410)).getbbox()
    launch = (732, 490, 1156, 642)
    for a, b in [('two-games', 'preview-back'), ('preview', 'closed')]:
        assert not ImageChops.difference(get(a), get(b)).crop(launch).getbbox(), (a, b)
    # 鸣潮同时提供定位与下载，不显示米哈游便笺或语音包选项。
    local = get('kuro-preview')
    measure(local, (950, 580, 1152, 634), '#a78bfa', (956, 584, 1144, 628))
    assert local.crop((840, 590, 935, 620)).convert('L').getextrema()[1] > 235
    assert local.crop((1035, 80, 1142, 112)).convert('L').getextrema()[1] < 200
    assert ImageChops.difference(local, get('kuro-options')).crop((240, 215, 944, 410)).getbbox()
    # 崩坏3的语音随游戏安装，其他游戏可选择语言。
    for name in ['options', 'petit-planet']:
        assert ImageChops.difference(get(name), get('honkai3')).crop((570, 290, 845, 328)).getbbox()
    assert selected() == 0 and storage.download(profile) is None
    assert len(storage.read(profile)['games']) == 2

    def check_selection(index):
        def check(_, __):
            assert selected() == index, (selected(), index)
        return check

    def wheel(_, hwnd):
        wheel_at(hwnd, *toolbar(hwnd, 'home-game2', games=24))

    def switch_test(games, steps):
        storage.seed(profile, dict(games=games, selected=0, accounts=[]))
        run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                            client=(960, 620), delay=1.5, open=[], steps=steps))

    # 最小窗口也可以翻页选择第八款游戏，展开列表时点击外部只关闭菜单。
    games = library + [dict(name=name, path=str(profile / str(i) / 'missing.exe'),
                            seconds=0, last_played=None)
                       for i, name in enumerate(['崩坏3', '崩坏因缘精灵', '星布谷地', '鸣潮', '异环'], 3)]

    # 预约中的游戏也可以预览，不能触发安装。
    available = [games[i] for i in (0, 1, 2, 3, 5)]
    switch_test(available, [wait_for_poster, '@home-add5', '@catalog6', 'delay=.4', 'reservation', check_selection(0)])
    assert storage.download(profile) is None

    def choose_eighth(_, hwnd):
        for _ in range(2):
            click(hwnd, *toolbar(hwnd, 'home-next', games=8))
            time.sleep(.4)
        click(hwnd, *toolbar(hwnd, 'home-game3', games=8))
        # 切换到本地游戏后，等待内置背景解码完成，再比较菜单关闭前后的画面。
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            time.sleep(.2)
            pixel = capture(hwnd).getpixel((390, 158))
            if pixel[2] > pixel[0] and selected() == 7:
                return
        raise AssertionError('Timed out loading the local game background')

    switch_test(games, [wait_for_poster, 'eight-games', choose_eighth, check_selection(7),
                        leave_control, 'delay=.4', 'eighth-game', '@home-add8', 'more-games',
                        '760,555', leave_control, 'delay=.4', 'dismiss-games', check_selection(7)])
    with Image.open(shots / 'eighth-game.png') as before, Image.open(shots / 'dismiss-games.png') as after:
        assert not ImageChops.difference(before, after).getbbox(), 'Menu click reached launch button'
    assert storage.download(profile) is None

    # 滚轮只前进一格，箭头翻页。点击图标才会写入新的选中游戏。
    games.extend(dict(name=f'Game {i+1}', path=str(profile / str(i) / 'missing.exe'),
                      seconds=0, last_played=None) for i in range(8, 24))

    def browse(target):
        def select(_, hwnd):
            click(hwnd, *toolbar(hwnd, target, games=24))
            time.sleep(.3)
        return select

    switch_test(games, [wait_for_poster, 'many-games', '@home-add24', 'all-games', '@catalog5', check_selection(4),
                        'fifth-game', '@album', '912,593', '808,373', check_selection(3),
                        'fourth-game', '@home', wheel, check_selection(3), browse('home-game3'), check_selection(5),
                        browse('home-next'), check_selection(5), browse('home-game3'), check_selection(9),
                        '@home-add24', 'selected-in-list', '@catalog8', check_selection(11)])
    with Image.open(shots / 'many-games.png') as before, Image.open(shots / 'all-games.png') as after:
        check_flyout(before, after, 180, 440, add_y=418)
    print('Layout, navigation and blur checks passed')


if __name__ == '__main__':
    main()
