"""用已构建的 Release 程序在临时目录验证打包与校验，不接触现有发行包。"""
import ctypes
from hashlib import sha256
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import time
import unittest
from unittest.mock import patch
from uuid import uuid4
import winreg
from zipfile import ZipFile

import package


class PackageTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.meta = json.loads(subprocess.check_output([
            'cargo', 'metadata', '--format-version', '1', '--locked', '--offline',
            '--filter-platform', 'x86_64-pc-windows-msvc'], cwd=package.ROOT))
        cls.version = next(p['version'] for p in cls.meta['packages'] if p['name'] == 'ninix')
        cls.release = Path(cls.meta['target_directory']) / 'release'

    def test_reject_mismatched_or_swapped_binaries(self):
        for name, description, other in [('ninix.exe', 'Ninix Game Launcher', 'Ninix Game Installer'),
                                         ('ninix-install.exe', 'Ninix Game Installer', 'Ninix Game Launcher')]:
            binary = self.release / name
            package.validate_binary(binary, self.version, description)
            with self.assertRaisesRegex(ValueError, 'ProductVersion'):
                package.validate_binary(binary, self.version + '.old', description)
            with self.assertRaisesRegex(ValueError, 'FileDescription'):
                package.validate_binary(binary, self.version, other)

    def check_setup(self, setup, bundle, target):
        # 临时应用 ID 使开始菜单和卸载注册项与用户安装完全隔离。
        key = rf'Software\Microsoft\Windows\CurrentVersion\Uninstall\{package.APP_ID}'
        programs = ctypes.create_unicode_buffer(260)
        self.assertEqual(ctypes.windll.shell32.SHGetFolderPathW(None, 2, None, 0, programs), 0)
        shortcut = Path(programs.value) / f'{package.APP_ID}.lnk'
        self.assertFalse(shortcut.exists())
        flags = winreg.KEY_READ | winreg.KEY_WOW64_64KEY
        with self.assertRaises(FileNotFoundError):
            winreg.OpenKey(winreg.HKEY_CURRENT_USER, key, 0, flags)
        try:
            target.mkdir()
            other = target / '其他文件.txt'
            other.write_bytes(b'keep')
            # NSIS 将末尾 /D= 后的整段文本视为路径，带空格时也不能给参数加引号。
            command = f'"{setup}" /S /D={target}'
            self.assertEqual(subprocess.run(command, timeout=30).returncode, 3)
            self.assertEqual(list(target.iterdir()), [other])
            other.unlink()
            subprocess.run(command, check=True, timeout=30)
            uninstall = target / 'Uninstall.exe'
            self.assertTrue(uninstall.is_file() and shortcut.is_file())
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key, 0, flags) as entry:
                self.assertEqual(winreg.QueryValueEx(entry, 'DisplayVersion')[0], self.version)
                self.assertEqual(winreg.QueryValueEx(entry, 'InstallLocation')[0], str(target))
                self.assertEqual(winreg.QueryValueEx(entry, 'UninstallString')[0], f'"{uninstall}"')
            with ZipFile(bundle) as archive:
                files = {Path(n).relative_to(bundle.stem): archive.read(n) for n in archive.namelist()}
            self.assertEqual({p.relative_to(target) for p in target.rglob('*') if p.is_file()},
                             {*files, Path('Uninstall.exe')})
            for name, content in files.items():
                self.assertEqual((target / name).read_bytes(), content)
            kept = ['config.ini', 'data/ninix.db', 'cache/demo.jpg', 'docs/其他文件.txt']
            for name in kept:
                file = target / name
                file.parent.mkdir(exist_ok=True)
                file.write_bytes(b'keep')
            # 组件被占用时不能先替换主程序。
            (target / 'Ninix.exe').write_bytes(b'old')
            helper = target / 'ninix-install.exe'
            kernel = ctypes.WinDLL('kernel32')
            kernel.CreateFileW.restype = ctypes.c_void_p
            handle = kernel.CreateFileW(str(helper), 0x80000000, 0, None, 3, 0, None)
            self.assertNotEqual(handle, ctypes.c_void_p(-1).value)
            try:
                self.assertEqual(subprocess.run(command, timeout=30).returncode, 4)
                self.assertEqual((target / 'Ninix.exe').read_bytes(), b'old')
            finally:
                kernel.CloseHandle(ctypes.c_void_p(handle))
            subprocess.run([setup, '/S'], check=True, timeout=30)
            for name, content in files.items():
                self.assertEqual((target / name).read_bytes(), content)

            def remove():
                subprocess.run([uninstall, '/S'], check=True, timeout=30)
                deadline = time.monotonic() + 15
                while time.monotonic() < deadline:
                    try:
                        winreg.OpenKey(winreg.HKEY_CURRENT_USER, key, 0, flags).Close()
                    except FileNotFoundError:
                        break
                    time.sleep(.1)
                self.assertFalse(uninstall.exists())
                with self.assertRaises(FileNotFoundError):
                    winreg.OpenKey(winreg.HKEY_CURRENT_USER, key, 0, flags)

            remove()
            self.assertFalse(shortcut.exists())
            self.assertEqual({p.relative_to(target).as_posix() for p in target.rglob('*') if p.is_file()},
                             set(kept))
            for name in kept:
                self.assertEqual((target / name).read_bytes(), b'keep')
            # 留下配置和数据再装回原目录，不覆盖或删除已存在的快捷方式。
            (target / kept[-1]).unlink()
            (target / 'docs').rmdir()
            shortcut.write_bytes(b'custom')
            subprocess.run(command, check=True, timeout=30)
            self.assertEqual((target / 'Ninix.exe').read_bytes(), files[Path('Ninix.exe')])
            remove()
            self.assertEqual(shortcut.read_bytes(), b'custom')
            for name in kept[:-1]:
                self.assertEqual((target / name).read_bytes(), b'keep')
        finally:
            shortcut.unlink(missing_ok=True)
            try:
                winreg.DeleteKeyEx(winreg.HKEY_CURRENT_USER, key)
            except FileNotFoundError:
                pass

    @patch.object(package, 'APP_ID', f'Ninix-Test-{uuid4().hex}')
    def test_refresh_stale_package_and_preserve_portable_data(self):
        with TemporaryDirectory() as scratch, patch.object(package, 'DIST', Path(scratch)):
            dist = Path(scratch)
            stage = dist / 'stage'
            stage.mkdir()
            label = f'Ninix-{self.version}'
            bundle = dist / f'{label}-windows-x64'
            bundle.mkdir()
            for name in ['Ninix.exe', 'ninix-install.exe', 'config.ini', 'data/ninix.db', 'cache/demo.jpg']:
                path = bundle / name
                path.parent.mkdir(exist_ok=True)
                path.write_bytes(b'old')
            manifest = dist / 'SHA256SUMS.txt'
            win = dist / f'{bundle.name}.zip'
            src = dist / f'{label}-source.zip'
            setup = dist / f'{label}-setup-x64.exe'
            for file in [manifest, win, src, setup]:
                file.write_bytes(b'old')
            package.package(self.meta, stage)
            hashes = {}
            for line in manifest.read_text(encoding='ascii').splitlines():
                digest, path = line.split('  ')
                self.assertEqual(sha256((dist / path).read_bytes()).hexdigest(), digest)
                hashes[Path(path)] = digest
            package.validate_version(setup, self.version, 'Ninix Setup')
            self.check_setup(setup, win, dist / '临时 安装目录')
            self.assertEqual(set(hashes), {Path(setup.name), Path(win.name), Path(src.name), Path(bundle.name) / 'Ninix.exe',
                                           Path(bundle.name) / 'ninix-install.exe'})
            self.assertFalse((bundle / 'samples').exists())
            with ZipFile(win) as archive:
                self.assertFalse(any('samples' in Path(name).parts for name in archive.namelist()))
                for name in ['Ninix.exe', 'ninix-install.exe']:
                    expected = (self.release / name).read_bytes()
                    self.assertEqual((bundle / name).read_bytes(), expected)
                    self.assertEqual(archive.read(f'{bundle.name}/{name}'), expected)
                for name in ['config.ini', 'data/ninix.db', 'cache/demo.jpg']:
                    self.assertEqual((bundle / name).read_bytes(), b'old')
                    self.assertNotIn(f'{bundle.name}/{name}', archive.namelist())
            with ZipFile(src) as archive:
                for name in ['ninix/samples/demo.json', 'ninix/samples/battle.json', 'ninix/samples/beyond.json',
                             'ninix/samples/star-rail.json', 'ninix/scripts/setup.nsi', 'ninix/.cargo/config.toml',
                             'ninix/crates/build.rs', 'ninix/crates/ninix.rc',
                             'ninix/crates/install_state.rs', 'ninix/Cargo.lock', 'ninix-hoyo-sdk/Cargo.toml',
                             'ninix/crates/game_files.rs', 'ninix/crates/storage/src/v4_downloads.sql',
                             'ninix/crates/storage/src/v5_downloads.sql',
                             'ninix/crates/installer/src/assets/voice.rs', 'ninix/crates/app/src/store/migration/journal.rs',
                             'ninix/site/index.html', 'ninix/site/theme.js', 'ninix/site/home.js', 'ninix/site/style.css',
                             'ninix/crates/app/src/self_update.rs', 'ninix/scripts/site.py',
                             'ninix/crates/app/src/setup.rs', 'ninix/crates/app/src/ui/setup.rs',
                             'ninix/crates/app/src/ui/components/onboarding.rs', 'ninix/scripts/setup_test.py',
                             'ninix-hoyo-sdk/src/records/notes.rs', 'ninix/crates/app/src/catalog.rs',
                             'ninix-kuro-sdk/Cargo.toml', 'ninix-kuro-sdk/Cargo.lock', 'ninix-kuro-sdk/README.md',
                             'ninix-kuro-sdk/src/lib.rs', 'ninix-kuro-sdk/src/catalog.rs', 'ninix-kuro-sdk/src/install.rs',
                             'ninix-kuro-sdk/src/launcher.rs', 'ninix-kuro-sdk/src/resources.rs',
                             'ninix/crates/installer/src/kuro.rs', 'ninix/crates/installer/src/tests/kuro.rs',
                             'ninix-kuro-sdk/LICENSE', 'ninix-kuro-sdk/LICENSE-Starward', 'ninix-kuro-sdk/NOTICE']:
                    project, relative = name.split('/', 1)
                    root = package.ROOT if project == 'ninix' else package.ROOT.parent / project
                    self.assertEqual(archive.read(f'{label}-source/{name}'), (root / relative).read_bytes())
            (bundle / 'Ninix.exe').write_bytes(b'stale')
            with self.assertRaisesRegex(RuntimeError, 'Ninix.exe'):
                package.verify(dist, hashes)


if __name__ == '__main__':
    unittest.main()
