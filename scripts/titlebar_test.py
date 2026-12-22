"""验证主窗口原生命中、固定尺寸和退出行为。只向临时游戏库的测试窗口发消息。"""
import argparse
import ctypes as c
from ctypes import wintypes as w
import json
from pathlib import Path
import time
from types import SimpleNamespace

from continuity_test import video_profile
import storage_fixture as storage
from window_test import capture, click, resize_client, run, toolbar, user

HTCAPTION, HTMINBUTTON, HTCLOSE = 2, 8, 20
WM_MOUSEMOVE, WM_NCMOUSEMOVE = 0x200, 0xA0
WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCLBUTTONDBLCLK = 0x84, 0xA1, 0xA2, 0xA3


def wait(check):
    end = time.monotonic() + 4
    while not check():
        assert time.monotonic() < end, '窗口未按预期变化'
        time.sleep(.05)


def screen_pos(hwnd, x):
    pt = w.POINT(x, 24)
    assert user.ClientToScreen(hwnd, c.byref(pt))
    return (pt.y & 0xffff) << 16 | (pt.x & 0xffff)


def query_hit(hwnd, pos):
    # GPUI 按最近的鼠标位置识别控件，且会忽略重复的 WM_MOUSEMOVE。
    # 用非客户区消息同步屏幕坐标，不把预期的命中值传给窗口。
    user.SendMessageW(hwnd, WM_NCMOUSEMOVE, 0, pos)
    return user.SendMessageW(hwnd, WM_NCHITTEST, 0, pos)


def hit(hwnd, part, name, *, interrupt=False):
    rect = w.RECT()
    assert user.GetClientRect(hwnd, c.byref(rect))
    x = rect.right - {HTCLOSE: 24, HTMINBUTTON: 72, HTCAPTION: 144}[part]
    pos = screen_pos(hwnd, x)
    user.SendMessageW(hwnd, WM_MOUSEMOVE, 0, 24 << 16 | x)
    # 先等悬停触发的重绘结束，再跨多个视频帧检查原生命中区域。
    for sample, delay in enumerate((.23, .05, .05), 1):
        time.sleep(delay)
        if interrupt:
            # 模拟采样间隙移到关闭按钮或内容区，不移动系统光标。
            if sample == 2:
                user.SendMessageW(hwnd, WM_NCMOUSEMOVE, 0, screen_pos(hwnd, rect.right - 24))
            elif sample == 3:
                user.SendMessageW(hwnd, WM_MOUSEMOVE, 0, 310 << 16 | 648)
        before, after = w.POINT(), w.POINT()
        tracked = user.GetCursorPos(c.byref(before))
        actual = query_hit(hwnd, pos)
        # 两条消息之间仍可能插入真实输入。仅在光标确实移动时补采一次。
        if actual != part and tracked and user.GetCursorPos(c.byref(after)):
            if (before.x, before.y) != (after.x, after.y):
                actual = query_hit(hwnd, pos)
        assert actual == part, f'{name} 第 {sample} 次采样 ({x}, 24) 命中 {actual}，预期 {part}'
    return pos


def press(hwnd, part):
    pos = hit(hwnd, part, '按下标题栏按钮')
    user.SendMessageW(hwnd, WM_NCLBUTTONDOWN, part, pos)
    user.SendMessageW(hwnd, WM_NCLBUTTONUP, part, pos)


