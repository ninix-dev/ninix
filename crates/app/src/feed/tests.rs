use super::*;
use serde_json::json;
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(windows)]
#[test]
#[ignore = "需联网核对鸣潮公告、图标和动态背景地址，不下载视频"]
fn kuro_homepage() -> Result<()> {
    let temp = Temp::new()?;
    let feed = refresh(&temp.0, Product::WUWA)?;
    assert!(
        feed.posts
            .iter()
            .any(|p| p.category == "公告" && !p.date.is_empty())
    );
    assert!(!feed.banners.is_empty());
    assert!(feed.current_icon(Product::WUWA).is_some());
    let offline = cached(&temp.0, Product::WUWA).unwrap();
    let bg = offline.background(None, true).unwrap();
    let url = bg.video_url.as_deref().unwrap();
    assert!(bg.image.is_file() && cached_video(&temp.0, Product::WUWA, url).is_none());
    assert_eq!(offline.posts.len(), feed.posts.len());
    Ok(())
}

#[test]
fn product_cache_keys() {
    for p in Product::all() {
        assert_eq!(
            serde_json::from_value::<Product>(json!(p.key())).unwrap(),
            p
        );
        if let Product::Hoyo(g) = p {
            assert_eq!(
                serde_json::to_value(p).unwrap(),
                serde_json::to_value(g).unwrap()
            );
        }
    }
}

const IMAGE: &str = "https://launcher-webstatic.mihoyo.com/launcher-public/cover.png";
const VIDEO: &str = "https://launcher-webstatic.mihoyo.com/launcher-public/background.webm";

struct Temp(PathBuf);

