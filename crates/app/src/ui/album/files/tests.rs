use super::*;
use ninix_hoyo_sdk::catalog::LauncherGame;
use std::{
    env,
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

struct Temp(PathBuf);

impl Temp {
    fn new() -> Result<Self> {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let path = env::temp_dir().join(format!(
            "ninix-album-{}-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn kuro_album_uses_local_client_folder_for_both_entry_points() -> Result<()> {
    let Temp(ref dir) = Temp::new()?;
    let root = dir.join("Wuthering Waves Game");
    let folder = root.join("Client/Saved/ScreenShot");
    fs::create_dir_all(&folder)?;
    let picture = folder.join("合影.png");
    File::create_new(&picture)?;
    for exe in [
        root.join("Wuthering Waves.exe"),
        root.join("Client/Binaries/Win64/Client-Win64-Shipping.exe"),
    ] {
        let game = Product::from_exe(&exe);
        let album = scan(dir, &exe, game);
        assert_eq!(album.shots.len(), 1);
        assert_eq!(album.shots[0].path, picture);
        assert!(album.folders[0].builtin);
        assert!(update_folder(dir, &exe, game, &folder, true).is_err());
        assert!(protected_folders(dir, &exe)?.contains(&folder_key(&folder)));
    }
    Ok(())
}

#[test]
fn follows_the_selected_installation_and_preserves_both_same_named_shots() -> Result<()> {
    let Temp(ref dir) = Temp::new()?;
    for (exe, game, relative) in [
        ("YuanShen.exe", LauncherGame::Genshin, "ScreenShot"),
        ("GenshinImpact.exe", LauncherGame::Genshin, "ScreenShot"),
        (
            "StarRail.exe",
            LauncherGame::StarRail,
            "StarRail_Data/ScreenShots",
        ),
        ("ZenlessZoneZero.exe", LauncherGame::Zenless, "ScreenShot"),
        ("BH3.exe", LauncherGame::Honkai3, "ScreenShot"),
        ("PetitPlanet.exe", LauncherGame::PetitPlanet, "PhotoAlbum"),
        (
            "NexusAnima.exe",
            LauncherGame::NexusAnima,
            "NexusAnima_Data/Screenshots",
        ),
    ] {
        let root = dir.join(format!("{exe}-install"));
        let folder = root.join(relative);
        fs::create_dir_all(&folder)?;
        let exe = root.join(exe);
        File::create_new(&exe)?;
        let first = folder.join("20240301093000.JPG");
        File::create_new(&first)?;
        assert_eq!(
            scan(dir, &exe, Some(Product::Hoyo(game))).shots[0].path,
            first
        );
        assert!(scan(dir, &exe, None).shots.is_empty());
        assert!(update_folder(dir, &exe, Some(Product::Hoyo(game)), &folder, true).is_err());
    }
    let a = dir.join("YuanShen.exe-install/YuanShen.exe");
    let b = dir.join("GenshinImpact.exe-install/GenshinImpact.exe");
    let extra = dir.join("自定义 文件夹");
    fs::create_dir(&extra)?;
    for name in [
        "20240301093000.JPG",
        "20240229235959.pNg",
        "20240301173000.webp",
        "ignored.txt",
    ] {
        File::create_new(extra.join(name))?;
    }
    fs::create_dir(extra.join("ignored.png"))?;
    let game = Some(Product::Hoyo(LauncherGame::Genshin));
    update_folder(dir, &a, game, &extra, true)?;
    assert!(update_folder(dir, &a, game, &extra.join("."), true).is_err());
    let album = scan(dir, &a, game);
    assert_eq!(album.days, [0..3, 3..4]);
    assert_eq!(album.shots[0].path, extra.join("20240301173000.webp"));
    assert_eq!(scan(dir, &b, game).shots.len(), 1);
    update_folder(dir, &a, game, &extra, false)?;
    assert_eq!(scan(dir, &a, game).shots.len(), 1);
    assert!(extra.join("20240301093000.JPG").is_file());
    Ok(())
}

#[test]
fn parses_capture_time_before_falling_back_to_file_metadata() {
    let stamp = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
    assert_eq!(
        filename_time("StarRail_Image_1700000000"),
        Some(stamp.with_timezone(&Local).naive_local())
    );
    assert_eq!(
        filename_time("20240229123059").unwrap().to_string(),
        "2024-02-29 12:30:59"
    );
    assert_eq!(
        filename_time("截图_20240229_12305925").unwrap().to_string(),
        "2024-02-29 12:30:59.250"
    );
    assert_eq!(filename_time("20230229123059"), None);
    assert_eq!(filename_time("StarRail_Image_bad"), None);
    assert_eq!(filename_time("StarRail_Image_8210266876799"), None);
}

#[test]
fn corrupt_config_is_preserved_and_builtin_folder_still_works() -> Result<()> {
    let Temp(ref dir) = Temp::new()?;
    let exe = dir.join("StarRail.exe");
    let game = Some(Product::Hoyo(LauncherGame::StarRail));
    let folder = default_folder(&exe, game).unwrap();
    assert!(!scan(dir, &exe, game).folders[0].available);
    assert!(!folder.exists());
    fs::create_dir_all(&folder)?;
    File::create_new(folder.join("photo.jpeg"))?;
    fs::write(dir.join(CONFIG), b"{broken")?;
    let index = scan(dir, &exe, game);
    assert!(index.warning.is_some());
    assert_eq!(index.shots.len(), 1);
    assert!(update_folder(dir, &exe, game, dir, true).is_err());
    assert_eq!(fs::read(dir.join(CONFIG))?, b"{broken");
    Ok(())
}

#[test]
fn conversion_keeps_originals_and_preexisting_outputs_intact() -> Result<()> {
    let Temp(ref dir) = Temp::new()?;
    let photo = dir.join("原图.png");
    DynamicImage::new_rgba8(48, 27).save(&photo)?;
    let original = fs::read(&photo)?;
    let out = Format::Jpg.new_folder(dir)?;
    assert_ne!(out, Format::Jpg.new_folder(dir)?);
    let reserved = out.join("原图.jpg");
    fs::write(&reserved, b"keep")?;
    let jpeg = Format::Jpg.convert(&photo, &out)?;
    assert_ne!(jpeg, Format::Jpg.convert(&photo, &out)?);
    assert_eq!(fs::read(&reserved)?, b"keep");
    assert_eq!(
        image::guess_format(&fs::read(&jpeg)?)?,
        image::ImageFormat::Jpeg
    );
    let png = Format::Png.convert(&jpeg, &out)?;
    assert_eq!(
        image::guess_format(&fs::read(&png)?)?,
        image::ImageFormat::Png
    );
    assert_eq!(image::image_dimensions(png)?, (48, 27));
    assert!(Format::Png.convert(&reserved, &out).is_err());
    assert_eq!(fs::read(photo)?, original);
    Ok(())
}

#[test]
fn bounds_thumbnails_and_rejects_oversized_images_before_export() -> Result<()> {
    let Temp(ref dir) = Temp::new()?;
    let regular = dir.join("view.png");
    DynamicImage::new_rgb8(640, 360).save(&regular)?;
    let photo = super::super::photo(&regular, 412, 232)?;
    assert_eq!(photo.dimensions, (640, 360));
    let size = photo.image.size(0);
    assert!(size.width.0 <= 412 && size.height.0 <= 232);
    let wide = dir.join("wide.png");
    DynamicImage::new_rgb8(12_001, 1).save(&wide)?;
    let output = Format::Png.new_folder(dir)?;
    assert!(Format::Png.convert(&wide, &output).is_err());
    assert!(fs::read_dir(output)?.next().is_none());
    assert!(wide.exists());
    Ok(())
}
