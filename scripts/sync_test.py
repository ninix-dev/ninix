"""在临时构建的 Windows 测试版中，用本地模拟响应验证自动更新。

只改动源码副本，模拟账号和抽卡接口，跳过官方资讯更新，避免这些请求联网。
"""
import argparse
import json
from pathlib import Path
import storage_fixture as storage
import shutil
from tempfile import mkdtemp
import subprocess
import time
from types import SimpleNamespace

from window_test import toolbar, click, capture, run
from workspace import copy_probe


REPLY = r'''
pub(crate) fn get(raw: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>> {
    use serde_json::json;
    let url = checked(raw, headers)?;
    let base = std::path::PathBuf::from(std::env::var_os("NINIX_DATA_DIR").unwrap());
    let case = std::fs::read_to_string(base.join("fixture-case"))?;
    anyhow::ensure!(!headers.iter().any(|(_,v)| v.contains("stoken") || v.contains("game-fixture")));
    let payload = if url.path() == "/binding/api/getUserGameRolesByCookieToken" {
        if case == "expired-login" {
            std::fs::write(base.join("expired-binding"), b"")?;
            json!({"retcode":-100})
        } else if url.query() == Some("game_biz=hk4e_cn") {
            json!({"retcode":0,"data":{"list":[{"game_biz":"hk4e_cn","game_uid":"100000001",
                "region":"cn_gf01","region_name":"天空岛","nickname":"测试旅行者","level":56}]}})
        } else {
            json!({"retcode":0, "data":{"list":[]}})
        }
    } else if url.path() == "/game_record/app/genshin/api/dailyNote" {
        anyhow::ensure!(url.query_pairs().any(|(k,v)| k=="role_id" && v=="100000001"));
        let file = base.join("note-requests");
        let count = std::fs::read_to_string(&file).ok().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        std::fs::write(file, (count + 1).to_string())?;
        let resin = if count == 0 { 126 } else { 180 };
        json!({"retcode":0,"data":{
            "current_resin":resin,"max_resin":200,"resin_recovery_time":(200-resin)*480,
            "finished_task_num":3,"total_task_num":4,"is_extra_task_reward_received":false,
            "current_home_coin":840,"max_home_coin":2400,"home_coin_recovery_time":"187158",
            "remain_resin_discount_num":2,"resin_discount_num_limit":3,
            "week_active_progress":{"unlock":true,"progress_current":4,"progress_total":8},
            "current_expedition_num":4,"max_expedition_num":5,"expeditions":[
                {"name":"安柏","status":"Finished","remained_time":"0"},
                {"name":"凯亚","remained_time":"6300"},{"name":"丽莎","remained_time":"12500"},
                {"name":"菲谢尔","remained_time":"41800"}
            ]
        }})
    } else if url.path() == "/game_record/app/genshin/api/spiralAbyss" {
        let field = |key: &str| headers.iter().find(|(k,_)| k.eq_ignore_ascii_case(key)).map(|(_,v)| *v);
        let device = std::fs::read_to_string(base.join("device-registered"))?;
        anyhow::ensure!(field("x-rpc-device_id") == Some(device.as_str()) && field("x-rpc-device_fp") == Some("site-fp"));
        anyhow::ensure!(field("Cookie").is_some_and(|v| v.contains("cookie_token_v2=fixture") && !v.contains("site-")));
        std::fs::write(base.join("device-on-record"), b"")?;
        if base.join("records-opened").exists() {
            std::fs::write(base.join("abyss-reloaded"), b"")?;
            json!({"retcode":0,"data":{"max_floor":"11-3","total_star":27,"total_battle_times":12}})
        } else {
            std::fs::write(base.join("abyss-restricted"), b"")?;
            json!({"retcode":5003})
        }
    } else if url.path() == "/game_record/app/genshin/api/role_combat" {
        let avatar = json!({"avatar_id":1,"name":"甲","level":90,"image":"https://act-webstatic.mihoyo.com/test.png?strip=1"});
        let team = json!([avatar,{"avatar_id":2,"name":"乙","level":80,"image":"https://act-webstatic.mihoyo.com/test.png"}]);
        json!({"retcode":0,"data":{"data":[{"has_data":true,
            "stat":{"difficulty_id":4,"max_round_id":8,"medal_num":8,"coin_num":1335},
            "detail":{"rounds_data":[{"round_id":1,"avatars":team},{"round_id":2,"avatars":team}]}}]}})
    } else if url.as_str() == "https://webstatic.mihoyo.com/upload/event/reward.png" {
        anyhow::ensure!(headers.is_empty());
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(64,64,image::Rgba([250,207,77,255])).write_to(&mut out,image::ImageFormat::Png)?;
        return Ok(out.into_inner());
    } else if url.as_str() == "https://act-webstatic.mihoyo.com/test.png" {
        anyhow::ensure!(headers.is_empty());
        if std::fs::File::create_new(base.join("avatar-fetched")).is_err() {
            std::fs::write(base.join("avatar-refetched"), b"")?;
            anyhow::bail!("unexpected repeat avatar request");
        }
        std::thread::sleep(std::time::Duration::from_millis(750));
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(96,96,image::Rgba([28,219,191,255])).write_to(&mut out,image::ImageFormat::Png)?;
        return Ok(out.into_inner());
    } else if case == "portrait" && url.path() == "/game_record/app/genshin/api/index" {
        std::fs::write(base.join("overview-request"), b"")?;
        json!({"retcode":0,"data":{"stats":{"active_day_number":20},"avatars":[]}})
    } else if url.path().starts_with("/game_record/") {
        std::fs::write(base.join("unexpected-records"), b"")?;
        anyhow::bail!("unexpected records query")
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


PASSPORT = r'''
pub(crate) fn transport() -> Result<impl FnMut(launch::Request<'_>) -> std::io::Result<Vec<u8>>> {
    use serde_json::json;
    let base = std::path::PathBuf::from(std::env::var_os("NINIX_DATA_DIR").unwrap());
    Ok(move |req: launch::Request<'_>| {
        assert_eq!(req.host, "passport-api.mihoyo.com");
        let body: serde_json::Value = serde_json::from_slice(req.body)?;
        let data = match req.path {
            "/account/ma-cn-session/app/verify" => {
                assert!(body["token"]["token"] == "initial-fixture" && body["mid"] == "example");
                std::fs::write(base.join("passport-verified"), b"")?;
                json!({"user_info":{"aid":"101","mid":"example"},
                    "new_token":{"token_type":1,"token":"game-fixture"}})
            }
            "/account/ma-cn-session/app/exchange" => {
                assert!(body["src_token"]["token"] == "game-fixture" && body["mid"] == "example");
                let kind = body["dst_token_type"].as_u64().unwrap();
                let value = match kind { 2 => "web-fixture", 4 => "fixture", _ => panic!() };
                json!({"token":{"token_type":kind,"token":value},"user_info":{"aid":101,"mid":"example"}})
            }
            _ => panic!("unexpected passport request"),
        };
        Ok(serde_json::to_vec(&json!({"retcode":0,"data":data}))?)
    })
}
'''


CHECKIN = r'''
fn send(req: Request<'_>) -> io::Result<Vec<u8>> {
    use serde_json::json;
    let base = std::path::PathBuf::from(std::env::var_os("NINIX_DATA_DIR").unwrap());
    let log = base.join("checkin-requests");
    let mut trace = std::fs::read_to_string(&log).unwrap_or_default();
    let auth = req.headers.iter().find(|(k,_)| k.eq_ignore_ascii_case("cookie"));
    let data = if req.path.starts_with("/event/luna/home?") {
        assert!(auth.is_none() && req.body.is_none());
        trace.push('C');
        let awards = (1..=31).map(|day| json!({"name":"模拟物品","cnt":day*10,
            "icon":"https://webstatic.mihoyo.com/upload/event/reward.png"})).collect::<Vec<_>>();
        json!({"month":today().month(),"awards":awards})
    } else {
        assert!(auth.unwrap().1.contains("cookie_token_v2=fixture"));
        if let Some(body) = req.body {
            assert_eq!(req.path,"/event/luna/sign");
            let payload:serde_json::Value = serde_json::from_slice(body).unwrap();
            assert!(payload["uid"]=="100000001" && payload["region"]=="cn_gf01");
            trace.push('S');
            json!({"is_risk":trace.matches('S').count()==1})
        } else {
            assert!(req.path.starts_with("/event/luna/info?") && req.path.ends_with("region=cn_gf01&uid=100000001"));
            trace.push('I');
            let signed = trace.matches('S').count() >= 2;
            // 状态查询可能不回传区服。请求与提交仍须使用所选角色的 cn_gf01。
            json!({"region":"","today":today().to_string(),"total_sign_day":if signed {6} else {5},"is_sign":signed})
        }
    };
    std::fs::write(log, trace)?;
    Ok(json!({"retcode":0,"data":data}).to_string().into_bytes())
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
    patch(src/'game_login.rs', 'pub(crate) fn transport()', PASSPORT+'\n#[allow(dead_code)]\nfn disabled_transport()')
    patch(src/'ui/battle/profile.rs', 'let member = Member::from_session(session);', r'''
        if session.records.contains("ltoken_v2=web-fixture") {
            anyhow::ensure!(session.id == "101" && session.launch == "mid=example; stoken=game-fixture");
            std::fs::write(self.lib.dir.join("passport-confirmed"), b"")?;
        }
        let member = Member::from_session(session);''')
    patch(src/'ui/battle/checkin.rs', 'fn send(req:', CHECKIN+'\n#[allow(dead_code)]\nfn disabled_send(req:')
    patch(src/'media.rs', 'pub fn refresh_feed(&mut self, manual: bool, cx: &mut Context<Self>) {',
          'pub fn refresh_feed(&mut self, manual: bool, cx: &mut Context<Self>) { if std::env::var_os("NINIX_DATA_DIR").is_some() {return;}')
    # 只替换登录页的静态资源。保留 WebView2、组件回调、账号核验和战绩会话交换。
    patch(src/'login/passport/assets.rs', 'pub(super) fn load(cache: &Path) -> Result<Assets> {', r'''
pub(super) fn load(_: &Path) -> Result<Assets> {
    let base = std::path::PathBuf::from(std::env::var_os("NINIX_DATA_DIR").unwrap());
    let cancelled = std::fs::read_to_string(base.join("fixture-case"))? == "cancel-login";
    let action = if cancelled {
        "HYPClient.invokeMethod('exitApp')"
    } else {
        "HYPClient.invokeMethod('sendBetaLoginCredential',{aid:'101',mid:'example',cookie:'initial-fixture'})"
    };
    let page = format!(r#"<!DOCTYPE html><link rel="icon" href="data:,"><script>{action}</script>"#);
    Ok(Assets::from([("index.html", page.into_bytes())]))
}
#[allow(dead_code)]
fn disabled_load(cache: &Path) -> Result<Assets> {''')
    # 在进入战绩 STA 前检查角色与授权，不把虚构会话交给浏览器。
    patch(src/'login/window.rs', '    let user = bridge::user_info(role);', r"""
    let user = bridge::user_info(role);
    if let Some(dir_name) = std::env::var_os("NINIX_DATA_DIR") {
        let base = std::path::PathBuf::from(dir_name);
        anyhow::ensure!(dir == base.join("data") && active.strong_count() != 0);
        anyhow::ensure!(records::web_fields(&session).any(|(k,v)| k=="cookie_token_v2" && v=="fixture"));
        anyhow::ensure!(game == GameId::Genshin);
        anyhow::ensure!(user["id"] == 100000001 && user["nickname"] == "测试旅行者");
        let marker = base.join("records-opened");
        let count = std::fs::read_to_string(&marker).ok().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        std::fs::write(marker, (count + 1).to_string())?;
        return Ok(());
    }
    """)
    # 仅替换网络，仍由原生 Rust 模板生成设备并执行注册、复用和加密缓存。
    patch(src/'login/device.rs', 'fn register(body: &[u8]) -> Result<Vec<u8>> {', r'''
fn register(body: &[u8]) -> Result<Vec<u8>> {
    let dir = std::path::PathBuf::from(std::env::var_os("NINIX_DATA_DIR").unwrap());
    let profile: serde_json::Value=serde_json::from_slice(body)?;
    let app_id = profile["bbs_device_id"].as_str().unwrap();
    anyhow::ensure!(app_id.len()==36 && profile["app_name"]=="bbs_cn");
    let mut marker=std::fs::File::create_new(dir.join("device-registered"))?;
    std::io::Write::write_all(&mut marker, app_id.as_bytes())?;
    Ok(br#"{"retcode":0,"data":{"code":200,"device_fp":"site-fp"}}"#.to_vec())
}
#[allow(dead_code)]
fn disabled_register(body: &[u8]) -> Result<Vec<u8>> {''')
    # Windows 可能调用第三方文件选择器。直接模拟选取结果，仍由应用登记游戏并检查授权。
    patch(src/'files.rs','        let folder = matches!(kind, Pick::Folder);',r'''
        if matches!(kind, Pick::History(_)) {
            let path = self.lib.dir.with_file_name("client").join("YuanShen.exe");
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

        storage.seed(profile, dict(games=games,selected=0,accounts=[],wallpaper=None))
        (profile / 'fixture-case').write_text('2')
        def open_history():
            tag = '-df01aea2' if variant == 'build-tag' else ''
            page.write_bytes(f'https://webstatic.mihoyo.com/hk4e/event/e20190909gacha{tag}/index.html?authkey=fixture-A&lang=zh-cn#/log'.encode())
        if variant not in ('delayed', 'build-tag'):
            open_history()
        def first(_, hwnd):
            click(hwnd,*toolbar(hwnd, 'gacha'))
            time.sleep(.55)
            capture(hwnd).save(profile/'before.png')
            if variant == 'different-home':
                # 选中其他游戏时不能借用原神的安装或授权，先在底栏明确切换到原神。
                click(hwnd, *toolbar(hwnd, 'game1', games=1))
                time.sleep(.55)
            if variant == 'select-game':
                click(hwnd,618,468)
            elif variant == 'empty-button':
                click(hwnd,551,458)
            else:
                click(hwnd,1122,90)
            time.sleep(.5)
            capture(hwnd).save(profile/'clicked.png')
            if variant != 'unregistered':
                click(hwnd,730,450)
                time.sleep(.8)
                capture(hwnd).save(profile/'reading.png')
                if variant in ('delayed', 'build-tag'):
                    assert not storage.read(profile)['accounts']
                    open_history()
                time.sleep(3.0)
            else:
                # 若误弹出模态窗口，下面两次点击就无法切换页面。
                click(hwnd,*toolbar(hwnd, 'home'))
                time.sleep(.4)
                from PIL import ImageChops, ImageStat
                before = capture(hwnd)
                click(hwnd,*toolbar(hwnd, 'gacha'))
                time.sleep(.5)
                delta = ImageStat.Stat(ImageChops.difference(before,capture(hwnd))).mean
                results['no-prompt'] = max(delta) > 3
            capture(hwnd).save(profile/'after.png')
        run(SimpleNamespace(exe=root/'probe.exe',profile=profile,output=profile/'screens',reference=None,
                            client=(1280,720),delay=1.35,open=[],steps=[first]))
        totals = {a['uid']:len(a['records']) for a in storage.read(profile)['accounts']}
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

    storage.seed(profile, dict(games=games,selected=0,accounts=[],wallpaper=None))
    case = profile / 'fixture-case'
    case.write_text('2')
    def check(**expected):
        accounts = storage.read(profile)['accounts']
        result = {a['game']: len(a['records']) for a in accounts}
        assert result == expected and len(accounts) == len(expected), (result, expected)
        assert all(a['uid'] == '100000001' for a in accounts)
    def step(hwnd,x,y,name,delay=.5):
        click(hwnd,x,y)
        time.sleep(delay)
        capture(hwnd).save(profile/(name+'.png'))
    def exercise_games(_, hwnd):
        open_history(0,'expired')
        step(hwnd,*toolbar(hwnd, 'gacha'),'first')
        step(hwnd,1122,90,'grant')
        step(hwnd,730,450,'waiting-for-fresh',1.4)
        check()
        open_history(0,'renewed')
        time.sleep(3.0)
        check(genshin=2)
        # 授权过期后，自动续期只能接受当前 UID。
        case.write_text('expired')
        step(hwnd,*toolbar(hwnd, 'home'),'leave')
        step(hwnd,*toolbar(hwnd, 'gacha'),'renewal',.85)
        case.write_text('5')
        open_history(0,'B')
        time.sleep(2)
        check(genshin=2)
        capture(hwnd).save(profile/'rejected-other-uid.png')
        open_history(0,'A')
        step(hwnd,934,90,'restore',2.5)
        check(genshin=5)
        # 等待星铁历史页时切到绝区零，应取消原来的等待。
        step(hwnd,*toolbar(hwnd, 'game2'),'rail')
        step(hwnd,1122,90,'rail-confirm')
        step(hwnd,730,450,'rail-wait')
        step(hwnd,*toolbar(hwnd, 'game3'),'switch-to-zenless')
        open_history(1,'A')
        open_history(2,'A')
        case.write_text('3')
        step(hwnd,1122,90,'zenless-confirm')
        step(hwnd,730,450,'zenless',3.1)
        check(genshin=5,zenless=3)
        case.write_text('4')
        # 本次运行已授权访问星铁，切回后应自动更新。
        step(hwnd,*toolbar(hwnd, 'game2'),'rail-done',3.1)
        check(genshin=5,zenless=3,star_rail=4)
        # 颂愿和祈愿共用原神客户端，但历史页、存储和统计各自独立。
        with pages[0][0].open('ab') as stream:
            stream.write(b'\0https://webstatic.mihoyo.com/hk4e/event/e20250716gacha/index.html?authkey=fixture-ode\0')
        step(hwnd,*toolbar(hwnd, 'odes'),'odes')
        step(hwnd,1201,78,'odes-confirm')
        step(hwnd,730,450,'odes-done',1.9)
        assert storage.odes(profile) == 2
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

    games = [dict(name=name,path=str(path),seconds=0,last_played=None) for name,path in
             [('原神',game),('崩坏：星穹铁道',profile/'client/StarRail.exe'),('崩坏3',profile/'client/BH3.exe')]]
    for entry in games[1:]:
        Path(entry['path']).touch()
    storage.seed(profile, dict(games=games,selected=0,accounts=[],wallpaper=None))
    case = profile / 'fixture-case'
    case.write_text('2')
    grant = storage.data(profile) / 'credentials/gacha-authorization.bin'
    session = storage.data(profile) / 'credentials/miyoushe.bin'
    notes = profile / 'note-requests'
    def seed(label):
        page.write_bytes(f'https://webstatic.mihoyo.com/hk4e/event/e20190909gacha/index.html?authkey=fixture-{label}&lang=zh-cn#/log'.encode())
    def totals():
        data = storage.read(profile)
        return {a['uid']:len(a['records']) for a in data['accounts']}
    def check(expected, delay=2.4):
        time.sleep(delay)
        assert totals() == expected, (totals(),expected)
        for path in [storage.database(profile),session,grant]:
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
    thumbnails = profile/'cache/record-avatars'
    rewards = set()

    def check_team(hwnd, name):
        # 两幕中的四个位置共用一张测试图，不应重复下载或只显示首字。
        team = capture(hwnd)
        team.save(profile/'screens'/(name+'.png'))
        for x in (565,641):
            for y in (343,527):
                r,g,b = team.getpixel((x,y))
                assert r < 45 and g > 205 and 175 < b < 205, (name,x,y,r,g,b)
        assert (profile/'avatar-fetched').exists() and not (profile/'avatar-refetched').exists()
        # 战绩缩略图和签到图标共用目录。保留奖励缓存，只应新增一张角色图。
        cached = set(thumbnails.glob('*.png'))
        assert rewards.issubset(cached) and len(cached - rewards) == 1

    def initial(_, hwnd):
        step(hwnd,*toolbar(hwnd, 'profile'),'login')
        step(hwnd,*toolbar(hwnd, 'web-login'),'connected',2.5)
        assert (storage.data(profile)/'passport-confirmed').exists()
        assert (profile/'passport-verified').exists()
        assert session.exists() and notes.read_text() == '1'
        # 当前值 126/200。进度条左端已填充，右侧 80% 处还没有填充。
        sample = capture(hwnd)
        assert sample.getpixel((1060,112)) == (183,234,255)
        assert sample.getpixel((1199,112)) != (183,234,255)
        step(hwnd,*toolbar(hwnd, 'daily'),'note')
        assert notes.read_text() == '1'
        step(hwnd,1155,209,'note-refreshed',.75)
        assert notes.read_text() == '2'
        assert capture(hwnd).getpixel((1199,112)) == (183,234,255), 'Expected 180/200 resin'
        step(hwnd,600,340,'note-home')
        step(hwnd,*toolbar(hwnd, 'gacha'),'gacha')
        step(hwnd,1122,90,'consent')
        assert not grant.exists() and not totals()
        step(hwnd,730,450,'refresh')
        check({a:2})
        assert grant.exists()
        capture(hwnd).save(profile/'screens/initial.png')
    def rejected(_, hwnd):
        step(hwnd,*toolbar(hwnd, 'profile'),'login-first')
        step(hwnd,*toolbar(hwnd, 'web-login'),case.read_text(),2.5)
        assert not session.exists() and not notes.exists()
    case.write_text('cancel-login')
    session_run(rejected)
    assert (profile/'cache/webview2/login').exists() and not (profile/'passport-verified').exists()
    case.write_text('expired-login')
    session_run(rejected)
    assert (profile/'expired-binding').exists()
    (profile/'passport-verified').unlink()
    (storage.data(profile)/'passport-confirmed').unlink()
    case.write_text('2')
    seed('A')
    session_run(initial)
    case.write_text('4')
    seed('B')
    def restart(_, hwnd):
        step(hwnd,*toolbar(hwnd, 'gacha'),'automatic')
        check({a:4})
        step(hwnd,938,90,'other-consent')
        step(hwnd,730,450,'other')
        check({a:4,b:4})
        case.write_text('6')
        step(hwnd,*toolbar(hwnd, 'game1', games=2),'same')
        step(hwnd,*toolbar(hwnd, 'home'),'home')
        click(hwnd,*toolbar(hwnd, 'gacha'))
        click(hwnd,*toolbar(hwnd, 'game2', games=2))
        check({a:4,b:4})
        # 即使原神授权仍然有效，切换到不支持抽卡的游戏也不能更新其中任何一个 UID。
        step(hwnd,*toolbar(hwnd, 'home'),'home-before-unsupported')
        step(hwnd,*toolbar(hwnd, 'home-game3'),'unsupported-home')
        step(hwnd,*toolbar(hwnd, 'gacha'),'unsupported')
        assert storage.read(profile, records=False)['selected'] == 2
        check({a:4,b:4})
        step(hwnd,*toolbar(hwnd, 'game1', games=2),'return')
        check({a:4,b:6})
        case.write_text('mismatch')
        step(hwnd,761,90,'choose')
        step(hwnd,761,96,'mismatch',2.1)
        check({a:4,b:6},.1)
        case.write_text('expired')
        click(hwnd,*toolbar(hwnd, 'home'))
        step(hwnd,*toolbar(hwnd, 'gacha'),'expired',1.4)
        check({a:4,b:6},.1)
        case.write_text('8')
        click(hwnd,*toolbar(hwnd, 'home'))
        step(hwnd,*toolbar(hwnd, 'gacha'),'revoked')
        check({a:4,b:6})
        before = session.read_bytes()
        step(hwnd,*toolbar(hwnd, 'battle'),'records-toolbox',.7)
        assert not (profile/'records-opened').exists() and session.read_bytes() == before
        # 登录和重新启动时各取一次便笺，手动刷新一次，切回首页沿用缓存。
        assert (profile/'device-registered').exists() and notes.read_text() == '3'
        assert not (profile/'abyss-restricted').exists()
        # I 为状态查询，C 为公开日历，S 为模拟提交。首次遇到验证，刷新后由用户再次点击。
        trace = profile / 'checkin-requests'
        assert not trace.exists()
        step(hwnd,220,369,'checkin-calendar',.7)
        assert trace.read_text() == 'IC'
        rewards.update(thumbnails.glob('*.png'))
        assert len(rewards) == 1
        assert capture(hwnd).getpixel((427,270))[:3] == (250,207,77)
        step(hwnd,1190,153,'checkin-verify')
        step(hwnd,1190,153,'checkin-blocked')
        assert trace.read_text() == 'ICIS'
        step(hwnd,1228,102,'checkin-refresh')
        assert trace.read_text() == 'ICISIC'
        step(hwnd,1190,153,'checkin-signed')
        step(hwnd,1190,153,'checkin-no-repeat')
        assert trace.read_text() == 'ICISICISI' and session.read_bytes() == before
        assert not (profile/'records-opened').exists()
        step(hwnd,220,241,'abyss-restricted',.6)
        assert (profile/'device-on-record').exists() and (profile/'device-registered').exists()
        assert (profile/'abyss-restricted').exists() and not (profile/'records-opened').exists()
        step(hwnd,1036,625,'official-records',1.0)
        assert (profile/'records-opened').exists() and session.read_bytes() == before
        assert not (profile/'abyss-reloaded').exists()
        step(hwnd,377,110,'abyss-reloaded',.6)
        assert (profile/'abyss-reloaded').exists() and session.read_bytes() == before
        step(hwnd,143,694,'empty-sidebar',.4)
        assert session.read_bytes() == before
        step(hwnd,220,281,'team-loading',.2)
        time.sleep(1.1)
        check_team(hwnd,'team')
        # 在打开战绩窗口前验证四个入口都传递了相同的授权和当前角色。
        opened = profile / 'records-opened'
        assert opened.read_text() == '1'
        case.write_text('portrait')
        before = session.read_bytes()
        step(hwnd,220,159,'official-sidebar',.7)
        assert opened.read_text() == '2'
        step(hwnd,212,98,'role-menu')
        step(hwnd,192,286,'official-portrait',.7)
        assert opened.read_text() == '3'
        step(hwnd,212,98,'role-menu-again')
        step(hwnd,192,252,'overview',.7)
        assert (profile/'overview-request').exists()
        step(hwnd,400,628,'official-overview',.7)
        assert opened.read_text() == '4' and session.read_bytes() == before
        assert not (profile/'unexpected-records').exists()
    session_run(restart)
    def cached_team(_, hwnd):
        step(hwnd,*toolbar(hwnd, 'battle'),'team-reopened',.6)
        step(hwnd,220,281,'team-reopening',.7)
        check_team(hwnd,'team-cached')
    session_run(cached_team)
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
