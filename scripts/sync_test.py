"""在临时构建的 Windows 测试版中，用本地模拟响应验证自动更新。

只改动源码副本，模拟账号和抽卡接口，跳过官方资讯更新，避免这些请求联网。
"""
import argparse
import json
from pathlib import Path
import shutil
from tempfile import mkdtemp
import subprocess
import time
from types import SimpleNamespace

from window_test import click, capture, run
from workspace import copy_probe


REPLY = r'''
pub(crate) fn get(raw: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>> {
    use serde_json::json;
    let url = checked(raw, headers)?;
    let base = std::path::PathBuf::from(std::env::var_os("NINIX_DATA_DIR").unwrap());
    let case = std::fs::read_to_string(base.join("fixture-case"))?;
    let payload = if url.path() == "/binding/api/getUserGameRolesByCookieToken" {
        if case == "expired-login" { json!({"retcode":-100}) } else {
            json!({"retcode":0, "data":{"list":[]}})
        }
    } else if url.path() == "/user/wapi/getUserFullInfo" {
        json!({"retcode":0, "data":{"user_info":{"uid":"101", "nickname":"星海旅人"}}})
    } else if url.path() == "/gacha_info/api/getBeyondGachaLog" {
        let query: std::collections::HashMap<_,_> = url.query_pairs().collect();
        anyhow::ensure!(query["authkey"] == "fixture-ode", "wrong history selected");
        let pool = query["gacha_type"].as_ref();
        json!({"retcode":0,"data":{"uid":"100000001","list":[{
            "uid":"100000001", "id":pool, "op_gacha_type":pool, "schedule_id":"100", "item_id":"55",
            "rank_type":"4", "item_name":"明月", "item_type":"套装", "time":"2026-12-01 10:00:00"}]}})
    } else if url.path().ends_with("/getGachaLog") || url.path().ends_with("/getLdGachaLog") {
        let query: std::collections::HashMap<_,_> = url.query_pairs().collect();
        let pool = query.get("gacha_type").or_else(||query.get("real_gacha_type")).unwrap().as_ref();
        let target = match url.path() {
            "/gacha_info/api/getGachaLog" => "301",
            "/common/hkrpg_gacha_record/api/getGachaLog" | "/common/hkrpg_gacha_record/api/getLdGachaLog" => "11",
            "/common/gacha_record/api/getGachaLog" => "2",
            _ => anyhow::bail!("unexpected test route"),
        };
        let uid = match query["authkey"].as_ref() {
            "fixture-A" if case == "mismatch" => "900000009",
            "fixture-A" | "fixture-renewed" | "fixture-expired" => "100000001",
            "fixture-B" => "200000002", _ => anyhow::bail!("unknown test case")
        };
        if case == "expired" || query["authkey"] == "fixture-expired" { json!({"retcode":-101}) } else {
            let n: u32 = case.parse().unwrap_or(9);
            let rows: Vec<_> = (1..=n).rev().filter(|_|pool==target).map(|id| json!({
                "id":id.to_string(), "gacha_type":pool, "uid":uid, "gacha_id":"10", "name":"测试物品",
                "item_id":"122", "rank_type":"4", "lang":"zh-cn", "time":"2026-11-22 10:00:00"})).collect();
            json!({"retcode":0, "data":{"uid":uid, "list":rows}})
        }
    } else { anyhow::bail!("no network in test build"); };
    Ok(serde_json::to_vec(&payload)?)
}
'''


