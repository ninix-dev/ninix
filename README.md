# Ninix 0.1.0

Ninix 是一款面向 Windows x64 的游戏启动器。你可以在同一个窗口下载和启动游戏、查看游玩时长、整理截图、分析抽卡记录和查看米游社战绩。主界面使用 Rust 和 GPUI，游戏安装组件与战绩窗口也使用 Rust 实现。

[使用指南](docs/usage.md) · [数据与备份](docs/usage.md#数据与备份) · [从源码构建](#从源码构建) · [开发和验证](#开发和验证)

## 快速开始

1. **启动 Ninix**。完整解压 Windows 包，双击 `Ninix.exe`，选择本地存储位置。请保留同目录下的 `ninix-install.exe`，它负责游戏下载和更新。使用便携模式时，可以把整个文件夹放在非系统盘。
2. **添加游戏**。点首页右侧的「＋」打开游戏目录。已有安装可点「定位游戏」、拖入游戏主程序，或到「Ninix → 游戏库」扫描目录。新安装可点「下载游戏」，确认区服、语音和安装目录后开始下载。
3. **切换与启动**。首页游戏竖栏在窗口右侧垂直居中，只显示已添加的游戏。点击头像切换，游戏较多时可滚动或翻页。右下角的「开始游戏」用于启动，旁边的齿轮可检查更新与预下载。下载期间可通过「＋」选回对应游戏，查看进度或暂停续传。

米游社和版本亮点等快捷入口在首页右上角竖排显示。登录米游社后，左边的实时便笺会显示当前角色的体力、预计回满时间，以及每日委托等任务和资源进度。点击卡片可查看任务、资源和派遣进度，或手动刷新。

首次打开时，即使还没安装游戏，也能预览官方背景。默认优先播放动态背景，加载中或播放失败时显示海报。在「Ninix → 游戏背景」点击缩略图即可切换。每款游戏可选的背景数量随官方发布内容变化，程序会记住选择，只按需下载选中的视频。

## 功能

| 功能 | 支持范围 |
| --- | --- |
| 游戏库与首页 | 添加本地游戏、启动计时、官方公告和轮播、动态或静态背景、八套深色主题 |
| 首页下载安装 | 原神、星穹铁道、绝区零、崩坏3、星布谷地支持分块安装、版本更新、预下载与断点续传。原神另支持热更新。崩坏：因缘精灵根据官方开放状态显示预约或下载入口 |
| 游戏设置 | 打开安装目录、按游戏设置背景、筛选并移除或恢复《原神》正式服过场动画 |
| 截图相册 | 按游戏和日期浏览、预览、批量另存为 JPG 或 PNG |
| 抽卡记录 | 多 UID、增量同步、UIGF 导入导出、分池统计、保底规划 |
| 战绩与流水 | 原神、星穹铁道、绝区零的国服角色、实时便笺、月报、挑战记录、官方战绩窗口、离线备份和账号自助查询 |

在「抽卡记录」中选择「从游戏更新 → 允许并更新」，然后在游戏中打开本人的祈愿、跃迁或调频历史。千星奇域颂愿使用独立入口。战绩与月报可从左侧「米游社」登录后查看。详见[账号连接与授权范围](docs/usage.md#连接自己的账号)，也可先用[独立演示账号](docs/usage.md#独立体验演示账号)体验。

## 数据与隐私

- 首次启动默认选中程序目录。也可选择 `%LOCALAPPDATA%\Ninix` 或其他磁盘的目录。程序目录不可写时默认选中系统应用数据目录。环境变量 `NINIX_DATA_DIR` 可指定独立根目录。
- 游戏库、游玩历史、抽卡、颂愿和下载任务保存在 SQLite 数据库 `data/ninix.db`。主题和背景偏好保存在 `data/settings.json`，官方媒体缓存在 `cache/official-feed/`。开发版业务 JSON 不会自动导入或删除。
- 在「设置 → 本地数据」备份或恢复数据库、迁移目录和管理缓存。数据库备份不包含设置、凭据、截图或游戏文件。便携模式下移动整个程序时，请退出 Ninix 并保留 `config.ini` 和 `data/`。
- 游戏库、UID、抽卡记录和本地路径以明文保存。登录会话和普通抽卡临时授权由 Windows DPAPI 按用户加密。请勿公开数据目录、授权链接或进程参数。
- 在「设置 → 官方内容」切换为「仅用缓存」可停止新查询。已发出的请求和独立网页可能继续联网。可在离线状态下导入[虚构抽卡记录](samples/demo.json)、[颂愿记录](samples/beyond.json)和[战绩示例](samples/battle.json)。

## 从源码构建

在 Windows x64 上安装 Rustup、Visual Studio Build Tools 的 C++ 桌面开发组件和 Windows SDK。项目使用 Rust 1.100.1 和 MSVC 工具链。网页登录和战绩窗口依赖 Microsoft Edge WebView2，视频播放使用 Windows Media Foundation。Python 3.11+ 用于打包和桌面回归测试。

将 [ninix-hoyo-sdk](https://github.com/ninix-dev/ninix-hoyo-sdk) 和 Ninix 检出到同一父目录。已有本地副本时，请同时更新两个仓库。使用完整源码包时，解压后进入其中的 `ninix` 目录即可执行构建命令。

```powershell
git clone https://github.com/ninix-dev/ninix-hoyo-sdk.git
git clone https://github.com/ninix-dev/ninix.git
Set-Location ninix
cargo build --release --workspace --locked
.\target\release\ninix.exe
```

`crates/app` 管理 GPUI 界面、WinHTTP、用户授权和目录选择。`crates/core` 负责抽卡与颂愿的解析、合并和统计。`crates/storage` 通过 `rusqlite` 内置的 SQLite 管理数据库和备份，无需单独安装 SQLite。战绩窗口由 `crates/app/src/login` 中的 Rust 代码通过 Win32 和 WebView2 实现。更新主程序时请一并替换同版本的 `ninix-install.exe`。

`crates/installer` 是按需启动的 Rust 安装进程，负责官方清单查询、分块下载、补丁合并、校验、预下载和原神热更新。构建时由 Cargo 编译 Zstandard，发行包无需 .NET 运行时。单独构建安装组件可用 `cargo build --release --locked -p ninix-install`。Cargo 通过 `../ninix-hoyo-sdk` 引入 SDK 并启用 `uigf` 特性。编译后的程序无需单独安装 SDK。

## 开发和验证

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

默认测试使用本地样例，依赖在线服务或本地视频的用例单独标为忽略。桌面回归需 Python 3.11 或更新版本、Pillow、100% 的系统缩放及可容纳 1280 × 720 内容区的桌面。先构建 Release，再从仓库根目录运行相应脚本。

| 目的 | 命令或脚本 |
| --- | --- |
| 模拟登录、历史页倒计时、增量同步、换号、续期和取消 | `python scripts/sync_test.py`，会在 `target` 中编译独立副本，用模拟响应替换在线请求 |
| 数据目录与备份 | `python scripts/storage_test.py --portable-only` 检查首次启动、重启、重复导入和备份。去掉参数可测试恢复和迁移，使用第三方文件选择器时可加 `--mock-dialogs` 模拟路径选择 |
| 首页下载 | `python scripts/home_download_test.py` 在临时副本中使用模拟安装组件，检查首页安装、跨游戏切换、暂停续传和完成入库 |
| 安装组件 | `python scripts/installer_test.py` 检查目录和渠道保护，追加 `--online` 检查五款游戏的国服和海外服清单、已安装版本及预约状态，追加 `--transfer` 在临时目录校验真实分块，暂停后重新打开并续传 |
| 正式清单与热更新 | `cargo test -p ninix-install --locked -- --ignored --test-threads=1` 联网解析五款国服游戏的清单和可用补丁，查询原神资源版本，不写入游戏目录 |
| 过往游戏资源 | `python scripts/resources_test.py`，离线操作临时目录内的模拟动画。单独执行 `cargo test -p ninix cutscenes::tests::restore_in_disposable_install -- --ignored` 可联网验证 7.3.0 版动画恢复，需服务器仍提供此版本 |
| 启动与计时 | `python scripts/launch_test.py`，使用临时编译的测试进程。加 `--pulls 50000` 可测量大记录库下点击启动后 600 毫秒内的最大窗口消息延迟 |
| 账号与记录隔离 | `scripts/profile_test.py`、`scripts/gacha_scope_test.py` |
| 战绩窗口 | `cargo test --locked -p ninix -- --ignored login::tests::empty_webview login::records::tests::inprivate_records login::bridge::tests::login_click --test-threads=1`，联网检查三款游戏访客页是否显示登录或绑定提示，并用独立的本地会话检查登录、角色信息和授权范围 |
| 战绩设备注册 | 运行 `cargo test --locked -p ninix -- --ignored login::device::tests::profile_registers_with_official_service`，用临时配置向米游社注册，不读取本机账号 |
| 战绩窗口离线回归 | `cargo test --locked -p ninix -- --ignored login::window:: login::records:: login::bridge:: --test-threads=1`，验证预热、分享整页截图、网页回调和账号隔离 |
| 首页、各页面、主题和动效 | `scripts/window_test.py`、`scripts/layout_test.py`、`scripts/pages_test.py`、`scripts/theme_test.py`、`scripts/motion_test.py` |
| 官方背景 | `python scripts/media_test.py --preview-only` 联网检查空库首次播放、背景切换和离线重启。去掉参数可继续验证多游戏切换、视频播放和缓存复用 |
| 视频连续性 | `python scripts/continuity_test.py` 使用 FFmpeg 生成测试视频 |
| 离线性能对比 | `python scripts/perf_test.py --feed target/media-qa-xxxx/cache/official-feed`，传入上一步媒体测试生成的缓存。可用 `--exe` 切换版本，`--repeat` 指定轮数，`--max-private-mib` 设置本机视频首页的私有工作集上限 |

性能脚本在独立目录复制媒体缓存，只测 Ninix 主进程。默认比较三轮静态首页、视频首页、相册和最小化状态，分别输出私有工作集、私有提交量、占用的 CPU 核心数，以及窗口处理空消息的第 95 百分位延迟。空消息耗时不含渲染和屏幕刷新。跨版本比较时请保持视频、屏幕缩放、显卡设置一致。

图像和图标已随源码提供。仅在需要重建时安装 Pillow、NumPy 并运行 `scripts/gen_art.py` 和 `scripts/gen_icon.py`。

执行 `python scripts/package.py` 会在 `dist` 生成 Windows x64 包、包含两个项目的对应源码包和 SHA-256 校验清单。分发程序时请一并提供对应源码和许可声明。

## 许可与归属

本项目使用 **GNU GPL 第 3 版（GPL-3.0-only）**，详见 [LICENSE](LICENSE) 和 [NOTICE](NOTICE)。内置图标中来自 Lucide 与 Feather 的部分保留[原许可](https://github.com/ninix-dev/ninix/blob/main/crates/app/assets/icons/LICENSE-LUCIDE)。第三方依赖及其许可随发行包提供。

Ninix 是独立项目，与米哈游、HoYoverse 和 Starward 无隶属关系。游戏名称、标志、美术、视频和资讯归各自权利人所有。官方媒体按需获取，不包含在源码中。
