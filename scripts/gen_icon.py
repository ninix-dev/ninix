"""用同一个切角 N 标志生成侧栏图标、Windows 图标和独立图稿。"""
from pathlib import Path
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / 'crates/app/assets'
OUT = ROOT / 'target/brand'
# 坐标以边长 248 的方形画布为准，保留笔画的平头和斜切角。
N = [(51, 184), (51, 63), (63, 51), (88, 51), (99, 57), (167, 172),
     (172, 172), (172, 63), (197, 63), (197, 184), (185, 197), (160, 197),
     (149, 191), (81, 76), (76, 76), (76, 184)]
TILE = '#1C1928'
MARK = '#B9A2FF'


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    points = ' '.join(f'{x},{y}' for x, y in N)
    svg = '<svg xmlns="http://www.w3.org/2000/svg" width="248" height="248" viewBox="{}">\n'
    glyph = f'<polygon points="{points}" fill="{{}}"/>\n</svg>\n'
    (ASSETS / 'icons/ninix.svg').write_text(
        svg.format('51 51 146 146') + glyph.format('currentColor'), encoding='utf8')
    (OUT / 'Ninix.svg').write_text(
        svg.format('0 0 248 248') + f'<rect width="248" height="248" rx="17" fill="{TILE}"/>\n'
        + glyph.format(MARK), encoding='utf8')
    scale = 12
    side = 248 * scale
    tile = Image.new('RGBA', (side, side))
    draw = ImageDraw.Draw(tile)
    draw.rounded_rectangle((0, 0, side-1, side-1), radius=17*scale, fill=TILE)
    draw.polygon([(x*scale, y*scale) for x, y in N], fill=MARK)
    tile.resize((1024, 1024), Image.Resampling.LANCZOS).save(OUT / 'Ninix.png', optimize=True)
    tile.save(ASSETS / 'ninix.ico', sizes=[(n, n) for n in (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)])


if __name__ == '__main__':
    main()
