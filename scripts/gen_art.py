"""用 NumPy 和 Pillow 生成「月下旅人」「暮色列车」两张内置插画及其模糊背景。"""
from pathlib import Path
import math
import random
import numpy as np
from PIL import Image, ImageChops, ImageDraw, ImageFilter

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


def sky():
    base=gradient([(0,(7,12,38)),(285,(23,44,99)),(525,(70,110,183)),(705,(212,168,192)),
                   (786,(255,203,167)),(800,(124,161,203)),(920,(49,93,155)),(1152,(9,24,54))])
    glow(base,925,380,396,394,(22,89,93))
    glow(base,380,435,331,212,(46,14,36))
    glow(base,864,756,313,110,(60,72,39))
    # 叠加散射光带，让靠近地平线的一侧更亮。
    clouds=noise(7,19)*.52+noise(16,43)*.27+noise(34,83)*.15+noise(72,152)*.08+noise(192,370)*.04
    base+=clouds[...,None]*np.array([7,7,13])
    for i in range(3):
        path=360-0.27*x+np.sin(.005*x+i*.28)*81+np.cos(.009*x)*19+i*34
        d=y-path+noise(9,9)*9
        threads=np.clip(noise(235,2)*.055+noise(32,2)*.17+.85,0,1.4)
        falloff=np.exp(-np.abs(d)/(15+i*7))*.26+np.exp(-np.abs(d)/110)*(d<0)*.32
        base+=(threads*falloff*np.exp(-((x-550)/607)**2))[...,None]*np.array([(43,98,123),(9,115,107),(126,83,123)][i])
    # 地平线附近聚集着断续的云层。
    shadow=np.clip((clouds+.25*np.sin(.034*y+.002*x)-.26)*2.4,0,1)*np.exp(-((y-598)/150)**2)
    base+=shadow[...,None]*np.array([25,13,22])
    base-=np.roll(shadow,8,axis=0)[...,None]*np.array([68,54,24])
    stretch=np.exp(-((x-886)/(37+np.clip(y-787,0,360)*.54))**2)
    base+=(stretch*(y>789)*np.exp(-((y-795)/135)**2)*(1+noise(47,524)*.47))[...,None]*np.array([110,72,32])
    return image(base)


def cosmos(scene):
    layer=Image.new('RGBA',(W,H))
    d=ImageDraw.Draw(layer)
    for _ in range(1900):
        a=random.randrange(W);b=random.randrange(676)
        r=random.choices([0,1,2],[.8,.18,.02])[0]
        d.ellipse((a-r,b-r,a+r+1,b+r+1),fill=(218,242,255,int(random.randrange(66,255)*(1-b/780))))
    for _ in range(29):
        a=random.randrange(W);b=random.randrange(566);r=random.randrange(4,14)
        d.polygon([(a,b-r),(a+1,b-1),(a+r*.72,b),(a+1,b+1),(a,b+r),(a-1,b+1),(a-r*.72,b),(a-1,b-1)],(245,255,255,216))
    for a,b,length in [(489,392,369),(622,422,168),(230,212,139),(1249,341,215),(111,391,170)]:
        for j in range(length):
            t=j/length
            d.line((a+j,b-j*.54,a+j+1,b-j*.54-.54),(219,246,255,int(249*(1-t)**2)),width=2 if j<68 else 1)
        d.ellipse((a-3,b-3,a+3,b+3),fill='white')
    scene=Image.alpha_composite(scene,layer.filter(ImageFilter.GaussianBlur(4)))
    scene=Image.alpha_composite(scene,layer)
    # 在月牙周围叠加光晕、圆轨道和倾斜的椭圆轨道，沿轨道点缀卫星。
    cx,cy,r=924,318,148
    mask=Image.new('L',(W,H)); m=ImageDraw.Draw(mask)
    m.ellipse((cx-r,cy-r,cx+r,cy+r),255)
    m.ellipse((cx-r+39,cy-r-47,cx+r+51,cy+r-35),0)
    moon=Image.new('RGBA',(W,H),(236,253,255,255));moon.putalpha(mask)
    glow_mask=mask.filter(ImageFilter.GaussianBlur(32))
    halo=Image.new('RGBA',(W,H),(159,239,255,255));halo.putalpha(glow_mask)
    scene=Image.alpha_composite(scene,halo)
    scene=Image.alpha_composite(scene,moon.filter(ImageFilter.GaussianBlur(.7)))
    rings=Image.new('RGBA',(W,H));d=ImageDraw.Draw(rings)
    for rad,short,angle in [(220,220,0),(258,258,0),(547,102,-.36),(553,104,-.36)]:
        def orbit(t):
            a=math.cos(t)*rad;b=math.sin(t)*short
            return cx+a*math.cos(angle)-b*math.sin(angle),cy+b*math.cos(angle)+a*math.sin(angle)
        d.line([orbit(i*.005) for i in range(1259)],fill=(230,252,255,78 if rad!=553 else 35),width=1)
        if rad in (220,547):
            for t in [1.1,2.29,4.35,5.34]:
                a,b=orbit(t); d.ellipse((a-4,b-4,a+4,b+4),fill=(254,248,209,218))
    return Image.alpha_composite(scene,rings)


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