def prepare(root):
    probe = copy_probe(Path.cwd(), root)
    src = probe / 'crates/app/src'
    # 保留应用原有的请求校验、记录合并、存储和界面处理逻辑。
    def patch(path, old, new):
        text = path.read_text('utf8')
        assert text.count(old) == 1, (path, old)
        path.write_text(text.replace(old, new), encoding='utf8')
    patch(src/'net.rs', 'pub(crate) fn get(raw:', REPLY+'\n#[allow(dead_code)]\nfn disabled_get(raw:')
    patch(src/'media.rs', 'pub fn refresh_feed(&mut self, manual: bool, cx: &mut Context<Self>) {',
          'pub fn refresh_feed(&mut self, manual: bool, cx: &mut Context<Self>) { if std::env::var_os("NINIX_DATA_DIR").is_some() {return;}')
    patch(src/'login.rs', 'std::fs::create_dir_all(dir)?;',
          'if dir.ends_with("OfficialWeb") { return Ok(Some("account_id_v2=101; cookie_token_v2=fixture".into())); }\nstd::fs::create_dir_all(dir)?;')
    # Windows 可能调用第三方文件选择器。直接模拟选取结果，仍由应用登记游戏并检查授权。
    patch(src/'main.rs','        let folder = matches!(kind, Pick::Folder);',r'''
        if matches!(kind, Pick::History(_)) {
            let path = self.lib.dir.join("client").join("YuanShen.exe");
            cx.spawn(async move |this,cx| {
                let _ = this.update(cx, |app,cx| app.load(kind,path,cx));
            }).detach();
            return;
        }
        let folder = matches!(kind, Pick::Folder);''')
    target = Path('target/shell-probe-build').resolve()
    subprocess.run(['cargo','build','--release','--locked','--offline','-p','ninix','--target-dir',target], cwd=probe, check=True)
    shutil.copyfile(target/'release/ninix.exe',root/'probe.exe')
    print('Prepared isolated test at', root, flush=True)


def first_update(root):
    """各场景都从空白测试库开始，不使用已有授权，也不粘贴历史链接。"""
    results = {}
    for variant in ('ready', 'build-tag', 'delayed', 'different-home', 'empty-button', 'unregistered', 'select-game'):
        profile = Path(mkdtemp(dir=root, prefix=variant+'-'))
        print('Testing', profile, flush=True)
        game = profile / 'client/YuanShen.exe'
        page = game.parent / 'YuanShen_Data/webCaches/1/Cache/Cache_Data/data_2'
        page.parent.mkdir(parents=True)
        game.write_bytes(b'test only')
        games = [dict(name='原神', path=str(game), seconds=0, last_played=None)]
        if variant == 'different-home':
            games.insert(0, dict(name='其他游戏', path=str(profile/'other.exe'), seconds=0, last_played=None))
        if variant in ('unregistered','select-game'):
            games = []
        library = profile / 'library.json'
        library.write_text(json.dumps(dict(games=games,selected=0,accounts=[],wallpaper=None)))
        (profile / 'fixture-case').write_text('2')
        def open_history():
            tag = '-df01aea2' if variant == 'build-tag' else ''
            page.write_bytes(f'https://webstatic.mihoyo.com/hk4e/event/e20190909gacha{tag}/index.html?authkey=fixture-A&lang=zh-cn#/log'.encode())
        if variant not in ('delayed', 'build-tag'):
            open_history()
        def first(_, hwnd):
            click(hwnd,28,173)
            time.sleep(.55)
            capture(hwnd).save(profile/'before.png')
            if variant == 'select-game':
                click(hwnd,532,507)
            elif variant == 'empty-button':
                click(hwnd,515,485)
            else:
                click(hwnd,1122,77)
            time.sleep(.5)
            capture(hwnd).save(profile/'clicked.png')
            if variant != 'unregistered':
                click(hwnd,730,450)
                time.sleep(.8)
                capture(hwnd).save(profile/'reading.png')
                if variant in ('delayed', 'build-tag'):
                    assert not json.loads(library.read_text('utf8'))['accounts']
                    open_history()
                time.sleep(3.0)
            else:
                # 若误弹出模态窗口，下面两次点击就无法切换页面。
                click(hwnd,28,85)
                time.sleep(.4)
                from PIL import ImageChops, ImageStat
                before = capture(hwnd)
                click(hwnd,28,173)
                time.sleep(.5)
                delta = ImageStat.Stat(ImageChops.difference(before,capture(hwnd))).mean
                results['no-prompt'] = max(delta) > 3
            capture(hwnd).save(profile/'after.png')
        run(SimpleNamespace(exe=root/'probe.exe',profile=profile,output=profile/'screens',reference=None,
                            client=(1280,720),delay=1.35,open=[],steps=[first]))
        totals = {a['uid']:len(a['records']) for a in json.loads(library.read_text('utf8'))['accounts']}
        results[variant] = totals == ({} if variant == 'unregistered' else {'100000001':2})
        print(results,flush=True)
    assert all(results.values()), results


