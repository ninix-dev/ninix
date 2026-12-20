"""获取锁定版本的 MIT 安装引擎，在 target 下构建独立的 Windows 工作进程。"""
import argparse
from hashlib import sha256
import os
from pathlib import Path
import re
import subprocess
import urllib.request
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
REF = '7970990a251f7dfffe3920204dda12beaa3dbf5e'
DIGEST = '78dca22f42c5e9f9722d6a74184ebdfc8726b73c556b15fe3d82ff0d5a88c7ed'
ARCHIVE = ROOT / 'target/game-mgmt/starward-0.19.6.zip'
SOURCE = ROOT / 'target/installer-src'


def adapt(name, code):
    # 使用独立的宿主、下载目录和任务状态。不跨安装建硬链接，不启用 RPC、卸载或自动运行插件命令。
    if name.startswith(('Step/', 'HotUpdate/')):
        code = re.sub(r'^\s*HardLinkService\.(?:Insert|Delete)Game\w+\(.*?;\s*$', '', code, flags=re.M)
        code = re.sub(r'Path\.(?:Join|Combine)\(_context.InstallPath, ', 'InstallPaths.Child(_context.InstallPath, ', code)
    if name == 'Step/ChunkStepBase.cs':
        code = re.sub(r'        if \(await TryHardLinkAsync\([^\n]+\n        \{\n            return;\n        \}', '', code)
        start = code.index('    protected async Task<bool> TryHardLinkAsync')
        end = code.index('    protected async Task<bool> CheckFileMD5Async', start)
        signature = code[start:code.index('\n', start)].replace('async Task', 'static Task')
        code = code[:start] + signature + ' => Task.FromResult(false);\n\n' + code[end:]
    if name in ('Step/WpfPackageStep.cs', 'Step/GameChannelSdkStep.cs'):
        code = code.replace('archive.ExtractArchive(_context.InstallPath);',
                            'foreach (var entry in archive.ArchiveFileData) InstallPaths.Validate(entry.FileName);\n'
                            '            archive.ExtractArchive(_context.InstallPath);')
    if name == 'Step/PluginStep.cs':
        code = code.replace('failed.", plugin.PluginId);', 'failed.", plugin.PluginId);\n                throw;')
        start = code.index('                string command =')
        code = code[:start] + code[code.index('                File.Delete(path);', start):]
    if name == 'Step/PrepareStep.cs':
        # 只设置选定语音和资源类型，保留安装目录中其他文件的属性。
        code = code[:code.index('        foreach (string file in Directory.GetFiles')] + '    }\n}\n'
    if name == 'Step/ChunkUpdateStep.cs':
        # 更新完成后只回收这次使用的分块，不递归删除其他程序的同名文件夹。
        code = code.replace('Directory.Delete(chunkFolder, true);', 'InstallPaths.ClearChunks(chunkFolder);')
        code = code.replace('Directory.Delete(ldiffFolder, true);', 'InstallPaths.ClearChunks(ldiffFolder);')
    if name == 'HotUpdate/GenshinHotUpdateStep.cs':
        code = code.replace('private static string GetLocalPath(string name)\n    {',
                            'private static string GetLocalPath(string name)\n    {\n'
                            '        // Official manifest resolves AssetBundles/../svc_catalog within Persistent.\n'
                            '        if (name == "../svc_catalog") return "svc_catalog";\n'
                            '        InstallPaths.Validate(name);')
    if name == 'GameConfigService.cs':
        # 原神没有分类裁剪清单，空路径在上游只用于 File.Exists。
        code = code.replace('string file = Path.Join(installPath, config?.ResCategoryDir);',
                            'if (string.IsNullOrWhiteSpace(config?.ResCategoryDir)) return hashSet;\n'
                            '        string file = Path.Join(installPath, config.ResCategoryDir);')
        code = code.replace('Path.Join(installPath, ', 'InstallPaths.Child(installPath, ')
        code = code.replace('await File.WriteAllTextAsync(path, sb.ToString(), cancellation).ConfigureAwait(false);',
                            'await InstallPaths.CommitConfig(path, sb.ToString(), cancellation);')
    return code


def prepare():
    if not ARCHIVE.exists():
        ARCHIVE.parent.mkdir(exist_ok=True, parents=True)
        with urllib.request.urlopen(f'https://codeload.github.com/Scighost/Starward/zip/{REF}', timeout=45) as r:
            data = r.read(8 * 1024 * 1024)
        if sha256(data).hexdigest() != DIGEST:
            raise ValueError('Starward source checksum mismatch')
        ARCHIVE.write_bytes(data)
    if sha256(ARCHIVE.read_bytes()).hexdigest() != DIGEST:
        raise ValueError(f'Unexpected archive {ARCHIVE}')
    skip = {'GameFileDatabase.cs', 'GameInstallRunner.cs', 'GameInstallRequest.cs', 'GameInstallProgress.cs',
            'GameInstallServiceCollectionExtensions.cs', 'GameInstall.proto', 'UninstallGameRequest.cs',
            'Service/HardLinkService.cs', 'Step/ConfigIniStep.cs', 'Step/PreMergeStep.cs', 'HotUpdate/CutsceneManageStep.cs'}
    with ZipFile(ARCHIVE) as z:
        for entry in z.namelist():
            for lib in ('Starward.Core', 'Starward.GameInstall'):
                prefix = f'Starward-{REF}/src/{lib}/'
                if not entry.startswith(prefix) or not entry.endswith(('.cs', '.csproj', '.resx', '.proto')):
                    continue
                name = entry[len(prefix):]
                data = z.read(entry)
                if lib == 'Starward.GameInstall':
                    if name in skip or name.startswith('Step/Package') or name.endswith('.csproj'):
                        continue
                    data = adapt(name, data.decode('utf-8-sig').replace('\r\n', '\n')).encode()
                path = SOURCE / lib / name
                path.parent.mkdir(parents=True, exist_ok=True)
                if not path.exists() or path.read_bytes() != data:
                    path.write_bytes(data)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--profile', choices=['debug', 'release'], default='release')
    parser.add_argument('--dotnet', default='dotnet')
    args = parser.parse_args()
    prepare()
    dest = ROOT / 'target' / args.profile / 'installer'
    subprocess.run([args.dotnet, 'publish', 'installer/Ninix.Install.csproj', '--artifacts-path',
                    'target/installer-build', '-o', str(dest), '-c', 'Release', '-m:2',
                    '-p:UseSharedCompilation=false', '--disable-build-servers'], check=True, cwd=ROOT,
                   env={**os.environ, 'DOTNET_PROCESSOR_COUNT': '3', 'DOTNET_CLI_TELEMETRY_OPTOUT': '1'})


if __name__ == '__main__':
    main()
