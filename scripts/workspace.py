"""为独立测试和源码包保留主程序与本地 SDK 的相对目录结构。"""
from pathlib import Path
import shutil


def sdk_files(source):
    sdk = source.resolve().parent / 'ninix-hoyo-sdk'
    for name in ('.gitignore', 'Cargo.toml', 'Cargo.lock', 'README.md', 'LICENSE',
                 'LICENSE-UIGF', 'NOTICE', 'services.json', 'tools/import_uigf.py',
                 'tools/uigf_zh.json'):
        yield sdk / name, Path('ninix-hoyo-sdk') / name
    for folder in ('src', 'tests', 'examples'):
        for item in (sdk / folder).rglob('*.rs'):
            yield item, item.relative_to(sdk.parent)


def copy_probe(source, scratch):
    root = scratch / 'probe'
    shutil.copytree(source / 'crates', root / 'crates')
    for name in ('Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml'):
        shutil.copy2(source / name, root / name)
    for item, relative in sdk_files(source):
        target = scratch / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(item, target)
    return root