def game_pages(root):
    """验证历史页授权过期后的自动续期、各游戏记录隔离和切换游戏时取消等待。"""
    profile = Path(mkdtemp(dir=root, prefix='games-'))
    print('Testing automatic renewal and switching clients at', profile, flush=True)
    games = []
    pages = []
    for name, stem, event in [('原神','YuanShen','hk4e/event/e20190909gacha'),
                              ('崩坏：星穹铁道','StarRail','hkrpg/event/e20211215gacha'),
                              ('绝区零','ZenlessZoneZero','nap/event/e20230424gacha')]:
        game = profile / 'client' / (stem+'.exe')
        page = game.parent / (stem+'_Data') / 'webCaches/Cache/Cache_Data/data_2'
        page.parent.mkdir(parents=True)
        game.write_bytes(b'test only')
        games.append(dict(name=name, path=str(game), seconds=0, last_played=None))
        pages.append((page, event))
    def open_history(i, key):
        page, event = pages[i]
        page.write_bytes(f'https://webstatic.mihoyo.com/{event}-v3/index.html?authkey=fixture-{key}&lang=zh-cn#/log'.encode())
    library = profile / 'library.json'
    library.write_text(json.dumps(dict(games=games,selected=0,accounts=[],wallpaper=None)))
    case = profile / 'fixture-case'
    case.write_text('2')
    def check(**expected):
        accounts = json.loads(library.read_text('utf8'))['accounts']
        result = {a['game']: len(a['records']) for a in accounts}
        assert result == expected and len(accounts) == len(expected), (result, expected)
        assert all(a['uid'] == '100000001' for a in accounts)
    def step(hwnd,x,y,name,delay=.5):
        click(hwnd,x,y)
        time.sleep(delay)
        capture(hwnd).save(profile/(name+'.png'))
    def exercise_games(_, hwnd):
        open_history(0,'expired')
        step(hwnd,28,173,'first')
        step(hwnd,1122,77,'grant')
        step(hwnd,730,450,'waiting-for-fresh',1.4)
        check()
        open_history(0,'renewed')
        time.sleep(3.0)
        check(genshin=2)
        # 授权过期后，自动续期只能接受当前 UID。
        case.write_text('expired')
        step(hwnd,28,85,'leave')
        step(hwnd,28,173,'renewal',.85)
        case.write_text('5')
        open_history(0,'B')
        time.sleep(2)
        check(genshin=2)
        capture(hwnd).save(profile/'rejected-other-uid.png')
        open_history(0,'A')
        step(hwnd,934,76,'restore',2.5)
        check(genshin=5)
        # 等待星铁历史页时切到绝区零，应取消原来的等待。
        step(hwnd,142,28,'rail')
        step(hwnd,1122,77,'rail-confirm')
        step(hwnd,730,450,'rail-wait')
        step(hwnd,188,28,'switch-to-zenless')
        open_history(1,'A')
        open_history(2,'A')
        case.write_text('3')
        step(hwnd,1122,77,'zenless-confirm')
        step(hwnd,730,450,'zenless',3.1)
        check(genshin=5,zenless=3)
        case.write_text('4')
        # 本次运行已授权访问星铁，切回后应自动更新。
        step(hwnd,142,28,'rail-done',3.1)
        check(genshin=5,zenless=3,star_rail=4)
        # 颂愿和祈愿共用原神客户端，但历史页、存储和统计各自独立。
        with pages[0][0].open('ab') as stream:
            stream.write(b'\0https://webstatic.mihoyo.com/hk4e/event/e20250716gacha/index.html?authkey=fixture-ode\0')
        step(hwnd,28,303,'odes')
        step(hwnd,1201,78,'odes-confirm')
        step(hwnd,730,450,'odes-done',1.9)
        odes = json.loads((profile/'beyond.json').read_text('utf8'))
        assert len(odes['hk4e'+'_ugc'][0]['list']) == 2
        check(genshin=5,zenless=3,star_rail=4)
    run(SimpleNamespace(exe=root/'probe.exe',profile=profile,output=profile/'screens',reference=None,
                        client=(1280,720),delay=1.4,open=[],steps=[exercise_games]))
    print('Expiry, automatic renewal, wrong UID rejection, cancelled wait, 3 games and odes passed')


