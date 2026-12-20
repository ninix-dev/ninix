"""离线测量 1184 × 668 客户区内的控件尺寸，检查各页的背景模糊效果。"""
import argparse
import ctypes as c
from ctypes import wintypes as w
import json
import time
from pathlib import Path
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
    library = [dict(name=name, path=str(profile / str(i) / 'missing.exe'), seconds=621120, last_played=None)
               for i, name in enumerate(['原神', '崩坏：星穹铁道', '绝区零'])]
    (profile / 'library.json').write_text(json.dumps(dict(games=library, selected=0, accounts=[], wallpaper=None)), encoding='utf-8')
    # 固定图片模式，避免视频回退提示覆盖待检查的下载状态区域。
    (profile / 'appearance.json').write_text(json.dumps(dict(
        offline=True, modes={game['path']: 'Picture' for game in library})), encoding='utf-8')
    cache = profile / 'feed'
    cache.mkdir()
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
    feed = dict(background='media-1111111111111111.png', icons=[], posts=posts,
                banners=[dict(image=banner, title='', url='')])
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

    def wait_for_poster(_, hwnd):
        # 限制 CPU 时海报的解码与模糊可能晚于窗口首帧。
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            if capture(hwnd).getpixel((390, 158)) == (103, 20, 34):
                return
            time.sleep(.2)
        raise AssertionError('Timed out loading the test poster')

    steps = [wait_for_poster, 'home', hover(45, 135), 'rail-open', hover(125, 135), 'rail-label',
             hover(125, 333), 'rail-gap', leave_control, 'delay=.48', 'rail-closed',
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

    def get(name):
        with Image.open(shots / (name + '.png')) as shot:
            assert shot.size == (1184, 668), (name, shot.size)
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
    for box in labels:
        assert home.crop(box).convert('L').getextrema()[1] < 235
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
    assert not json.loads((profile / 'appearance.json').read_text('utf-8'))['news_collapsed']
    # 面板下方可辨认背景分界线，且从两边逐渐向中间过渡。
    for edge, y, direction in [(445, 576, 1), (885, 593, -1)]:
        blue = [home.getpixel((edge + direction * dx, y))[2] for dx in (-36, -8, 8, 36)]
        assert blue[0] < blue[1] < blue[2] < blue[3] and blue[3] - blue[0] >= 35, (edge, blue)
    measure(home, (810, 521, 864, 577), '#a78bfa', (817, 528, 861, 572))
    for x in [839, 887, 935, 983, 1031, 1079]:
        # 没有图标的游戏用白色文字标识，未选中时透明度为 80%。
        assert home.crop((x-18, 532, x+18, 568)).convert('L').getextrema()[1] > 195, x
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
    for name in (*pages, 'gear', 'clock'):
        assert not ImageChops.difference(get(name).crop(strip), sample).getbbox(), name
    line = [sample.getpixel((i, 8))[2] for i in range(sample.width)]
    assert line[-1] - line[0] > 40 and len(set(line)) > 30
    assert max(abs(a - b) for a, b in zip(line, line[1:])) < 6
    assert home.getpixel((390, 158)) == (103, 20, 34) and home.getpixel((840, 158)) == (20, 57, 148)
    assert not ImageChops.difference(home.crop(strip), get('back').crop(strip)).getbbox()
    # 没有进行中的任务时，启动区上方不出现额外下载条。
    assert not ImageChops.difference(home, get('no-download')).getbbox()
    assert home.crop((1050, 452, 1150, 480)).getextrema() == ((103, 103), (20, 20), (34, 34))
    assert not (profile / 'download.json').exists()
    for a, b in [('settings', 'gear'), ('library', 'clock')]:
        assert not ImageChops.difference(get(a), get(b)).crop((320, 120, 930, 510)).getbbox(), (a, b)
    # 确保在首页和其他页面都能切换游戏，且菜单关闭时不会触发下方控件。
    def selected():
        return json.loads((profile / 'library.json').read_text('utf-8'))['selected']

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
    (profile / 'library.json').write_text(json.dumps(dict(games=library[:2], selected=0, accounts=[])), encoding='utf-8')
    run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                        client=(1184, 668), delay=1.5, open=[],
                        steps=[wait_for_poster, 'two-games', '@home-game3', 'delay=2', 'preview',
                               '987,603', leave_control, 'delay=.4', 'options',
                               '40,450', leave_control, 'delay=.4', 'closed',
                               '@home-game4', '987,603', leave_control, 'delay=.4', 'honkai3',
                               '40,450', '@home-game5', '987,603', leave_control, 'delay=.4', 'petit-planet',
                               '40,450', '@home-game1', wait_for_poster, 'delay=.45', 'preview-back']))
    assert ImageChops.difference(get('preview'), get('options')).crop((240, 215, 944, 410)).getbbox()
    launch = (732, 490, 1156, 642)
    for a, b in [('two-games', 'preview-back'), ('preview', 'closed')]:
        assert not ImageChops.difference(get(a), get(b)).crop(launch).getbbox(), (a, b)
    # 崩坏3的语音随游戏安装，其他游戏可选择语言。
    for name in ['options', 'petit-planet']:
        assert ImageChops.difference(get(name), get('honkai3')).crop((570, 290, 845, 328)).getbbox()
    assert selected() == 0 and not (profile / 'download.json').exists()
    assert len(json.loads((profile / 'library.json').read_text('utf-8'))['games']) == 2

    def check_selection(index):
        def check(_, __):
            assert selected() == index, (selected(), index)
        return check

    def wheel(_, hwnd):
        # WM_MOUSEWHEEL 的坐标相对于屏幕，仅向测试窗口投递消息。
        point = w.POINT(830, 502)
        assert user.ClientToScreen(hwnd, c.byref(point))
        user.PostMessageW(hwnd, 0x200, 0, (502 << 16) | 830)
        time.sleep(.1)
        user.PostMessageW(hwnd, 0x20a, (-120 & 0xffff) << 16, (point.y << 16) | (point.x & 0xffff))
        time.sleep(.35)

    def switch_test(games, steps):
        (profile / 'library.json').write_text(
            json.dumps(dict(games=games, selected=0, accounts=[])), encoding='utf-8')
        run(SimpleNamespace(exe=args.exe, profile=profile, output=shots, reference=None,
                            client=(960, 620), delay=1.5, open=[], steps=steps))

    # 最小窗口也可以直接选择第八款游戏，展开列表时点击外部只关闭菜单。
    games = library + [dict(name=name, path=str(profile / str(i) / 'missing.exe'),
                            seconds=0, last_played=None)
                       for i, name in enumerate(['崩坏3', '崩坏因缘精灵', '星布谷地', '鸣潮', '异环'], 3)]

    # 预约中的游戏也可以预览，不能触发安装。
    available = [games[i] for i in (0, 1, 2, 3, 5)]
    switch_test(available, [wait_for_poster, '@home-game6', 'delay=.4', 'reservation', check_selection(0)])
    assert not (profile / 'download.json').exists()

    def choose_eighth(_, hwnd):
        click(hwnd, *toolbar(hwnd, 'home-game8', games=8))
        # 切换到本地游戏后，等待内置背景解码完成，再比较菜单关闭前后的画面。
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            time.sleep(.2)
            pixel = capture(hwnd).getpixel((390, 158))
            if pixel[2] > pixel[0] and selected() == 7:
                return
        raise AssertionError('Timed out loading the local game background')

    switch_test(games, [wait_for_poster, 'eight-games', choose_eighth, check_selection(7),
                        leave_control, 'delay=.4', 'eighth-game', '906,502', 'more-games',
                        '760,555', leave_control, 'delay=.4', 'dismiss-games', check_selection(7)])
    with Image.open(shots / 'eighth-game.png') as before, Image.open(shots / 'dismiss-games.png') as after:
        assert not ImageChops.difference(before, after).getbbox(), 'Menu click reached launch button'
    assert not (profile / 'download.json').exists()

    # 滚轮只前进一格，箭头翻页。点击图标才会写入新的选中游戏。
    games.extend(dict(name=f'Game {i+1}', path=str(profile / str(i) / 'missing.exe'),
                      seconds=0, last_played=None) for i in range(8, 24))
    switch_test(games, [wait_for_poster, 'many-games', '906,502', 'all-games', '580,329', check_selection(4),
                        'fifth-game', '@album', '912,593', '808,373', check_selection(3),
                        'fourth-game', '@home', wheel, check_selection(3), '830,502', check_selection(7),
                        '866,502', check_selection(7), '830,502', check_selection(17),
                        '906,502', 'selected-in-list', '580,329', check_selection(16)])
    print('Layout, navigation and blur checks passed')


if __name__ == '__main__':
    main()
