fn main() {
    println!("cargo:rerun-if-changed=../ninix.rc");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // 让资源管理器显示的数字版本和文本版本始终与 Cargo 一致。
        let mut version = vec![
            concat!("NINIX_MAJOR=", env!("CARGO_PKG_VERSION_MAJOR")),
            concat!("NINIX_MINOR=", env!("CARGO_PKG_VERSION_MINOR")),
            concat!("NINIX_PATCH=", env!("CARGO_PKG_VERSION_PATCH")),
            concat!("NINIX_VERSION=\"", env!("CARGO_PKG_VERSION"), "\""),
        ];
        if env!("CARGO_PKG_NAME") == "ninix" {
            println!("cargo:rerun-if-changed=assets/ninix.ico");
            version.push("NINIX_LAUNCHER=1");
        }
        embed_resource::compile("../ninix.rc", version.as_slice())
            .manifest_required()
            .expect("需要 Windows 资源编译器");
    }
}
