"""根据已校验的发行文件生成静态官网和启动器更新清单。"""
import argparse
from hashlib import sha256
from html import escape
import json
from pathlib import Path
import re
import shutil
import subprocess
from string import Template
from tempfile import TemporaryDirectory

import markdown
from markdown.extensions.toc import slugify_unicode

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / 'dist'


def verify_signature(archive, sig):
    source = (ROOT / 'crates/app/src/self_update.rs').read_text(encoding='utf-8')
    public = re.search(r'const KEY: &str =\s*"(ssh-ed25519 [^"]+)"', source).group(1)
    with TemporaryDirectory() as folder:
        allowed = Path(folder) / 'signers'
        allowed.write_text(f'ninix {public}\n', encoding='ascii')
        with archive.open('rb') as handle:
            subprocess.run(['ssh-keygen', '-Y', 'verify', '-f', allowed, '-I', 'ninix',
                            '-n', 'ninix-release', '-s', sig], stdin=handle, check=True)


def build(version, notes, output, previous, guide):
    if not re.fullmatch(r'\d+\.\d+\.\d+(?:-[a-z]+\.\d+)?', version):
        raise ValueError('请使用发行版本号')
    name = f'Ninix-{version}'
    channel = '测试版' if '-' in version else '正式版'
    checks = DIST / f'{name}-SHA256SUMS.txt'
    if not checks.exists():
        checks = DIST / 'SHA256SUMS.txt'
    hashes = {file: digest for digest, file in
              (line.split('  ') for line in checks.read_text(encoding='ascii').splitlines())}
    tag = 'v' + version
    release = dict(tag_name=tag, draft=False, prerelease='-' in version,
                   body=notes.read_text(encoding='utf-8').strip(), assets=[])
    target = output / 'releases' / tag
    target.mkdir(parents=True, exist_ok=True)
    links = {}
    for key, suffix in [('setup', 'setup-x64.exe'), ('portable', 'windows-x64.zip'), ('source', 'source.zip')]:
        file = DIST / f'{name}-{suffix}'
        digest = sha256(file.read_bytes()).hexdigest()
        if digest != hashes[file.name]:
            raise ValueError(f'校验失败 {file.name}')
        shutil.copyfile(file, target / file.name)
        size = file.stat().st_size
        links[key] = f'/releases/{tag}/{file.name}'
        links[key + '_size'] = f'{size / 1_000_000:.1f} MB'
        release['assets'].append(dict(name=file.name, size=size, digest='sha256:' + digest))
    shutil.copyfile(checks, target / 'SHA256SUMS.txt')
    sig = DIST / f'{name}-windows-x64.zip.sig'
    if sig.exists():
        verify_signature(sig.with_suffix(''), sig)
        shutil.copyfile(sig, target / sig.name)
    elif version != '0.1.0-beta.2':
        raise ValueError('请先签署更新包')
    old = json.loads(previous.read_text(encoding='utf-8')) if previous else []
    releases = [release] + [r for r in old if r['tag_name'] != tag and not r['draft']][:29]
    (output / 'updates.json').write_text(json.dumps(releases, ensure_ascii=False, indent=2), encoding='utf-8')
    history = ''.join(
        '<details' + (' open' if i == 0 else '') + '><summary>' + escape(r['tag_name']) +
        (' · 测试版' if r['prerelease'] else ' · 正式版') + '</summary><p>' +
        escape(r['body']) + '</p></details>' for i, r in enumerate(releases))
    template = Template((ROOT / 'site/index.html').read_text(encoding='utf-8'))
    html = template.substitute(version=version, channel=channel, history=history,
                               checks=f'/releases/{tag}/SHA256SUMS.txt', **links)
    (output / 'index.html').write_text(html, encoding='utf-8')
    article = markdown.markdown(guide.read_text(encoding='utf-8'), extensions=['tables', 'fenced_code', 'toc'],
                                extension_configs={'toc': {'slugify': slugify_unicode}})
    header = html.split('<main>')[0].replace('米哈游游戏启动器</title>', '使用指南</title>').replace(
        '<script defer src="/home.js"></script>', '').replace('href="#', 'href="/#')
    (output / 'guide.html').write_text(header + '<main class="guide">' + article +
                                       '</main></body></html>', encoding='utf-8')
    for path in ['site/style.css', 'site/home.js', 'site/theme.js', 'docs/images/ninix.svg', 'docs/images/home.png']:
        shutil.copyfile(ROOT / path, output / Path(path).name)
    shutil.copyfile(ROOT / 'crates/app/assets/images/sunset_poster.jpg', output / 'sky.jpg')
    print(output, tag, channel)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('version')
    parser.add_argument('notes', type=Path)
    parser.add_argument('--previous', type=Path)
    parser.add_argument('--guide', type=Path, default=ROOT / 'docs/usage.md')
    args = parser.parse_args()
    build(args.version, args.notes, ROOT / 'target/site' / args.version, args.previous, args.guide)
