"""使用独立的测试目录，只对本脚本启动的 Ninix 进程截图和模拟操作。"""
import argparse
import ctypes as c
from ctypes import wintypes as w
import os
from pathlib import Path
from statistics import median
import subprocess
import time

from PIL import Image, ImageChops, ImageStat

user = c.WinDLL('user32', use_last_error=True)
gdi = c.WinDLL('gdi32', use_last_error=True)
user.SetProcessDpiAwarenessContext(c.c_void_p(-4))
user.GetDC.restype = gdi.CreateCompatibleDC.restype = gdi.CreateCompatibleBitmap.restype = gdi.SelectObject.restype = c.c_void_p
user.GetDC.argtypes = [w.HWND]
gdi.CreateCompatibleDC.argtypes = [w.HDC]
gdi.CreateCompatibleBitmap.argtypes = [w.HDC, c.c_int, c.c_int]
gdi.SelectObject.argtypes = [w.HDC, w.HANDLE]
gdi.GetDIBits.argtypes = [w.HDC, w.HANDLE, w.UINT, w.UINT, c.c_void_p, c.c_void_p, w.UINT]
user.PrintWindow.argtypes = [w.HWND, w.HDC, w.UINT]
user.ReleaseDC.argtypes = [w.HWND,w.HDC]
gdi.DeleteObject.argtypes = gdi.DeleteDC.argtypes = [w.HANDLE]


def window_for(proc, dialog=False):
    results = []
    @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def collect(hwnd, _):
        pid = w.DWORD()
        user.GetWindowThreadProcessId(hwnd, c.byref(pid))
        if pid.value == proc.pid and user.IsWindowVisible(hwnd):
            title = c.create_unicode_buffer(128)
            if dialog:
                user.GetClassNameW(hwnd, title, 128)
            else:
                user.GetWindowTextW(hwnd, title, 128)
            if title.value == ('#32770' if dialog else 'Ninix'):
                results.append(hwnd)
        return True
    user.EnumWindows(collect, 0)
    return results[0] if results else None


def capture(hwnd):
    rect = w.RECT()
    user.GetClientRect(hwnd, c.byref(rect))
    width, height = rect.right, rect.bottom
    dc = user.GetDC(hwnd)
    dest = gdi.CreateCompatibleDC(dc)
    bmp = gdi.CreateCompatibleBitmap(dc, width, height)
    old = gdi.SelectObject(dest, bmp)
    try:
        if not user.PrintWindow(hwnd, dest, 3):
            raise OSError('PrintWindow failed')
        gdi.SelectObject(dest, old)
        buf = c.create_string_buffer(width * height * 4)
        header = (c.c_int * 10)(40, width, -height, (32 << 16) | 1)
        if not gdi.GetDIBits(dest, bmp, 0, height, buf, header, 0):
            raise OSError('GetDIBits failed')
        return Image.frombytes('RGB', (width,height), buf.raw, 'raw','BGRX')
    finally:
        gdi.DeleteObject(bmp)
        gdi.DeleteDC(dest)
        user.ReleaseDC(hwnd, dc)


def resize_client(hwnd, width=1280, height=720):
    # 仅供测试模拟不同客户区。窗口首次显示后还会按 DPI 校正一次尺寸。
    outer, inner = w.RECT(), w.RECT()
    for _ in range(4):
        if not user.GetWindowRect(hwnd, c.byref(outer)) or not user.GetClientRect(hwnd, c.byref(inner)):
            raise c.WinError()
        if not user.SetWindowPos(hwnd, 0, 0, 0, width + outer.right - outer.left - inner.right,
                                 height + outer.bottom - outer.top - inner.bottom, 6):
            raise c.WinError()
        time.sleep(.16)
        if user.GetClientRect(hwnd, c.byref(inner)) and (inner.right, inner.bottom) == (width, height):
            return
    raise AssertionError(('测试客户区尺寸不匹配', (width, height), (inner.right, inner.bottom)))


