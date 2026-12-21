"""在 Windows 上离线测试账号切换、恢复和退出，只向新建的测试库写入模拟数据。"""
import argparse
import ctypes as c
from ctypes import wintypes as w
import json
from pathlib import Path
import storage_fixture as storage
from tempfile import mkdtemp
import time
from types import SimpleNamespace

from PIL import ImageChops, ImageStat
from window_test import toolbar, capture, click, run, user


class Blob(c.Structure):
    _fields_ = [('length', w.DWORD), ('data', c.c_void_p)]


def protected_fixture(filename, payload):
    plain = json.dumps(payload, ensure_ascii=False).encode()
    entropy = ('Ninix/private/v1/' + filename).encode()
    data = c.create_string_buffer(plain)
    purpose = c.create_string_buffer(entropy)
    src = Blob(len(plain), c.addressof(data))
    label = Blob(len(entropy), c.addressof(purpose))
    output = Blob()
    if not c.windll.crypt32.CryptProtectData(c.byref(src), None, c.byref(label), None, None, 1, c.byref(output)):
        raise c.WinError()
    try:
        return c.string_at(output.data, output.length)
    finally:
        c.windll.kernel32.LocalFree(c.c_void_p(output.data))


def sample(uid, name, full):
    return dict(id=uid, nickname=name, avatar=None, enabled=False,
                records=f'account_id_v2={uid}; cookie_token_v2=sample',
                launch='mid=demo; stoken=sample' if full else '', selected_roles={}, bindings=[])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path('target/release/ninix.exe'))
    args = parser.parse_args()
    Path('target').mkdir(exist_ok=True)
    root = Path(mkdtemp(prefix='profile-qa-', dir=Path('target').resolve()))
    print('Profile test directory', root, flush=True)
    opts = dict(exe=args.exe, profile=root, output=root/'screens', client=(1184, 668), reference=None, delay=1.6, open=[])
    (storage.data(root) / 'settings.json').write_text(json.dumps(dict(offline=True, theme='Furina', modes={})))
    account = storage.data(root) / 'credentials/miyoushe.bin'
    authorization = storage.data(root) / 'credentials/gacha-authorization.bin'
    authorization.write_bytes(protected_fixture(authorization.name, {}))
    first = sample('123456789', '星海旅人', True)
    second = sample('987654321', '示例账号', False)
    before = protected_fixture(account.name, dict(current=0, members=[first]))
    account.write_bytes(before)
    frames = {}

    def shot(hwnd, name):
        user.PostMessageW(hwnd, 0x200, 0, (150 << 16) | 420)
        time.sleep(.45)
        frames[name] = capture(hwnd)
        frames[name].save(root / 'screens' / (name + '.png'))

    def open_card(hwnd, name):
        click(hwnd, *toolbar(hwnd, 'profile'))
        shot(hwnd, name)

    def enable(_, hwnd):
        open_card(hwnd, 'off')
        click(hwnd, 236, 516)
        shot(hwnd, 'on')
        assert account.read_bytes() != before, 'Switch did not commit'
        assert b'123456789' not in account.read_bytes()
        click(hwnd, 28, 178)
        shot(hwnd, 'outside')
        open_card(hwnd, 'return')

    run(SimpleNamespace(**opts, steps=[enable]))
    stable = account.read_bytes()

    def logout(_, hwnd):
        open_card(hwnd, 'restored')
        assert account.read_bytes() == stable
        box = (195, 501, 412, 541)
        diff = lambda a, b: max(ImageStat.Stat(ImageChops.difference(frames[a].crop(box), frames[b].crop(box))).mean)
        assert diff('off', 'on') > 1
        assert diff('on', 'return') < 1 and diff('on', 'restored') < 1
        click(hwnd, 398, 362)
        shot(hwnd, 'logout')
        assert not account.exists() and not authorization.exists(), 'Logout left a saved session'

    run(SimpleNamespace(**opts, steps=[logout]))
    run(SimpleNamespace(**opts, steps=[lambda _, hwnd: open_card(hwnd, 'signed-out')]))
    assert not account.exists() and not (root/'cache/webview2/login').exists()
    menu_box = (184, 338, 364, 420)
    assert max(ImageStat.Stat(ImageChops.difference(frames['restored'].crop(menu_box),
                                                    frames['signed-out'].crop(menu_box))).mean) > 5
    data = protected_fixture(account.name, dict(current=0, members=[first, second]))
    account.write_bytes(data)

    def change(_, hwnd):
        open_card(hwnd, 'accounts')
        click(hwnd, 304, 574)
        open_card(hwnd, 'switched')
        assert account.read_bytes() != data, 'Switching failed'
        saved = account.read_bytes()
        # 旧版没有游戏会话时写入的 false 不是手动选择，升级后默认开启。
        toggle = (213, 515, 253, 537)
        def same_switch(a, b):
            return max(ImageStat.Stat(ImageChops.difference(frames[a].crop(toggle),
                                                           frames[b].crop(toggle))).mean) < 1
        assert same_switch('off', 'accounts')
        assert same_switch('on', 'switched')
        click(hwnd, 236, 516)
        shot(hwnd, 'limited-off')
        assert same_switch('off', 'limited-off')
        assert account.read_bytes() != saved
        saved = account.read_bytes()
        click(hwnd, 364, 362)
        shot(hwnd, 'add')
        assert max(ImageStat.Stat(ImageChops.difference(frames['signed-out'].crop(menu_box),
                                                        frames['add'].crop(menu_box))).mean) < 1
        click(hwnd, *toolbar(hwnd, 'cookie-login'))
        shot(hwnd, 'manual')
        assert max(ImageStat.Stat(ImageChops.difference(frames['manual'], frames['add'])).mean) > 5
        click(hwnd, 753, 450)
        shot(hwnd, 'cancel-add')
        assert max(ImageStat.Stat(ImageChops.difference(frames['manual'], frames['cancel-add'])).mean) > 5
        assert account.read_bytes() == saved and not (root / 'cache/webview2/login').exists()

    run(SimpleNamespace(**opts, steps=[change]))
    print('Profile, toggle, restart, logout, multi-account and cancelled add checks passed')


if __name__ == '__main__':
    main()
