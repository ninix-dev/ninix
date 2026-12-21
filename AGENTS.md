# Ninix 仓库的 AI 协作指令

适用范围为本仓库。用简体中文写界面文案、注释、项目文档和提交说明。优先沿用已有类型、目录和测试夹具。用户操作查 [README](README.md) 与[使用指南](docs/usage.md)，代码地图和联网测试查[开发手册](docs/development.md)。

## 接到任务后

1. 在仓库根目录执行 `git status --short`，查看目标文件和相关测试。保留已有改动，不覆盖工作区里的本地配置或数据。
2. 先按下表选层。沿调用链检查调用方、测试和脚本中的路径引用。修复解析或计算错误时，用虚构数据复现，再补回归测试。
3. 涉及 SDK 时，另查 `git -C ../ninix-hoyo-sdk status --short`。两个目录是独立 Git 仓库，主项目用相对路径依赖 SDK。先改并验证 SDK，再验证主项目。需要提交或发布时分仓库操作，先处理 SDK。
4. 按改动选择验证。交付时说明行为变化、涉及的仓库、实际运行结果和未覆盖的条件。

## 改动放在哪里

| 任务 | 先读这些文件 | 保持的边界 |
| --- | --- | --- |
| 页面、导航、组件 | `crates/app/src/ui.rs`、`ui/layout.rs`、`ui/components.rs`，再读对应页面 | 通用控件放在 `ui/components`，只接收数据和动作。文件扫描、网络、解码放后台，回写前校验账号、游戏、角色或任务是否仍匹配 |
| 主程序入口 | `crates/app/src/main.rs`、`actions.rs`、`files.rs`、`play.rs` | 分别处理生命周期、动作分派、文件导入、启动计时。移动代码后检查 `scripts/sync_test.py` 等测试副本的文本替换位置 |
| 战绩、便笺、月报 | `../ninix-hoyo-sdk/src/records`、`crates/records/src`、`crates/app/src/ui/battle` | SDK 解析服务字段，`ninix-records` 生成报告并校验备份，桌面端负责传输、权限、缓存和显示。保持在线和备份使用同一套角色校验 |
| 抽卡、颂愿、保底 | `crates/core/src`、`crates/app/src/ui/wish` | 用不同游戏、UID、卡池的样例覆盖解析、去重、合并和统计。混合文件在同一事务中导入 |
| 首次启动 | `ui/welcome.rs`、`ui/welcome/view.rs`、`profile.rs` | 仅未配置时显示。依次推荐用户目录（`%LOCALAPPDATA%\Ninix`）、文档下的 `Ninix`、程序目录、自定义。确认后才加载游戏库并保存位置，缺少可选组件仍可进入。便携测试须先确认已选中临时程序目录。用 `python scripts/storage_test.py --portable-only` 验证 |
| 数据、备份、迁移 | `crates/storage/src/schema.sql`、`crates/app/src/profile.rs` | 改表时检查版本识别、恢复校验和 `scripts/storage_fixture.py`。新增持久化文件时同步迁移逻辑 |
| 安装和下载 | `crates/installer/src/main.rs`、`crates/app/src/download.rs`、`crates/app/src/ui/downloads.rs` | 两端用标准输入输出逐行交换 JSON。同步更新协议，保留暂停、退出续传、校验和完成入库。首页预下载在 `ui/downloads/preload.rs`，后台检查按安装目录隔离，不写任务。预估与下载共用去重后的清单。多任务在 `ui/downloads/tasks.rs`，回调按任务 ID 路由，进度与移除按安装目录隔离 |
| 官方背景 | `crates/app/src/feed.rs`、`media.rs`、`video.rs` | 海报、视频、版本图层按官方分组关联，不假定组数。空库也优先视频。图片模式和仅用缓存模式不下载新视频 |

## 不能破坏的行为

