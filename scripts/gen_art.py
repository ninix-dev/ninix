"""从银狼原图生成默认模糊背景。使用 --sunset 可单独重绘「暮色列车」。"""
import argparse
from pathlib import Path
import math
import random
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

OUT = Path(__file__).resolve().parents[1] / 'crates/app/assets/images'
OUT.mkdir(exist_ok=True, parents=True)
W,H = 1536,1152
rng=np.random.default_rng(74)
random.seed(78)
y,x=np.ogrid[0:H,0:W]
x=x.astype('f')
y=y.astype('f')


def noise(w,h):
    return np.asarray(Image.fromarray(rng.standard_normal((h,w),dtype='f')).resize((W,H),Image.Resampling.BICUBIC))


def gradient(stops):
    keys,colors=zip(*stops)
    return np.stack([np.interp(y,keys,channel) for channel in zip(*colors)],axis=-1).repeat(W,axis=1).astype('f')


def glow(arr,cx,cy,rx,ry,rgb):
    v=np.exp(-((x-cx)/rx)**2-((y-cy)/ry)**2)
    arr+=v[...,None]*np.array(rgb,dtype='f')


def image(arr):
    return Image.fromarray(np.uint8(np.clip(arr,0,255))).convert('RGBA')


def ridges(scene):
    for k,(color,base,amplitude) in enumerate([((87,113,168),764,214),((44,78,139),787,174),((20,48,94),810,139)]):
        strip=Image.new('RGBA',(W,H)); d=ImageDraw.Draw(strip)
        contour=np.zeros(W)
        for n,weight in [(9,1),(21,.5),(55,.21),(138,.07),(390,.035),(922,.013)]:
            contour+=np.interp(np.arange(W),np.linspace(0,W,n),rng.random(n))*weight
        strength=np.clip(np.abs((np.arange(W)-831)/724)*1.32-.07*k,0,1)
        heights=base-(contour+.03)*strength*amplitude
        for i,h in enumerate(heights):
            tint=int(38*(1-strength[i]))
            d.line((i,h,i,base+3),fill=tuple(c+tint for c in color)+(218,))
            if i>1 and h<heights[i-1] and k==0:
                d.line((i,h,i,h+(base-h)*random.uniform(.01,.18)),fill=(204,179,218,115))
            if k==2 and random.random()<.034 and strength[i]>.38:
                tower=random.randint(9,47)*strength[i]
                d.rectangle((i-3,h-tower,i+4,h+2),fill=color)
                d.polygon([(i-4,h-tower),(i,h-tower-9),(i+5,h-tower)],fill=color)
                d.line((i,h-tower+3,i,h-tower+5),fill=(255,225,180))
        scene=Image.alpha_composite(scene,strip)
    water=Image.new('RGBA',(W,H));d=ImageDraw.Draw(water)
    for _ in range(3100):
        a=random.randrange(W); b=random.randrange(813,H)
        width=random.randint(3,39)*(b-720)/290
        tint=random.choice([(191,238,255),(19,48,94)])
        d.line((a,b,a+width,b),fill=tint+(random.randrange(18,96),))
    return Image.alpha_composite(scene,water)


def cliff(scene):
    d=ImageDraw.Draw(scene)
    top=np.interp(np.arange(W),[0,156,520,750,850,940,1103,1240,1536],[987,1012,1117,1034,1014,981,972,985,850])
    for n in [20,60,230,586]:
        top+=np.interp(np.arange(W),np.linspace(0,W,n),rng.standard_normal(n))*42/math.sqrt(n)
    for i,b in enumerate(top):
        d.line((i,b,i,H),fill='#060f25')
        t=random.randint(1,44)
        d.line((i,b+3,i-t,b-t*random.random()),fill='#0b1b39',width=2)
    light=Image.new('RGBA',(W,H)); d=ImageDraw.Draw(light)
    for _ in range(280):
        a=random.randrange(630,W);b=random.randrange(632,1079);s=random.choices([1,2,3],[5,3,1])[0]
        d.ellipse((a-s,b-s,a+s,b+s),fill=random.choice(['#ffd297','#9ef7ff','#fcf5c6']))
    scene=Image.alpha_composite(scene,light.filter(ImageFilter.GaussianBlur(5)))
    return Image.alpha_composite(scene,light)


