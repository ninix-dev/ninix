"""用已构建的 Release 程序在临时目录检查示例文件的打包范围。"""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import package


class PackageTest(unittest.TestCase):
    def test_samples_only_in_source_package(self):
        with TemporaryDirectory() as scratch, patch.object(package, 'DIST', Path(scratch)):
            package.main()
            win, = package.DIST.glob('*-windows-x64.zip')
            src, = package.DIST.glob('*-source.zip')
            bundle = win.with_suffix('')
            self.assertFalse((bundle / 'samples').exists())
            with ZipFile(win) as archive:
                self.assertFalse(any('samples' in Path(name).parts for name in archive.namelist()))
            with ZipFile(src) as archive:
                for name in ['demo.json', 'battle.json', 'beyond.json', 'star-rail.json']:
                    self.assertEqual(archive.read(f'{src.stem}/ninix/samples/{name}'),
                                     (package.ROOT / 'samples' / name).read_bytes())


if __name__ == '__main__':
    unittest.main()