- 面向 Windows x64，使用 `rust-toolchain.toml`、MSVC 和 Rust。允许 C/C++ 原生依赖，发行包无需 C# 或 .NET 运行时。
- 首次空库主页只展示本机安装候选，确认前不写入游戏库。跳过后取消后台查找。候选按主程序路径去重，保留同名游戏的多份安装。
- 首页右侧游戏栏垂直居中，只列已添加游戏。「＋」打开完整目录。预览不写安装记录，滚动和翻页不切换游戏。快捷入口在右上角竖排，便笺在入口左侧。
- 首页、米游社工具箱和竖版战绩共用当前角色的快照。便笺缓存 5 分钟，其他查询 15 分钟。离线或查看备份时不请求在线便笺。
- 摘要显示体力、预计回满时刻和最多两项其他指标。体力缺失时不拿任务进度补位。采集时刻加恢复时长，按本地日期显示到分钟。无采集时间时只显示剩余时长。
- 星铁周常读取 `period_score` 与 `period_max_score`，差分宇宙和货币战争共用同一条进度。不要把额外拟合值当作上限，也不要累加两个玩法的积分。

## 隔离测试数据

- 手工运行前设置 `$env:NINIX_DATA_DIR = Join-Path $PWD 'target\dev-profile'`。它指向包含 `data/`、`cache/`、`logs/` 的根目录。首次启动测试在临时目录使用程序副本，并在该进程中取消覆盖。仓库的桌面脚本自建临时目录。
- `config.ini` 记录存储位置，`data/ninix.db` 保存业务数据，`data/settings.json` 保存偏好。SQLite 使用 WAL，在线备份调用 `Database::backup`。
- 凭据经 Windows DPAPI 保护，位于 `data/credentials/`。仅使用模拟账号和虚构数据。不要把真实 Cookie、授权链接、启动参数、用户数据库带入日志、截图、测试或提交。

## 选择验证

从根目录执行，沿用 `.cargo/config.toml` 的编译并行度。按最小受影响范围选验证，表中各行按需选择。

- 只改文档时检查链接、路径、命令和 `git diff --check`。
- 单个模块先执行 `cargo fmt --all --check`，再运行相关测试或对应包的 Clippy。例如只改游戏栏逻辑时用 `cargo test --locked -p ninix ui::switcher::tests`。改界面时，构建一次 `cargo build --release --locked -p ninix`，复用产物运行直接相关的脚本。
- 跨 crate 改动或准备发行时，按[完整工作区验证](docs/development.md#本地验证)检查。默认跳过联网及忽略用例。修改同步流程或相关源码替换位置时再运行会重新编译副本的 `sync_test.py`。

桌面脚本使用 Release 产物、Python 3.11+、Pillow 和 100% Windows 缩放。一次只运行一个窗口脚本，优先选离线场景，详见[验证清单](docs/development.md#桌面回归)。

| 改了什么 | 重点验证 |
| --- | --- |
| 战绩或便笺 | 纯解析用 `cargo test -p ninix-records --locked`。首页用 `python scripts/layout_test.py`，战绩页面用 `python scripts/pages_test.py` |
| SDK 战绩接口 | 在 SDK 目录执行 `cargo test --locked`。功能开关或主程序依赖的接口有变化时再测 `cargo test --locked --no-default-features --features uigf` |
| 首页、导航、主题 | 布局用 `python scripts/layout_test.py`，动效用 `python scripts/motion_test.py`，主题配色用 `python scripts/theme_test.py`。控件位置变更同步检查 `scripts/window_test.py` |
| 官方背景 | 涉及视频播放连续性用 `python scripts/continuity_test.py`。涉及在线缓存用 `python scripts/media_test.py --preview-only` |
| 安装与续传 | 首页用 `python scripts/home_download_test.py`，安装器用 `python scripts/installer_test.py` |
| 存储 | `python scripts/storage_test.py --portable-only`，涉及迁移或恢复时运行完整脚本 |
| 账号或抽卡 | 账号用 `python scripts/profile_test.py`，抽卡隔离用 `python scripts/gacha_scope_test.py`，同步用 `python scripts/sync_test.py` |

## 交付检查

- 修改用户操作、存储位置或依赖时更新使用指南。调整模块及脚本时更新开发手册。运行 `git diff --check` 和 `git status --short`，确认新增文件也在交付范围内。
- 需要打包时先构建完整工作区，再运行 `python scripts/package.py`。检查 Windows 包、配套源码包和 `SHA256SUMS.txt`。新增资源核对 `scripts/package.py` 和 `scripts/workspace.py`。
- 保留许可和归属声明，更新便携目录时保留用户数据。检查压缩包和暂存区，排除本地配置、数据、缓存、构建目录和测试截图。提交按仓库历史使用 `feat(app): 支持切换官方背景` 一类的格式。
