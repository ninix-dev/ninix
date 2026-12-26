"""核对 Windows x64 构建，生成安装版、便携版、配套源码包和校验清单。"""
from collections import defaultdict
import ctypes
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZIP_DEFLATED, ZipFile
from workspace import SDK_FILES, sdk_files

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / 'dist'
APP_ID = 'Ninix'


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
        if not pkg['source'] and name not in SDK_FILES:
            continue
        if name in SDK_FILES:
            link = pkg.get('repository') or f'配套源码包中的 {name}/'
        else:
            link = f'https://crates.io/api/v1/crates/{name}/{version}/download'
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


def archive(stage, label, files):
    path = stage / f'{label}.zip'
    with ZipFile(path, 'w', compression=ZIP_DEFLATED, compresslevel=9) as out:
        for file, relative in sorted(files.items()):
            out.write(file, f'{label}/{relative.as_posix()}')
    with ZipFile(path) as check:
        if len(check.namelist()) != len(files):
            raise RuntimeError(f'压缩包文件数量不符 {path}')
        for file, relative in files.items():
            if check.read(f'{label}/{relative.as_posix()}') != file.read_bytes():
                raise RuntimeError(f'压缩包内容与输入不符 {relative}')
    print(path.name, len(files), 'files', path.stat().st_size, 'bytes')
    return path


def validate_binary(file, version, description):
    with file.open('rb') as handle:
        handle.seek(60)
        handle.seek(int.from_bytes(handle.read(4), 'little'))
        if handle.read(6) != b'PE\x00\x00\x64\x86':
            raise ValueError(f'需要 Windows x64 程序 {file}')
    validate_version(file, version, description)


def validate_version(file, version, description):
    # 读取文本版本，保留 beta 等预发布后缀。数字版号无法区分测试版和正式版。
    api = ctypes.WinDLL('version')
    size = api.GetFileVersionInfoSizeW(str(file), None)
    data = ctypes.create_string_buffer(size)
    if not size or not api.GetFileVersionInfoW(str(file), 0, size, data):
        raise ValueError(f'缺少程序版本信息 {file}')
    for key, expected in [('ProductVersion', version), ('FileDescription', description)]:
        value = ctypes.c_wchar_p()
        length = ctypes.c_uint()
        field = rf'\StringFileInfo\040904B0\{key}'
        if not api.VerQueryValueW(data, field, ctypes.byref(value), ctypes.byref(length)) or value.value != expected:
            raise ValueError(f'{file.name} 的 {key} 应为 {expected}，实际为 {value.value}')


def build_setup(bundle, files, version):
    """由便携包的相同清单生成安装和卸载指令，禁止递归收集或删除用户文件。"""
    compiler = Path(os.environ.get('MAKENSIS') or shutil.which('makensis')
                    or ROOT / 'target/tools/nsis/Bin/makensis.exe')
    if not compiler.is_file():
        raise FileNotFoundError('打包需要 NSIS 3，请将 makensis.exe 加入 PATH 或设置 MAKENSIS')
    setup = bundle.parent / f'Ninix-{version}-setup-x64.exe'
    payload = bundle.parent / 'payload.nsh'
    install, remove = [], []
    directories = set()
    current = None
    for file in sorted(files):
        if current != file.parent:
            current = file.parent
            suffix = '\\' + str(current) if current != Path('.') else ''
            install.append(f'SetOutPath "$INSTDIR{suffix}"')
            directories.update(p for p in file.parents if p != Path('.'))
        install.append(f'File "{file}"')
        remove.append(f'Delete "$INSTDIR\\{file}"')
    for folder in sorted(directories, reverse=True):
        remove.append(f'RMDir "$INSTDIR\\{folder}"')
    payload.write_text('\n'.join(['!macro InstallFiles', *install, '!macroend',
                                 '!macro RemoveFiles', *remove, '!macroend', '']), encoding='utf-8-sig')
    numeric = version.split('-')[0] + '.0'
    subprocess.run([compiler.resolve(), '/V2', '/WX', '/NOCD', '/INPUTCHARSET', 'UTF8',
                    f'/DVERSION={version}', f'/DNUMERIC_VERSION={numeric}', f'/DAPP_ID={APP_ID}',
                    f'/DICON={ROOT / "crates/app/assets/ninix.ico"}', f'/DOUTPUT={setup}',
                    f'/DPAYLOAD={payload}', ROOT / 'scripts/setup.nsi'], cwd=bundle, check=True)
    validate_version(setup, version, 'Ninix Setup')
    print(setup.name, setup.stat().st_size, 'bytes')
    return setup