def toolbar(hwnd, target, games=None):
    """定位侧栏、标题栏和游戏头像。首页用 home-game1，其他页面用 game1。"""
    rect = w.RECT()
    if not user.GetClientRect(hwnd, c.byref(rect)):
        raise c.WinError()
    width = rect.right
    if games is None:
        games = 3
    if target == 'game-settings':
        return width - 62, rect.bottom - 62
    if target == 'daily':
        return width - 120, 98
    if target == 'menu':
        return 58, 27
    tab = min(46, max(32, (rect.bottom - 347) // 8))
    if target in ('settings', 'profile', 'web-login', 'cookie-login'):
        account_top = 98 + 6 * tab
        if target.endswith('-login'):
            return 274, account_top + (24 if target == 'web-login' else 59)
        return 45, account_top + 5 + tab // 2 + (tab + 2 if target == 'settings' else 0)
    if target.startswith('catalog'):
        index = int(target[7:]) - 1
        return width - 452 + index % 2 * 230, 261 + index // 2 * 52
    if target.startswith(('home-game', 'home-add', 'home-next')):
        add = target.startswith('home-add')
        next_page = target.startswith('home-next')
        count = int(target[8:]) if add else games
        # 头像与添加键整体居中，上下各预留 174 像素，翻页时再留出两个箭头。
        slot = 56
        room = rect.bottom - 2 * 174 - slot
        arrows = count > min(12, room // slot)
        visible = min(count, 12, (room - 48 * arrows) // slot)
        top = (rect.bottom - (visible + 1) * slot - 48 * arrows) // 2
        if add:
            return width - 56, top + 28 + visible * slot + 48 * arrows
        if next_page:
            assert arrows
            return width - 56, top + 40 + visible * slot
        index = int(target.split('game')[-1]) - 1
        assert 0 <= index < visible, (target, visible)
        return width - 56, top + 32 + 24 * arrows + index * slot
    if target.startswith('game'):
        slot = int(target.split('game')[-1])
        grid = 46 if games > 3 else 0
        right = width - 28 - grid
        room = width - 320 - grid
        visible = games
        if games > min(12, room // 40):
            visible = min(12, (room - 48) // 40)
            right -= 24
        assert 1 <= slot <= visible, (target, visible)
        return right - 20 - (visible - slot) * 40, rect.bottom - 27
    tabs = ('home', 'album', 'gacha', 'battle', 'ledger', 'odes')
    return 45, 73 + tabs.index(target) * (tab + 2) + tab // 2


def click(hwnd, x, y):
    pt = (y << 16) | x
    for message, keys in [(0x200,0), (0x201,1), (0x202,0)]:
        user.PostMessageW(hwnd,message,keys,pt)
        time.sleep(.07)


def choose(proc, target):
    # Windows 通用文件对话框的文件名组合框内嵌了 Edit 输入框。
    deadline = time.perf_counter()+6
    while time.perf_counter()<deadline:
        dialog=window_for(proc, True)
        combo=user.GetDlgItem(dialog,1148) if dialog else 0
        edit=user.FindWindowExW(combo,0,'Edit',None) if combo else 0
        if edit:
            time.sleep(.25)
            user.SendMessageW(edit, 12, 0, c.c_wchar_p(str(Path(target).resolve())))
            user.PostMessageW(dialog,273,1,user.GetDlgItem(dialog,1))
            time.sleep(.75)
            if user.IsWindow(dialog):
                raise RuntimeError('Selection failed')
            return
        time.sleep(.05)
    raise RuntimeError('No Ninix file dialog to select from')


def run(opts):
    opts.output.mkdir(exist_ok=True, parents=True)
    reference = Image.open(opts.reference).convert('RGB') if opts.reference else None
    start = time.perf_counter()
    proc = subprocess.Popen([opts.exe.resolve(), *opts.open],env={**os.environ, 'NINIX_DATA_DIR': str(opts.profile.resolve())})
    hwnd = None
    try:
        while proc.poll() is None and time.perf_counter()-start < 15:
            hwnd = window_for(proc)
            if hwnd:
                break
            time.sleep(.005)
        if not hwnd:
            raise RuntimeError(f'No visible Ninix window (exit {proc.poll()})')
        elapsed = time.perf_counter()-start
        if getattr(opts, 'client', None):
            resize_client(hwnd, *opts.client)
        elif opts.size:
            user.SetWindowPos(hwnd, 0, 0, 0, *map(int,opts.size.split('x')), 6)
        matched = None
        if reference:
            while time.perf_counter()-start < elapsed + opts.delay:
                frame = capture(hwnd)
                if frame.size == reference.size:
                    diff = ImageChops.difference(frame, reference)
                    if max(ImageStat.Stat(diff).mean) < 1:
                        matched = time.perf_counter()-start
                        print(f'Home reference matched at {matched*1000:.0f} ms')
                        break
                time.sleep(.01)
            if matched is None:
                raise RuntimeError('Home did not match the reference before the sampling deadline')
        time.sleep(max(0, start + elapsed + opts.delay - time.perf_counter()))
        if proc.poll() is not None:
            raise RuntimeError(f'Unexpected exit {proc.returncode}')

        class Counters(c.Structure):
            _fields_ = [('size', w.DWORD),('faults', w.DWORD)] + [(k,c.c_size_t) for k in ['peak','rss','peak_paged','paged','peak_np','np','pagefile','peak_file','private']]

        mem = Counters()
        mem.size = c.sizeof(mem)
        if not c.windll.psapi.GetProcessMemoryInfo(w.HANDLE(int(proc._handle)),c.byref(mem),mem.size):
            raise OSError('GetProcessMemoryInfo failed')
        print(f'Visible window {elapsed*1000:.0f} ms; after {opts.delay}s working set {mem.rss/2**20:.1f} MiB, private commit {mem.private/2**20:.1f} MiB')
        for step in opts.steps:
            if callable(step):
                step(proc, hwnd)
            elif step.startswith('file='):
                choose(proc,step[5:])
            elif step.startswith('delay='):
                time.sleep(float(step[6:]))
            elif step.startswith('@'):
                count = None
                if step.startswith(('@home-game', '@game')) and step != '@game-settings':
                    import storage_fixture
                    count = len(storage_fixture.read(opts.profile, records=False)['games'])
                click(hwnd, *toolbar(hwnd, step[1:], games=count))
                # 移出侧栏，避免展开的文字遮住下一页的内容。
                user.PostMessageW(hwnd, 0x200, 0, (310 << 16) | 3)
                time.sleep(.25)
            elif ',' in step:
                click(hwnd,*map(int,step.split(',')))
                time.sleep(.25)
            else:
                shot = capture(hwnd)
                shot.save(opts.output / (step+'.png'))
                print(step,shot.size,shot.getextrema())
        return elapsed*1000, mem.rss/2**20, mem.private/2**20, matched*1000 if matched else None
    finally:
        dialog = window_for(proc, True)
        if dialog:
            user.PostMessageW(dialog,0x10,0,0)
        if hwnd:
            user.PostMessageW(hwnd,0x10,0,0)
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.terminate()
            proc.wait()
        if proc.returncode:
            raise RuntimeError(f'Ninix exit {proc.returncode}')


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe',type=Path,default=Path('target/release/ninix.exe'))
    parser.add_argument('--profile',type=Path,default=Path('target/test-profile'))
    parser.add_argument('--output',type=Path,default=Path('target/screens'))
    parser.add_argument('--delay',type=float,default=2)
    parser.add_argument('--repeat',type=int,default=1)
    parser.add_argument('--reference',type=Path,help='Previously captured home at the same size and DPI')
    parser.add_argument('--size')
    parser.add_argument('--open',action='append',default=[])
    parser.add_argument('steps',nargs='*',default=['home'])
    opts = parser.parse_args()
    if opts.repeat < 1 or (opts.repeat > 1 and (opts.open or opts.steps != ['home'])):
        parser.error('--repeat is only for startup measurements without actions')
    samples = [run(opts) for _ in range(opts.repeat)]
    if len(samples)>1:
        for label, values in zip(['Visible ms','Working set MiB','Private commit MiB','Reference ms'],zip(*samples)):
            if None not in values:
                print(f'{label} median {median(values):.1f} ({min(values):.1f}–{max(values):.1f})')
