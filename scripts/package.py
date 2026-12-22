"""打包已构建的 Windows x64 程序，同时生成配套源码包和校验清单。"""
from collections import defaultdict
from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess
from zipfile import ZIP_DEFLATED, ZipFile
from workspace import sdk_files

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / 'dist'


def notices(metadata):
    """按 Windows 实际解析的依赖收集软件包来源和许可原文，合并相同文本。"""
    resolved = {node['id'] for node in metadata['resolve']['nodes']}
    result = ['Ninix | Windows 依赖及许可',
              '以下列出运行和构建依赖的来源与许可。请同时分发对应版本的源码包。',
              'MPL-2.0 组件 option-ext 未经修改，源码见下方链接。', '']
    texts = defaultdict(list)
    for pkg in sorted(metadata['packages'], key=lambda item: item['name']):
        if pkg['id'] not in resolved:
            continue
        name, version = pkg['name'], pkg['version']
        if not pkg['source'] and name != 'ninix-hoyo-sdk':
            continue
        link = pkg['repository'] if name == 'ninix-hoyo-sdk' else f'https://crates.io/api/v1/crates/{name}/{version}/download'
        result.append(f"{name} {version} | {pkg['license']} | {link}")
        directory = Path(pkg['manifest_path']).parent
        for path in sorted(directory.iterdir()):
            if path.is_file() and path.name.upper().startswith(('LICENSE', 'LICENCE', 'COPYING', 'NOTICE', 'COPYRIGHT')):
                text = path.read_text(encoding='utf-8-sig', errors='replace').strip()
                if text:
                    texts[text].append(f'{name} {version} / {path.name}')
    for text, sources in texts.items():
        result.extend(['', '='*70, *sources, '', text])
    return '\n'.join(result) + '\n'


def archive(label, files):
    path = DIST / f'{label}.zip'
    with ZipFile(path, 'w', compression=ZIP_DEFLATED, compresslevel=9) as out:
        for file, relative in sorted(files.items()):
            out.write(file, f'{label}/{relative.as_posix()}')
    with ZipFile(path) as check:
        if check.testzip() is not None or len(check.namelist()) != len(files):
            raise RuntimeError(f'Invalid archive {path}')
    print(path.name, len(files), 'files', path.stat().st_size, 'bytes')
    return path


def validate_binary(file):
    with file.open('rb') as handle:
        handle.seek(60)
        handle.seek(int.from_bytes(handle.read(4), 'little'))
        if handle.read(6) != b'PE\x00\x00\x64\x86':
            raise ValueError(f'Expected an x86_64 Windows executable {file}')


def main():
    meta = json.loads(subprocess.check_output([
        'cargo', 'metadata', '--format-version', '1', '--locked', '--offline',
        '--filter-platform', 'x86_64-pc-windows-msvc'], cwd=ROOT))
    version = next(p['version'] for p in meta['packages'] if p['name'] == 'ninix')
    name = f'Ninix-{version}'
    binary = ROOT / 'target/release/ninix.exe'
    installer = binary.with_name('ninix-install.exe')
    for file in (binary, installer):
        validate_binary(file)
    bundle = DIST / f'{name}-windows-x64'
    bundle.mkdir(parents=True, exist_ok=True)
    common = ['README.md', 'docs/usage.md', 'docs/development.md',
              'docs/images/ninix.svg', 'docs/images/home.png', 'LICENSE', 'NOTICE', 'LICENSE-Starward']
    assets = {ROOT / item: Path(item) for item in common}
    assets[binary] = Path('Ninix.exe')
    assets[installer] = Path(installer.name)
    assets[ROOT / 'crates/app/assets/icons/LICENSE-LUCIDE'] = Path('LICENSE-LUCIDE')
    for source, relative in assets.items():
        target = bundle / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
    notice = bundle / 'THIRD-PARTY.txt'
    notice.write_text(notices(meta), encoding='utf-8')
    packaged = {bundle / rel: rel for rel in assets.values()}
    packaged[notice] = Path(notice.name)
    win_zip = archive(bundle.name, packaged)

    # 部分 Rust 测试在编译时读取示例，配套源码包需要保留这些文件。
    samples = ['samples/demo.json', 'samples/battle.json', 'samples/beyond.json', 'samples/star-rail.json']
    source_files = {ROOT / i: Path(i) for i in [*common, *samples, 'AGENTS.md', '.gitignore',
                                               'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml']}
    for item in (ROOT / 'crates').rglob('*'):
        if item.is_file() and (item.suffix.lower() in {
            '.toml', '.rs', '.sql', '.rc', '.svg', '.ico', '.jpg', '.js'} or item.name in {'LICENSE-LUCIDE', 'templates.json'}):
            source_files[item] = item.relative_to(ROOT)
    for item in (ROOT / 'scripts').glob('*.py'):
        source_files[item] = item.relative_to(ROOT)
    source_files = {file: Path('ninix') / relative for file, relative in source_files.items()}
    source_files.update(sdk_files(ROOT))
    src_zip = archive(f'{name}-source', source_files)
    hashes = [f'{sha256(p.read_bytes()).hexdigest()}  {p.relative_to(DIST).as_posix()}'
              for p in [bundle / 'Ninix.exe', bundle / installer.name, win_zip, src_zip]]
    (DIST / 'SHA256SUMS.txt').write_text('\n'.join(hashes) + '\n', encoding='ascii')


if __name__ == '__main__':
    main()
