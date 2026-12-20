"""用米游社公开图鉴更新战绩的离线角色名。仅在更新图鉴时运行，构建和启动无需联网。"""
import json
from pathlib import Path
from urllib.request import urlopen

ENDPOINT = 'https://api-takumi.mihoyo.com/event/platsimulator/config?gids=2&game=hk4e'
OUTPUT = Path(__file__).resolve().parents[1] / 'crates/app/src/ui/battle/parse/genshin.rs'


def generate(avatars):
    names = {}
    for avatar in avatars:
        key, name = int(avatar['id']), avatar['name'].strip()
        if not 10_000_000 < key < 11_000_000 or not name.isprintable() or not 1 <= len(name) <= 48:
            raise ValueError(f'Invalid avatar {key}')
        # 同一个旅行者的各元素共用编号。
        if names.setdefault(key, name) != name:
            raise ValueError(f'Conflicting names for {key}')
    if not names:
        raise ValueError('Empty avatar catalog')
    lines = [
        '// 由 scripts/update_genshin_names.py 从米游社公开图鉴 all_avatar 生成。',
        "pub(super) fn name(id: &str) -> Option<&'static str> {",
        '    Some(match id.parse::<u32>().ok()? {',
    ]
    for key, name in sorted(names.items()):
        lines.append(f'        {key:_} => {json.dumps(name, ensure_ascii=False)},')
    return '\n'.join(lines + ['        _ => return None,', '    })', '}', ''])


if __name__ == '__main__':
    with urlopen(ENDPOINT, timeout=20) as response:
        reply = json.load(response)
    if reply['retcode'] != 0:
        raise ValueError('Failed to read official catalog')
    OUTPUT.write_text(generate(reply['data']['all_avatar']), encoding='utf-8', newline='\n')
