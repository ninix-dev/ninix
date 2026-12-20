"""打包已构建的 Windows x64 程序，同时生成配套源码包和校验清单。"""
from collections import defaultdict
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
from zipfile import ZIP_DEFLATED, ZipFile
from workspace import sdk_files
from build_installer import ARCHIVE, DIGEST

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


def component_notices(folder, name, label):
    packages = Path(os.environ.get('NUGET_PACKAGES', Path.home() / '.nuget/packages'))
    deps = json.loads((folder / f'Ninix.{name}.deps.json').read_text('utf-8-sig'))
    lines = ['', label, 'Starward 0.19.6 | MIT | records/LICENSE-Starward',
             'Vanara 5.0.8 | MIT | records/LICENSE-Vanara',
             'Windows SDK | https://aka.ms/WinSDKLicenseURL']
    licenses = defaultdict(list)
    for library, entry in deps['libraries'].items():
        if entry['type'] == 'project':
            continue
        package = library.removeprefix('runtimepack.')
        if package.startswith('Microsoft.Web.WebView2.Core.Projection/'):
            continue  # 包含在 Microsoft.Web.WebView2 的分发许可中。
        lines.append(f'https://www.nuget.org/packages/{package}')
        directory = packages / package.lower()
        for item in sorted(directory.iterdir()):
            if item.is_file() and item.name.lower().startswith(('license', 'notice', 'third-party', 'thirdparty')):
                licenses[item.read_text('utf-8-sig', errors='replace')].append(f'{package} / {item.name}')
    for text, names in licenses.items():
        lines.extend(['', *names, '', text])
    return '\n'.join(lines) + '\n'


def main():
    meta = json.loads(subprocess.check_output([
        'cargo', 'metadata', '--format-version', '1', '--locked', '--offline',
        '--filter-platform', 'x86_64-pc-windows-msvc'], cwd=ROOT))
    version = next(p['version'] for p in meta['packages'] if p['name'] == 'ninix')
    name = f'Ninix-{version}'
    binary = ROOT / 'target/release/ninix.exe'
    with binary.open('rb') as handle:
        handle.seek(60)
        handle.seek(int.from_bytes(handle.read(4), 'little'))
        if handle.read(6) != b'PE\x00\x00\x64\x86':
            raise ValueError('Expected an x86_64 Windows executable')
    bundle = DIST / f'{name}-windows-x64'
    bundle.mkdir(parents=True, exist_ok=True)
    common = ['README.md', 'docs/usage.md', 'LICENSE', 'NOTICE',
              'samples/demo.json', 'samples/battle.json', 'samples/beyond.json']
    assets = {ROOT / item: Path(item) for item in common}
    assets[binary] = Path('Ninix.exe')
    installer = binary.parent / 'installer'
    for required in ('Ninix.Install.exe', 'Ninix.Install.dll', 'Starward.Core.dll', 'Ninix.Install.deps.json',
                     'Ninix.Install.runtimeconfig.json', 'coreclr.dll', 'x64/7z.dll'):
        if not (installer / required).is_file():
            raise FileNotFoundError(f'请先运行 scripts/build_installer.py，缺少 {required}')
    if sha256(ARCHIVE.read_bytes()).hexdigest() != DIGEST:
        raise ValueError('安装引擎源码校验失败')
    for file in installer.rglob('*'):
        if file.is_file() and file.suffix.lower() in {'.dll', '.exe', '.json'}:
            assets[file] = Path('installer') / file.relative_to(installer)
    records = binary.parent / 'records'
    for required in ('Ninix.Records.exe', 'Ninix.Records.dll', 'resources.pri', 'Microsoft.UI.Xaml.dll'):
        if not (records / required).is_file():
            raise FileNotFoundError(f'请先按 README 构建 WinUI 战绩组件，缺少 {required}')
    for file in records.rglob('*'):
        if file.is_file() and file.suffix.lower() in {
                '.dll', '.exe', '.json', '.pri', '.xbf', '.winmd', '.dat', '.mui', '.html', '.png'}:
            assets[file] = Path('records') / file.relative_to(records)
    for license_file in (ROOT / 'records').glob('LICENSE-*'):
        assets[license_file] = Path('records') / license_file.name
    assets[ROOT / 'crates/app/assets/icons/LICENSE-LUCIDE'] = Path('LICENSE-LUCIDE')
    for source, relative in assets.items():
        target = bundle / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
    notice = bundle / 'THIRD-PARTY.txt'
    notice.write_text(notices(meta) + component_notices(records, 'Records', 'WinUI 3 战绩组件')
                      + component_notices(installer, 'Install', '游戏安装组件'), encoding='utf-8')
    packaged = {bundle / rel: rel for rel in assets.values()}
    packaged[notice] = Path(notice.name)
    win_zip = archive(bundle.name, packaged)

    source_files = {ROOT / i: Path(i) for i in [*common, '.gitignore', 'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml']}
    for item in (ROOT / 'crates').rglob('*'):
        if item.is_file() and (item.suffix.lower() in {
            '.toml', '.rs', '.rc', '.svg', '.ico', '.jpg', '.js'} or item.name == 'LICENSE-LUCIDE'):
            source_files[item] = item.relative_to(ROOT)
    for item in (ROOT / 'scripts').glob('*.py'):
        source_files[item] = item.relative_to(ROOT)
    source_files[ARCHIVE] = ARCHIVE.relative_to(ROOT)
    for item in (ROOT / 'installer').iterdir():
        if item.is_file() and item.suffix in {'.cs', '.csproj'}:
            source_files[item] = item.relative_to(ROOT)
    for item in [*(ROOT / 'records').iterdir(), *(ROOT / 'records/DeviceFp').glob('*.cs')]:
        if item.is_file() and (item.suffix in {'.cs', '.xaml', '.csproj', '.manifest'} or item.name.startswith('LICENSE-')):
            source_files[item] = item.relative_to(ROOT)
    source_files = {file: Path('ninix') / relative for file, relative in source_files.items()}
    source_files.update(sdk_files(ROOT))
    src_zip = archive(f'{name}-source', source_files)
    hashes = [f'{sha256(p.read_bytes()).hexdigest()}  {p.relative_to(DIST).as_posix()}'
              for p in [bundle / 'Ninix.exe', win_zip, src_zip]]
    (DIST / 'SHA256SUMS.txt').write_text('\n'.join(hashes) + '\n', encoding='ascii')


if __name__ == '__main__':
    main()
