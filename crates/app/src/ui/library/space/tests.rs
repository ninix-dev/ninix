use super::*;
use std::fs;

fn item(path: impl Into<PathBuf>, bytes: Option<u64>) -> Entry {
    Entry {
        exe: path.into(),
        name: "崩坏：星穹铁道".into(),
        usage: bytes.map(|game| Usage {
            game,
            ..Usage::default()
        }),
        cache: None,
        note: None,
        pending: false,
    }
}

fn overview(entries: Vec<Entry>) -> Space {
    Space {
        entries,
        filter: None,
        drives: vec![],
        progress: None,
        cancel: Arc::new(AtomicBool::new(false)),
        batch: None,
    }
}

#[test]
fn filters_by_drive_sorts_by_size_and_counts_missing_separately() {
    let mut s = overview(vec![
        item(r"d:\甲\StarRail.exe", Some(18)),
        item(r"E:\离线\StarRail.exe", None),
        item(r"D:\乙\StarRail.exe", Some(500)),
        item(r"C:\丙\StarRail.exe", Some(123)),
    ]);
    s.sort();
    let all = s.summary(None);
    assert_eq!((all.bytes, all.scanned, all.count), (641, 3, 4));
    assert_eq!(s.summary(Some('E')).count, 1);
    assert_eq!(s.summary(Some('E')).scanned, 0);
    assert_eq!(s.summary(Some('D')).bytes, 518);
    assert_eq!(s.summary(Some('F')).count, 0);
    let roots: Vec<_> = s.visible(Some('D')).map(|(_, e)| e.root()).collect();
    assert_eq!(roots, [Path::new(r"D:\乙"), Path::new(r"d:\甲")]);
    assert!(s.entries.last().unwrap().usage.is_none());
    let cancel = s.cancel.clone();
    drop(s);
    assert!(cancel.load(Ordering::Relaxed));
}

#[test]
fn same_title_different_installs_have_independent_plans_and_guards() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let profile = tmp.path().join("data");
    fs::create_dir(&profile)?;
    let mut targets = vec![];
    for folder in ["甲", "乙", "有任务", "预下载"] {
        let root = tmp.path().join(folder);
        fs::create_dir_all(root.join("StarRail_Data/StreamingAssets/Audio/Chinese"))?;
        fs::create_dir_all(root.join("StarRail_Data/ScreenShots"))?;
        fs::create_dir(root.join("chunk"))?;
        fs::write(
            root.join("StarRail_Data/StreamingAssets/Audio/Chinese/a.pck"),
            b"audio",
        )?;
        fs::write(root.join("StarRail_Data/ScreenShots/test.png"), b"image")?;
        let exe = root.join("StarRail.exe");
        fs::write(&exe, b"game")?;
        let pre = if folder == "预下载" {
            "predownload=1.0.0,1.1.0,Chinese\n"
        } else {
            ""
        };
        fs::write(
            root.join("config.ini"),
            format!("game_biz=hkrpg_cn\ngame_version=1.0.0\n{pre}"),
        )?;
        fs::write(
            root.join("chunk/0123456789abcdef0123456789abcdef"),
            b"\x28\xb5\x2f\xfdchunk",
        )?;
        targets.push(Target {
            exe,
            profile: profile.clone(),
            others: vec![],
        });
    }
    let mut s = overview(vec![]);
    for (i, t) in targets.iter().enumerate() {
        let mut e = item(&t.exe, None);
        if i == 2 {
            e.note = Some("下载已暂停".into());
        }
        e.scan(t, &s.cancel)?;
        let u = e.usage.unwrap();
        assert_eq!((u.voice, u.cache), (5, 9));
        s.entries.push(e);
    }
    let sum = s.summary(None);
    assert_eq!((sum.cleanup.count, sum.cleanup.bytes), (2, 18));
    assert_eq!(s.eligible(None), [(0, true), (1, true)]);
    assert_eq!(s.eligible(Some(1)), [(1, true)]);
    assert!(s.eligible(Some(2)).is_empty());
    assert!(s.entries[3].cache.as_ref().unwrap().protected_preload);
    assert_eq!(s.entries[1].total([true, false, true]).count, 0);
    s.filter = Some(if s.entries[0].drive() == Some('D') {
        'C'
    } else {
        'D'
    });
    assert!(s.eligible(None).is_empty());
    let cache = |i: usize| {
        targets[i]
            .exe
            .with_file_name("chunk/0123456789abcdef0123456789abcdef")
    };
    fs::write(cache(0), b"changed")?;
    for (i, t) in targets.iter().take(2).enumerate() {
        let albums = album::protected_folders(&t.profile, &t.exe)?;
        let result = t.clean_cache(s.entries[i].cache.as_ref().unwrap(), [true; 3], &albums);
        assert_eq!(result.is_ok(), i == 1);
    }
    assert!(cache(0).exists() && !cache(1).exists() && cache(2).exists() && cache(3).exists());
    Ok(())
}