def package(meta, stage):
    version = next(p['version'] for p in meta['packages'] if p['name'] == 'ninix')
    name = f'Ninix-{version}'
    binary = Path(meta['target_directory']) / 'release/ninix.exe'
    installer = binary.with_name('ninix-install.exe')
    validate_binary(binary, version, 'Ninix Game Launcher')
    validate_binary(installer, version, 'Ninix Game Installer')
    if (ROOT / 'NOTICE').read_text(encoding='utf-8').splitlines()[0] != f'Ninix {version}':
        raise ValueError('NOTICE 与工作区版本不一致')
    bundle = stage / f'{name}-windows-x64'
    bundle.mkdir()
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
    win_zip = archive(stage, bundle.name, packaged)
    setup = build_setup(bundle, packaged.values(), version)

    # 部分 Rust 测试在编译时读取示例，配套源码包需要保留这些文件。
    samples = ['samples/demo.json', 'samples/battle.json', 'samples/beyond.json', 'samples/star-rail.json']
    source_files = {ROOT / i: Path(i) for i in [*common, *samples, 'AGENTS.md', '.gitignore', '.cargo/config.toml',
                                               'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'scripts/setup.nsi']}
    for item in (ROOT / 'crates').rglob('*'):
        if item.is_file() and (item.suffix.lower() in {
            '.toml', '.rs', '.sql', '.rc', '.svg', '.ico', '.jpg', '.js'} or item.name in {'LICENSE-LUCIDE', 'templates.json'}):
            source_files[item] = item.relative_to(ROOT)
    for item in (ROOT / 'scripts').glob('*.py'):
        source_files[item] = item.relative_to(ROOT)
    for page in ['index.html', 'style.css', 'theme.js', 'home.js']:
        item = ROOT / 'site' / page
        source_files[item] = item.relative_to(ROOT)
    source_files = {file: Path('ninix') / relative for file, relative in source_files.items()}
    source_files.update(sdk_files(ROOT))
    src_zip = archive(stage, f'{name}-source', source_files)
    # 用原始构建产物核对程序副本。只替换本次打包文件，便携目录的配置和数据保持原样。
    checks = {bundle / 'Ninix.exe': binary, bundle / installer.name: installer,
              setup: setup, win_zip: win_zip, src_zip: src_zip}
    hashes = {p.relative_to(stage): sha256(source.read_bytes()).hexdigest() for p, source in checks.items()}
    verify(stage, hashes)
    for file in [*packaged, setup, win_zip, src_zip]:
        target = DIST / file.relative_to(stage)
        target.parent.mkdir(parents=True, exist_ok=True)
        file.replace(target)
    verify(DIST, hashes)
    manifest = stage / 'SHA256SUMS.txt'
    manifest.write_text(''.join(f'{digest}  {path.as_posix()}\n' for path, digest in hashes.items()), encoding='ascii')
    manifest.replace(DIST / manifest.name)


def verify(root, hashes):
    for path, expected in hashes.items():
        if sha256((root / path).read_bytes()).hexdigest() != expected:
            raise RuntimeError(f'发行文件校验失败 {path}')


def main():
    # 同一版本也可能修改过源码，重新让 Cargo 检查整个工作区并按需增量构建。
    subprocess.run(['cargo', 'build', '--workspace', '--release', '--locked', '--offline'], cwd=ROOT, check=True)
    meta = json.loads(subprocess.check_output([
        'cargo', 'metadata', '--format-version', '1', '--locked', '--offline',
        '--filter-platform', 'x86_64-pc-windows-msvc'], cwd=ROOT))
    DIST.mkdir(exist_ok=True)
    with TemporaryDirectory(dir=DIST) as scratch:
        package(meta, Path(scratch))


if __name__ == '__main__':
    main()