def traveller(scene):
    # 以两倍分辨率绘制人物剪影，用三次贝塞尔曲线勾勒围巾和头发。
    layer=Image.new('RGBA',(2*W,2*H));d=ImageDraw.Draw(layer)
    def shape(start,*curves,fill):
        p=np.array(start); points=[p]
        for coords in curves:
            if len(coords)==2:
                p=np.array(coords);points.append(p);continue
            a,b,end=np.array(coords).reshape(3,2)
            for t in np.linspace(0,1,36):
                points.append((1-t)**3*p+3*t*(1-t)**2*a+3*t*t*(1-t)*b+t**3*end)
            p=end
        d.polygon([tuple(2*v) for v in points],fill=fill)
    dark='#08162f'
    shape((1079,608),(948,631,952,513,767,552),(852,501,951,528,996,557),(1044,589),(1007,537,907,484,833,504),(939,444,1044,512,1081,572),fill='#15274a')
    shape((1201,434),(1211,464),(1202,492),(1189,465),fill='#fff3c4')
    shape((1198,487),(1204,487),(1226,994),(1218,995),fill=dark)
    shape((1187,454),(1173,478,1198,502,1216,476),(1213,493,1192,505,1181,481),fill='#e8c48b')
    shape((1044,671),(1112,632),(1192,586),(1200,571),(1208,574),(1209,594),(1192,602),(1134,658),(1100,752),fill=dark)
    shape((1022,589),(1003,571,1014,521,1042,519),(1077,506,1092,561,1061,584),(1065,608),(1096,628),(1100,704),(1186,848,1170,904,1212,961),(1092,944),(1073,1014),(1043,1014),(1033,920),(992,1005),(962,1005),(978,902),(886,887),(961,739,957,720,986,641),(1022,605),fill=dark)
    shape((1022,609),(960,612,903,704,818,709),(883,710,915,700,953,676),(893,750,912,802,761,814),(916,806,929,875,1010,831),(1082,781,1072,666,1090,639),fill='#102043')
    shape((1063,647),(1029,751,994,842,889,812),(944,819,998,790,1063,647),fill='#304874')
    shape((1070,610),(971,632,924,519,780,628),(906,551,950,697,1064,628),fill='#e6ae7e')
    shape((1036,624),(886,615,903,700,730,649),(836,698,919,675,1036,624),fill='#ffd89e')
    shape((1015,548),(1036,490,1110,539,1062,615),(1039,578,978,607,940,551),(995,582,984,567,1015,548),fill='#132444')
    shape((1055,515),(1040,491),(1063,511),(1080,489),(1073,524),fill='#f1cb92')
    shape((1084,665),(1093,699,1128,740,1116,825),(1103,761,1079,724,1084,665),fill='#28456c')
    layer=layer.resize((W,H),Image.Resampling.LANCZOS)
    rim=Image.new('RGBA',(W,H),(186,245,255,255))
    rim.putalpha(ImageChops.offset(layer.getchannel('A'),-2,-2).filter(ImageFilter.GaussianBlur(1.6)))
    return Image.alpha_composite(Image.alpha_composite(scene,rim),layer)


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


def save(scene, name):
    arr=np.asarray(scene.convert('RGB'),dtype='f')
    arr+=rng.normal(0,2.3,(H,W,1))
    poster=image(arr).convert('RGB')
    poster.save(OUT/f'{name}_poster.jpg',quality=94,subsampling=1,optimize=True)
    ambient=poster.resize((512,384),Image.Resampling.LANCZOS).filter(ImageFilter.GaussianBlur(12))
    ambient.save(OUT/f'{name}_ambient.jpg',quality=94,subsampling=1,optimize=True)


def main():
    scene=cliff(traveller(ridges(cosmos(sky()))))
    arr=np.asarray(scene.convert('RGB'),dtype='f')
    glow(arr,1200,462,32,47,(76,68,45))
    save(image(arr),'default')
    save(sundown(),'sunset')


if __name__=='__main__':
    main()