def sundown():
    base=gradient([(0,(23,20,57)),(323,(123,85,142)),(684,(251,154,111)),
                   (772,(252,199,138)),(950,(92,79,143)),(1152,(30,36,83))])
    glow(base,950,468,410,340,(66,55,23))
    a=noise(12,36)*.63+noise(30,77)*.18+noise(69,189)*.09+noise(179,356)*.05
    base+=a[...,None]*np.array([10,10,9])
    scene=image(base)
    d=ImageDraw.Draw(scene)
    for _ in range(950):
        px=random.randrange(W);py=random.randrange(530)
        r=random.choices([0,1,2],[.83,.15,.02])[0]
        d.ellipse((px-r,py-r,px+r+1,py+r+1),fill=random.choice(['#ffd4b5','#ddbbd2','#bcaccd']))
    for i in range(3):
        d.line((204+i*208,281+i*66,507+i*208,100+i*66),fill='#efcebf',width=i%2+1)
    cx,cy=935,398
    for radius in (284,319):
        d.ellipse((cx-radius,cy-radius,cx+radius,cy+radius),outline='#dfb4b3',width=1)
    planet=gradient([(0,(242,134,120)),(219,(254,194,142)),(538,(255,235,172)),(H,(255,226,162))])
    planet+=np.abs(noise(7,68))[...,None]*np.array([0,3,6])
    mask=Image.new('L',(W,H))
    ImageDraw.Draw(mask).ellipse((cx-221,cy-221,cx+221,cy+221),fill=255)
    scene.paste(image(planet),(0,0),mask)
    d=ImageDraw.Draw(scene)
    for radius in [482,491,493,496,518,521,540]:
        def point(t):
            u=math.cos(t)*radius;v=math.sin(t)*76
            return cx+.93*u+.367*v,cy-.367*u+.93*v
        d.line([point(t*.004) for t in range(-255,1041)],fill='#fff3c8',width=2 if radius==496 else 1)
    d.ellipse((485,257,542,314),fill='#f6b29c')
    cloud=np.clip(a*3-.14,0,1)*np.exp(-((y-574)/152)**2)
    arr=np.asarray(scene.convert('RGB'),dtype='f')
    arr+=cloud[...,None]*np.array([41,36,34])-np.roll(cloud,9,axis=0)[...,None]*np.array([66,64,28])
    scene=ridges(image(arr))
    # 暮色中的列车驶过城市上方的高架桥。
    d=ImageDraw.Draw(scene)
    for i in range(-1,9):
        px=i*218+28
        d.rectangle((px-14,696,px+14,962),fill='#191735')
        d.arc((px-102,718,px+102,968),0,360,fill='#191735',width=10)
    d.rectangle((0,691,W,719),fill='#201b3b')
    for i in range(0,W,11):
        d.line((i,680,i,693),fill='#383150',width=2)
    d.line((0,680,W,680),fill='#171933',width=3)
    for i in range(4):
        px=356+i*218
        d.rounded_rectangle((px,604,px+213,683),radius=9,fill='#231933')
        for j in range(8):
            wx=px+11+j*25
            d.rounded_rectangle((wx,622,wx+15,645),radius=2,fill=random.choice(['#ffd289','#564350','#ffe5aa']))
        d.rectangle((px,658,px+212,661),fill='#9a5d54')
        d.rectangle((px+25,681,px+182,691),fill='#120f2c')
    d.polygon([(1227,606),(1270,606),(1346,656),(1346,681),(1227,681)],fill='#211731')
    d.polygon([(1264,618),(1276,618),(1312,642),(1264,642)],fill='#ffd28d')
    for i in range(0,W,300):
        d.line((i,562,i,693),fill='#352746',width=4)
        d.line((i-12,567,i+27,567),fill='#352746',width=4)
        d.line([(i+j,567+12*math.sin(math.pi*j/300)) for j in range(301)],fill='#543855',width=2)
    for _ in range(211):
        px=random.randrange(W);h=random.randrange(36,165);py=1041-h
        w=random.randrange(15,49)
        d.rectangle((px,py,px+w,1152),fill='#171a38')
        for yy in range(py+8,1014,13):
            if random.random()>.5:
                d.rectangle((px+5,yy,px+w-4,yy+3),fill='#bc7b71')
    return cliff(scene)


def save_ambient(poster, name):
    # 保留各自的宽高比，让毛玻璃面板与首页清晰背景对齐。
    width = 512
    height = round(width * poster.height / poster.width)
    small = poster.resize((width, height), Image.Resampling.LANCZOS)
    ambient = small.filter(ImageFilter.GaussianBlur(width / 40))
    ambient.save(OUT / f'{name}_ambient.jpg', quality=94, subsampling=1, optimize=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--sunset', action='store_true', help='重绘暮色列车及其模糊背景')
    if parser.parse_args().sunset:
        arr = np.asarray(sundown().convert('RGB'), dtype='f')
        arr += rng.normal(0, 2.3, (H, W, 1))
        poster = image(arr).convert('RGB')
        poster.save(OUT / 'sunset_poster.jpg', quality=94, subsampling=1, optimize=True)
        save_ambient(poster, 'sunset')
    else:
        with Image.open(OUT / 'default_poster.jpg') as poster:
            save_ambient(poster, 'default')


if __name__ == '__main__':
    main()