def exercise(root):
    profile = Path(mkdtemp(dir=root, prefix='run-'))
    exe = root / 'probe.exe'
    game = profile / 'client/YuanShen.exe'
    page = game.parent / 'YuanShen_Data/webCaches/1/Cache/Cache_Data/data_2'
    page.parent.mkdir(parents=True)
    game.write_bytes(b'not an executable')
    library = profile / 'library.json'
    games = [dict(name=name,path=str(path),seconds=0,last_played=None) for name,path in
             [('原神',game),('崩坏：星穹铁道',profile/'client/StarRail.exe')]]
    library.write_text(json.dumps(dict(games=games,selected=0,accounts=[],wallpaper=None)))
    case = profile / 'fixture-case'
    case.write_text('2')
    grant = profile / 'gacha-authorization.bin'
    session = profile / 'miyoushe.bin'
    def seed(label):
        page.write_bytes(f'https://webstatic.mihoyo.com/hk4e/event/e20190909gacha/index.html?authkey=fixture-{label}&lang=zh-cn#/log'.encode())
    def totals():
        data = json.loads(library.read_text('utf8'))
        return {a['uid']:len(a['records']) for a in data['accounts']}
    def check(expected, delay=2.4):
        time.sleep(delay)
        assert totals() == expected, (totals(),expected)
        for path in [library,session,grant]:
            if path.exists():
                assert b'fixture' not in path.read_bytes()
    def session_run(fn):
        run(SimpleNamespace(exe=exe, profile=profile, output=profile/'screens', reference=None,
                            client=(1280,720), delay=1.7, open=[], steps=[fn]))
    def step(hwnd, x, y, name, delay=.4):
        click(hwnd,x,y)
        time.sleep(delay)
        capture(hwnd).save(profile/'screens'/(name+'.png'))
    print('Testing isolated responses at',profile,flush=True)
    a,b = '100000001','200000002'
    def initial(_, hwnd):
        step(hwnd,28,645,'login')
        step(hwnd,730,450,'connected',.9)
        assert session.exists()
        step(hwnd,28,173,'gacha')
        step(hwnd,1122,77,'consent')
        assert not grant.exists() and not totals()
        step(hwnd,730,450,'refresh')
        check({a:2})
        assert grant.exists()
        capture(hwnd).save(profile/'screens/initial.png')
    seed('A')
    session_run(initial)
    case.write_text('4')
    seed('B')
    def restart(_, hwnd):
        step(hwnd,28,173,'automatic')
        check({a:4})
        step(hwnd,938,75,'other-consent')
        step(hwnd,730,450,'other')
        check({a:4,b:4})
        case.write_text('6')
        step(hwnd,86,31,'same')
        step(hwnd,28,85,'home')
        click(hwnd,28,173)
        click(hwnd,140,31)
        check({a:4,b:4})
        step(hwnd,86,31,'return')
        check({a:4,b:6})
        case.write_text('mismatch')
        step(hwnd,761,75,'choose')
        step(hwnd,761,82,'mismatch',2.1)
        check({a:4,b:6},.1)
        case.write_text('expired')
        click(hwnd,28,85)
        step(hwnd,28,173,'expired',1.4)
        check({a:4,b:6},.1)
        case.write_text('8')
        click(hwnd,28,85)
        step(hwnd,28,173,'revoked')
        check({a:4,b:6})
        case.write_text('expired-login')
        step(hwnd,28,218,'expired-login',1.0)
        assert not session.exists()
    session_run(restart)
    print('Login, first sync, saved grant, selecting another UID, cancellation, wrong UID, expiry passed')


if __name__ == '__main__':
    args = argparse.ArgumentParser()
    args.add_argument('--prepare-only', action='store_true')
    args.add_argument('--first-only', action='store_true')
    args.add_argument('--games-only', action='store_true')
    args.add_argument('--prepared', type=Path)
    options = args.parse_args()
    Path('target').mkdir(exist_ok=True)
    if options.prepared:
        base = options.prepared.resolve()
    else:
        base = Path(mkdtemp(prefix='sync-qa-', dir=Path('target').resolve()))
        prepare(base)
    if options.games_only:
        game_pages(base)
    elif not options.prepare_only:
        first_update(base)
        if not options.first_only:
            exercise(base)
            game_pages(base)
