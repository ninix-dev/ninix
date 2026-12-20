# Ninix 开发指南

本文件适用于 Ninix 仓库。面向用户的操作说明见 [README.md](README.md) 和 [docs/usage.md](docs/usage.md)。界面文案、项目文档和提交说明使用简体中文。

## 项目边界

- 目标平台为 Windows x64，使用仓库指定的 Rust 工具链和 MSVC。应用层使用 Rust，允许 C/C++ 原生依赖。保持发行包无需 C# 或 .NET 运行时。
- `crates/app` 负责 GPUI 界面与桌面集成。网络请求、文件扫描、媒体解码等耗时工作放在后台，更新界面前核对当前游戏、账号或任务是否已切换。
- `crates/core` 负责抽卡与颂愿记录的解析、合并和统计。修改计算规则时，用样例覆盖不同游戏、UID 和卡池。
- `crates/storage` 负责 SQLite 读写、事务和备份校验。数据库结构在 `src/schema.sql`。变更表结构时一并检查版本识别、备份恢复和 `scripts/storage_fixture.py`。
- `crates/installer` 构建 `ninix-install.exe`。它和主程序通过标准输入输出交换逐行 JSON 消息。修改任务协议时同步检查 `crates/app/src/download.rs` 和 `crates/app/src/ui/downloads.rs`，保留暂停与续传行为。
- `../ninix-hoyo-sdk` 是独立 Git 仓库，主项目通过相对路径依赖它。SDK 负责服务接口和响应解析，桌面端负责网络传输、权限与缓存。涉及双方的改动分别检查和提交，先发布被依赖的 SDK 变更。

## 数据与界面

- 开发和手动测试使用独立的 `NINIX_DATA_DIR`。它指向包含 `data/`、`cache/`、`logs/` 的根目录。无需设置该变量的首次启动测试，在临时目录中运行程序副本。
- `config.ini` 记录存储位置。持久化业务数据写入 `data/ninix.db`，偏好写入 `data/settings.json`。数据库使用 WAL，在线备份走 `Database::backup`。增加持久化文件时检查 `crates/app/src/profile.rs` 的迁移逻辑。
- 凭据经 Windows DPAPI 保护，存放在 `data/credentials/`。测试使用模拟数据。日志、测试样例、截图和提交中不要包含真实 Cookie、授权链接、启动参数或用户数据库。
- 首页游戏竖栏在窗口右侧垂直居中，只列已添加的游戏。快捷入口在右上角竖排显示，实时便笺位于入口左侧。「＋」打开完整目录，预览游戏不创建安装记录。游戏数量较多时，滚动和翻页只改变可见范围，点击头像才切换游戏。
- 首页实时便笺与米游社工具箱共享当前角色的 5 分钟便笺缓存。摘要显示当前游戏的体力、预计回满时刻和最多两项其他指标，缺少体力字段时不要用任务进度代替。以采集时间加上恢复时长计算回满时刻，按本地日期显示到分钟。没有采集时间的快照只显示剩余时长。仅用缓存和查看备份时不查询在线便笺。
- 官方背景由 `feed.rs` 缓存、`media.rs` 选择和播放。按官方返回的分组关联海报、视频和版本图层，数量随版本变化。空库也优先播放视频，图片模式和仅用缓存模式都不发起新的视频下载。

## 构建与验证

从仓库根目录运行。默认编译并行度在 `.cargo/config.toml` 中设置。

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked
```

桌面回归使用 Release 可执行文件、Python 3.11+ 和 Pillow，Windows 缩放设为 100%。按改动选择测试，其他脚本及联网范围见 [开发和验证](README.md#开发和验证)。

| 变更 | 建议验证 |
| --- | --- |
| 首页与导航 | `python scripts/layout_test.py`，控件位置变化时更新 `scripts/window_test.py` 中的定位逻辑 |
| 官方背景 | `python scripts/media_test.py --preview-only`，联网检查空库播放、切换与离线重启 |
| 安装与续传 | `python scripts/home_download_test.py` 和 `python scripts/installer_test.py` |
| 存储 | `python scripts/storage_test.py --portable-only`，涉及迁移或恢复时运行完整脚本 |
| 账号或抽卡 | `python scripts/profile_test.py`、`python scripts/gacha_scope_test.py` 和 `python scripts/sync_test.py` |

## 打包与提交

- 构建完整工作区后用 `python scripts/package.py` 生成 Windows 包、配套源码包和 `SHA256SUMS.txt`。新增编译所需资源时检查打包清单，SDK 文件清单见 `scripts/workspace.py`。
- 保留许可与归属声明。检查压缩包和暂存区，排除本地配置、运行数据、缓存、构建产物和测试截图。便携目录可能已有用户数据，更新发行包时保留这些文件。
- 使用与仓库历史一致的提交格式，如 `feat(app): 支持切换官方背景`。修改用户操作、存储位置或运行依赖时同步更新使用说明。