def exercise(proc, hwnd):
    assert user.GetDpiForWindow(hwnd) == 96, '本测试要求 Windows 缩放 100%'
    user.GetWindowDpiAwarenessContext.restype = c.c_void_p
    user.GetAwarenessFromDpiAwarenessContext.argtypes = [c.c_void_p]
    assert user.GetAwarenessFromDpiAwarenessContext(user.GetWindowDpiAwarenessContext(hwnd)) == 2
    # WS_THICKFRAME 和 WS_MAXIMIZEBOX 均禁用，保留 WS_MINIMIZEBOX。
    style = user.GetWindowLongW(hwnd, -16)
    assert not style & (0x40000 | 0x10000) and style & 0x20000, hex(style)
    rect = w.RECT()
    assert user.GetClientRect(hwnd, c.byref(rect)) and (rect.right, rect.bottom) == (1184, 668)
    pos = hit(hwnd, HTCAPTION, '首页', interrupt=True)
    user.SendMessageW(hwnd, WM_NCLBUTTONDBLCLK, HTCAPTION, pos)
    user.PostMessageW(hwnd, 0x112, 0xF030, 0)  # WM_SYSCOMMAND / SC_MAXIMIZE
    time.sleep(.3)
    assert not user.IsZoomed(hwnd)
    assert user.GetClientRect(hwnd, c.byref(rect)) and (rect.right, rect.bottom) == (1184, 668)
    # 模拟窗口被外部布局工具改小，移动结束后应按当前显示器重新计算目标尺寸。
    resize_client(hwnd, 970, 620)
    user.PostMessageW(hwnd, 0x232, 0, 0)  # WM_EXITSIZEMOVE
    wait(lambda: user.GetClientRect(hwnd, c.byref(rect)) and (rect.right, rect.bottom) == (1184, 668))
    menu = dict(library=84, tools=122, background=160)
    for name in ['home', 'album', 'gacha', 'battle', 'ledger', 'odes', *menu, 'settings']:
        if name in menu:
            click(hwnd, *toolbar(hwnd, 'menu'))
            time.sleep(.18)
            click(hwnd, 114, menu[name])
        elif name != 'home':
            click(hwnd, *toolbar(hwnd, name))
        time.sleep(.4)
        for area in (HTMINBUTTON, HTCLOSE, HTCAPTION):
            hit(hwnd, area, name)
        print(name, '标题栏命中正常', flush=True)
    press(hwnd, HTMINBUTTON)
    wait(lambda: user.IsIconic(hwnd))
    user.ShowWindow(hwnd, 9)  # SW_RESTORE
    wait(lambda: not user.IsIconic(hwnd))
    time.sleep(.5)
    press(hwnd, HTCLOSE)
    assert proc.wait(timeout=5) == 0


def tray(proc, hwnd, profile):
    click(hwnd, *toolbar(hwnd, 'battle'))
    time.sleep(.65)
    press(hwnd, HTCLOSE)
    wait(lambda: not user.IsWindowVisible(hwnd))
    assert proc.poll() is None
    user.PostMessageW(hwnd, 0x8361, 1, 0x202)
    wait(lambda: user.IsWindowVisible(hwnd))
    hit(hwnd, HTMINBUTTON, '从托盘恢复')
    # 仅在测试中临时增高客户区，复用游戏设置回归的退出开关坐标。
    resize_client(hwnd, 1184, 880)
    time.sleep(.25)
    click(hwnd, *toolbar(hwnd, 'settings'))
    time.sleep(.6)
    capture(hwnd).save(profile/'screens'/'tray-settings.png')
    click(hwnd, 895, 761)
    wait(lambda: not json.loads((storage.data(profile)/'settings.json').read_text('utf8')).get('close_to_tray'))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    parser.add_argument('--ffmpeg', default='ffmpeg')
    args = parser.parse_args()
    profile = video_profile(args.ffmpeg)
    opts = dict(exe=args.exe, profile=profile, output=profile/'screens', reference=None,
                size=None, delay=1.3, open=[])
    run(SimpleNamespace(**opts, steps=[exercise]))
    (storage.data(profile)/'settings.json').write_text(json.dumps(dict(offline=True,close_to_tray=True)))
    run(SimpleNamespace(**opts, steps=[lambda proc, hwnd: tray(proc, hwnd, profile)]))
    print('固定尺寸、最小化、退出与托盘恢复通过')


if __name__ == '__main__':
    main()