impl Temp {
    fn new() -> Result<Self> {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let path = std::env::temp_dir().join(format!("ninix-feed-{}-{stamp}", std::process::id()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        // 该临时目录由本次测试独占，与用户的游戏库隔离。
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn launcher_content_keeps_related_assets_together() {
    use std::cell::RefCell;
    struct Responses(RefCell<std::vec::IntoIter<serde_json::Value>>);
    impl ninix_hoyo_sdk::Transport for Responses {
        fn get(&self, _: &str, headers: &[(&str, &str)]) -> std::io::Result<Vec<u8>> {
            assert!(headers.is_empty());
            let data = self.0.borrow_mut().next().unwrap();
            Ok(json!({"retcode": 0, "data": data}).to_string().into_bytes())
        }
    }
    let game = LauncherGame::StarRail;
    let game_id = LauncherGame::id;
    let id = game_id(game);
    let link = "https://www.miyoushe.com/sr/article/123";
    let content = json!({
        "game": {"id": id},
        "posts": [
            {"type":"POST_TYPE_ANNOUNCE", "title":"版本公告", "date":"12/16", "link":link},
            {"type":"POST_TYPE_ACTIVITY", "title":"活动说明", "date":"12/14", "link":link},
            {"type":"POST_TYPE_INFO", "title":"预告", "date":"12/13", "link":link},
            {"title":"不可打开", "link":"file:///c:/test"}
        ],
        "banners":[{"image":{"url":IMAGE,"link":link}}],
        "social_media_list":[{"icon":{"url":IMAGE,"link":""},"links":[{"link":link}]}]
    });
    let basic = json!({"game_info_list":[
        {"game":{"id":game_id(LauncherGame::Genshin)},"backgrounds":[{"background":{"url":IMAGE}}]},
        {"game":{"id":id},"backgrounds":[
            {"background":{"url":IMAGE}, "video":{"url":""}},
            {"background":{"url":format!("{IMAGE}?poster")},"video":{"url":VIDEO},
             "theme":{"url":format!("{IMAGE}?overlay")},"icon":{"url":IMAGE,"link":link}}
        ]}
    ]});
    let games = json!({"games":[
        {"id":game_id(LauncherGame::Zenless),"display":{"icon":{"url":IMAGE}}},
        {"id":id,"display":{"icon":{"url":format!("{IMAGE}?icon")},
         "background":{"url":format!("{IMAGE}?cover")},
         "logo":{"url":IMAGE},"top_left_logo":{"url":format!("{IMAGE}?logo")}}}
    ]});
    let responses = Responses(RefCell::new(
        vec![json!({"content": content}), basic, games].into_iter(),
    ));
    let launcher = catalog::launcher(&responses, game).unwrap();
    let path = |url: &str| media_path(Path::new("test"), url, false);
    let mut feed = Feed::default();
    feed.update(game, &launcher, path);
    assert_eq!(feed.backgrounds.len(), 3);
    let default = feed.background(None, true).unwrap();
    assert_eq!(
        Some(default.image.clone()),
        path(&format!("{IMAGE}?poster"))
    );
    assert_eq!(default.theme, path(&format!("{IMAGE}?overlay")));
    assert_eq!(default.video_url.as_deref(), Some(VIDEO));
    assert_eq!(default.highlight.as_ref().unwrap().url, link);
    let key = feed.backgrounds[2].key();
    assert_eq!(
        feed.background(Some(&key), true)
            .unwrap()
            .video_url
            .as_deref(),
        Some(VIDEO)
    );
    assert!(
        feed.background(Some(&key), false)
            .unwrap()
            .highlight
            .is_none()
    );
    feed.backgrounds.reverse();
    assert_eq!(feed.background(Some(&key), false).unwrap().key(), key);
    assert_eq!(
        feed.background(Some("expired"), true)
            .unwrap()
            .video_url
            .as_deref(),
        Some(VIDEO)
    );
    assert_eq!(
        feed.current_icon(Product::Hoyo(game)),
        path(&format!("{IMAGE}?icon"))
    );
    assert_eq!(feed.logo, path(&format!("{IMAGE}?logo")));
    assert_eq!(feed.icons.len(), 2);
    assert_eq!(
        feed.posts
            .iter()
            .map(|p| p.category.as_str())
            .collect::<Vec<_>>(),
        ["公告", "活动", "资讯"]
    );
    assert_eq!(feed.posts[0].date, "12/16");
    assert_eq!(feed.banners[0].title, "版本公告");
    assert_eq!(feed.banners[0].url, link);
    assert_eq!(feed.shortcuts.len(), 1);
    assert_eq!(feed.shortcuts[0].url, link);
}

#[test]
fn offline_cache_rejects_foreign_files_and_unsafe_links() -> Result<()> {
    let temp = Temp::new()?;
    let game = Product::Hoyo(LauncherGame::Genshin);
    let root = temp.0.join("official-feed");
    fs::create_dir(&root)?;
    let image = media_path(&root, IMAGE, false).unwrap();
    image::RgbaImage::new(2, 1).save(&image)?;
    let foreign = temp.0.join("external.png");
    fs::copy(&image, &foreign)?;
    let feed = Feed {
        backgrounds: vec![
            Background {
                image: image.clone(),
                theme: Some(foreign.clone()),
                video_url: Some(
                    "https://launcher-webstatic.mihoyo.com.evil.test/launcher-public/x.webm".into(),
                ),
                highlight: Some(Banner {
                    image: image.clone(),
                    url: "file:///unknown".into(),
                    ..Default::default()
                }),
            },
            Background {
                image: foreign.clone(),
                ..Default::default()
            },
        ],
        icons: vec![(game, image.clone())],
        logo: Some(foreign),
        banners: vec![Banner {
            image: image.clone(),
            url: "file:///c:/test".into(),
            ..Default::default()
        }],
        posts: vec![Post {
            title: "test".into(),
            url: "javascript:alert(1)".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    fs::write(manifest(&root, game), serde_json::to_vec(&feed)?)?;
    let read = cached(&temp.0, game).unwrap();
    assert_eq!(read.backgrounds.len(), 1);
    let bg = &read.backgrounds[0];
    assert_eq!(bg.image, image);
    assert!(bg.theme.is_none() && bg.highlight.is_none());
    assert_eq!(read.current_icon(game).as_ref(), Some(&image));
    assert!(read.logo.is_none() && bg.video_url.is_none());
    assert!(read.posts.is_empty() && read.banners[0].url.is_empty());
    assert!(cached(&temp.0, Product::Hoyo(LauncherGame::StarRail)).is_none());
    fs::write(image, b"bad image")?;
    let read = cached(&temp.0, game).unwrap();
    assert!(read.backgrounds.is_empty() && read.banners.is_empty() && read.icons.is_empty());
    Ok(())
}

#[test]
fn interrupted_download_preserves_previous_file() -> Result<()> {
    let temp = Temp::new()?;
    let path = temp.0.join("cached.webm");
    fs::write(&path, b"previous")?;
    let result = publish(&path, |file, _| {
        file.write_all(b"partial")?;
        anyhow::bail!("connection closed")
    });
    assert!(result.is_err());
    assert_eq!(fs::read(&path)?, b"previous");
    assert_eq!(fs::read_dir(&temp.0)?.count(), 1);
    publish(&path, |file, _| Ok(file.write_all(b"replacement")?))?;
    assert_eq!(fs::read(path)?, b"replacement");
    Ok(())
}

#[test]
fn cached_video_is_scoped_to_game_and_url() -> Result<()> {
    let temp = Temp::new()?;
    let game = Product::Hoyo(LauncherGame::Zenless);
    let root = temp.0.join("official-feed").join(game.key());
    fs::create_dir_all(&root)?;
    let path = media_path(&root, VIDEO, true).unwrap();
    fs::write(&path, b"<html>error</html>")?;
    assert!(cached_video(&temp.0, game, VIDEO).is_none());
    let mut data = [0u8; 128];
    data[..4].copy_from_slice(&[0x1a, 0x45, 0xdf, 0xa3]);
    fs::write(&path, data)?;
    assert_eq!(video(&temp.0, game, VIDEO)?, path);
    assert!(cached_video(&temp.0, Product::Hoyo(LauncherGame::StarRail), VIDEO).is_none());
    assert!(cached_video(&temp.0, game, &format!("{VIDEO}?new")).is_none());
    Ok(())
}

#[cfg(windows)]
#[test]
fn expired_and_untrusted_requests_stop_before_sending() -> Result<()> {
    let mut bytes = Vec::new();
    let expired = Client::new(Instant::now())?;
    let err = expired.get(IMAGE, IMAGE_LIMIT, &mut bytes).unwrap_err();
    assert!(err.to_string().contains("超时"));
    let client = Client::new(Instant::now() + Duration::from_secs(10))?;
    let err = ninix_hoyo_sdk::Transport::get(&client, IMAGE, &[("X-Test", "unused")]).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    let err = client
        .get("https://example.test/banner.jpg", IMAGE_LIMIT, &mut bytes)
        .unwrap_err();
    assert!(err.to_string().contains("未知资源域名"));
    assert!(bytes.is_empty());
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "需联网下载各款游戏的国服首页内容和图片"]
fn official_feeds() -> Result<()> {
    let temp = Temp::new()?;
    let client = Client::new(Instant::now() + Duration::from_secs(20))?;
    let mut bytes = Vec::new();
    let url = catalog::LauncherRequest::Games.url();
    let err = client.get(&url, 1, &mut bytes).unwrap_err();
    assert!(err.to_string().contains("过大") && bytes.len() <= 1);
    for game in LauncherGame::ALL.map(Product::Hoyo) {
        let feed = refresh(&temp.0, game)?;
        let bg = feed.background(None, true).unwrap();
        println!(
            "{} banners={} posts={} backgrounds={} video={:?}",
            game.title(),
            feed.banners.len(),
            feed.posts.len(),
            feed.backgrounds.len(),
            bg.video_url
        );
        assert!(feed.logo.is_some());
        if let Some(theme) = &bg.theme {
            let overlay = crate::art::Overlay::load(theme)?;
            assert!(overlay.bounds.iter().all(|x| (0.0..=1.0).contains(x)));
        }
        assert_eq!(
            feed.icons
                .iter()
                .filter(|(id, _)| matches!(id, Product::Hoyo(_)))
                .count(),
            LauncherGame::ALL.len()
        );
        if game != Product::Hoyo(LauncherGame::NexusAnima) {
            assert!(!feed.banners.is_empty() && !feed.posts.is_empty());
            assert!(!feed.shortcuts.is_empty());
            assert!(
                feed.posts
                    .iter()
                    .any(|p| p.category == "公告" && !p.date.is_empty())
            );
        }
        assert_eq!(feed.releases.len(), LauncherGame::ALL.len());
        for url in feed
            .backgrounds
            .iter()
            .filter_map(|b| b.video_url.as_deref())
        {
            assert!(cached_video(&temp.0, game, url).is_none());
        }
        let offline = cached(&temp.0, game).unwrap();
        assert_eq!(offline.posts.len(), feed.posts.len());
        assert_eq!(offline.banners.len(), feed.banners.len());
        assert_eq!(offline.backgrounds.len(), feed.backgrounds.len());
        assert_eq!(offline.background(None, true).unwrap().key(), bg.key());
    }
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "需联网下载《原神》官方背景视频"]
fn official_video() -> Result<()> {
    let temp = Temp::new()?;
    let game = Product::Hoyo(LauncherGame::Genshin);
    let feed = refresh(&temp.0, game)?;
    let url = feed
        .background(None, true)
        .unwrap()
        .video_url
        .as_deref()
        .unwrap();
    let path = video(&temp.0, game, url)?;
    println!(
        "{} video bytes={}",
        game.title(),
        fs::metadata(&path)?.len()
    );
    assert_eq!(cached_video(&temp.0, game, url), Some(path));
    Ok(())
}
