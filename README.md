# Ninix 0.1.0

Ninix 是一款基于 Rust 和 GPUI 的 Windows x64 游戏启动器。可以在同一个窗口启动游戏、查看游玩时长、整理截图和分析抽卡记录。米哈游游戏的公开目录、首页资讯和部分账号功能由 [ninix-hoyo-sdk](https://github.com/ninix-dev/ninix-hoyo-sdk) 提供。

## 快速开始

左侧图标可直接点击，鼠标悬停时展开显示名称。账号头像和设置位于导航下方的独立区块。

1. 完整解压 Windows 包，保留同目录下的 `records` 和 `installer` 文件夹，运行 `Ninix.exe`。在首页右下角点游戏头像。未安装的游戏点「下载游戏」，确认区服、语音和目录后点「下载安装」。首页可查看进度、暂停和继续。已有游戏可点「定位游戏」或拖入主程序，也可在左上角「Ninix → 游戏库」扫描安装目录。
2. 已添加的游戏直接点「开始游戏」，不会再显示重复下载入口。点右侧齿轮可检查更新和预下载。头像栏支持滚动、翻页和网格列表，下载中也能随时切换游戏。左下角的公告面板可以单独收起。
3. 打开左侧的「抽卡记录」，选择「从游戏更新 → 允许并更新」，在游戏内打开本人的祈愿、跃迁或调频历史。程序会等待最多 60 秒，识别到对应页面后自动同步。千星奇域颂愿使用独立入口。
4. 点左侧的「米游社」进入工具箱，选择「登录 → 网页登录」或「输入 Cookie」。登录一次即可读取三款游戏的国服角色。点角色名称切换角色，点「战绩」打开米游社官方窗口。月报和挑战在主窗口查看，首页右上角可打开实时便笺。

详细操作、网络请求范围、账号权限、数据备份与[独立演示账号](docs/usage.md#独立体验演示账号)见[使用指南](docs/usage.md)。

| 功能 | 支持范围 |
| --- | --- |
| 游戏库与首页 | 添加本地游戏、启动计时、官方公告和轮播、动态或静态背景、八套深色主题 |
| 首页下载安装 | 原神、星穹铁道、绝区零、崩坏3、星布谷地支持分块安装、版本更新、预下载与断点续传。原神另支持热更新。崩坏：因缘精灵根据官方开放状态显示预约或下载入口 |
| 游戏设置 | 打开安装目录、按游戏设置背景、筛选并移除或恢复《原神》正式服过场动画 |
| 截图相册 | 按游戏和日期浏览、预览、批量另存为 JPG 或 PNG |
| 抽卡记录 | 多 UID、增量同步、UIGF 导入导出、分池统计、保底规划 |
| 战绩与流水 | 原神、星穹铁道、绝区零的国服角色、实时便笺、月报、挑战记录、官方战绩窗口、离线备份和账号自助查询 |

## 数据与隐私

- 默认数据目录为 `%LOCALAPPDATA%\Ninix`，可用 `NINIX_DATA_DIR` 指定独立目录。在「设置 → 本地数据」查看实际位置。
- 游戏库、UID、抽卡记录和本地路径以明文保存。登录会话和普通抽卡临时授权由 Windows DPAPI 按用户加密。请勿公开数据目录、授权链接或进程参数。
- 在「设置 → 官方内容」切换为「仅用缓存」可停止新查询。已发出的请求和独立网页可能继续联网。可在离线状态下导入[虚构抽卡记录](samples/demo.json)、[颂愿记录](samples/beyond.json)和[战绩示例](samples/battle.json)。

## 从源码构建

需要 Windows x64、Rustup、Visual Studio Build Tools 的 C++ 桌面开发组件、Windows SDK、Python 3.11+、.NET 10 SDK（战绩）及 .NET 11 SDK（安装引擎）。项目指定 Rust 1.100.1 和 MSVC 工具链。网页登录依赖 Microsoft Edge WebView2，视频播放使用 Windows Media Foundation。

在同一父目录检出两个仓库。若使用完整源码包，解压后进入其中的 `ninix` 目录即可执行构建命令。

```powershell
git clone https://github.com/ninix-dev/ninix-hoyo-sdk.git
git clone https://github.com/ninix-dev/ninix.git
Set-Location ninix
dotnet publish records/Ninix.Records.csproj --artifacts-path target/records-winui -c Release -o target/release/records
python scripts/build_installer.py
cargo build --release --locked -p ninix
.\target\release\ninix.exe
```

`crates/app` 管理 GPUI 界面、WinHTTP、用户授权与本机存储。`crates/core` 负责抽卡记录解析、合并和统计。`records` 使用 Starward 0.19.6 的 WinUI 3 窗口和设备配置，承载原神、星穹铁道和绝区零的米游社官方战绩页。调试时把该组件发布到 `target/debug/records`。更新主程序时请一并替换完整的 `records` 和 `installer` 目录。

`installer` 是按需运行的独立进程。构建脚本校验 Starward 0.19.6 源码压缩包，提取并适配 Starward.Core 和 GameInstall 的分块安装步骤，在 `target` 中构建。源码包自带对应压缩包，从 Git 构建时首次自动下载。可用 `--dotnet <dotnet.exe 路径>` 指定便携 SDK，调试时加 `--profile debug`。Cargo 通过 `../ninix-hoyo-sdk` 引入 SDK 并启用 `uigf` 特性。编译后的程序无需单独安装 SDK。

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
| 首页下载 | `python scripts/home_download_test.py` 在临时副本中使用模拟安装组件，检查首页安装、跨游戏切换、暂停续传和完成入库 |
| 安装组件 | `python scripts/installer_test.py` 检查目录和渠道保护，追加 `--online` 检查五款游戏的国服和海外服清单、已安装版本及预约状态，追加 `--transfer` 在临时目录短暂下载并暂停 |
| 过往游戏资源 | `python scripts/resources_test.py`，离线操作临时目录内的模拟动画。单独执行 `cargo test -p ninix cutscenes::tests::restore_in_disposable_install -- --ignored` 可联网验证 7.3.0 版动画恢复，需服务器仍提供此版本 |
| 启动与计时 | `python scripts/launch_test.py`，使用临时编译的测试进程。加 `--pulls 50000` 可测量大记录库下点击启动后 600 毫秒内的最大窗口消息延迟 |
| 账号与记录隔离 | `scripts/profile_test.py`、`scripts/gacha_scope_test.py` |
| 战绩窗口 | `cargo test --locked -p ninix -- --ignored login::tests::empty_webview login::records::tests::inprivate_records login::bridge::tests::login_click --test-threads=1`，联网检查三款游戏访客页是否显示登录或绑定提示，并用独立的本地会话检查登录、角色信息和授权范围 |
| 战绩设备注册 | 发布 Release 战绩组件后运行 `cargo test --locked -p ninix -- --ignored login::device::tests::component_profile_registers_with_official_service`，用临时配置向米游社注册，不读取本机账号 |
| 战绩组件启动 | `python scripts/records_test.py`，离线检查 WinUI 预热、显示窗口、生成配置和取消时退出。可用 `--exe` 指定发行包的 `Ninix.Records.exe` |
| 首页、各页面、主题和动效 | `scripts/window_test.py`、`scripts/layout_test.py`、`scripts/pages_test.py`、`scripts/theme_test.py`、`scripts/motion_test.py` |
| 多媒体 | `scripts/continuity_test.py` 使用 FFmpeg 生成测试视频，`scripts/media_test.py` 需要联网 |
| 离线性能对比 | `python scripts/perf_test.py --feed target/media-qa-xxxx/feed`，传入上一步媒体测试生成的缓存。可用 `--exe` 切换版本，`--repeat` 指定轮数，`--max-private-mib` 设置本机视频首页的私有工作集上限 |

性能脚本在独立目录复制媒体缓存，只测 Ninix 主进程。默认比较三轮静态首页、视频首页、相册和最小化状态，分别输出私有工作集、私有提交量、占用的 CPU 核心数，以及窗口处理空消息的第 95 百分位延迟。空消息耗时不含渲染和屏幕刷新。跨版本比较时请保持视频、屏幕缩放、显卡设置一致。

图像和图标已随源码提供。仅在需要重建时安装 Pillow、NumPy 并运行 `scripts/gen_art.py` 和 `scripts/gen_icon.py`。

执行 `python scripts/package.py` 会在 `dist` 生成 Windows x64 包、包含两个项目的对应源码包和 SHA-256 校验清单。分发程序时请一并提供对应源码和许可声明。

## 许可与归属

本项目使用 **GNU GPL 第 3 版（GPL-3.0-only）**，详见 [LICENSE](LICENSE) 和 [NOTICE](NOTICE)。内置图标中来自 Lucide 与 Feather 的部分保留[原许可](https://github.com/ninix-dev/ninix/blob/main/crates/app/assets/icons/LICENSE-LUCIDE)。第三方依赖及其许可随发行包提供。

Ninix 是独立项目，与米哈游、HoYoverse 和 Starward 无隶属关系。游戏名称、标志、美术、视频和资讯归各自权利人所有。官方媒体按需获取，不包含在源码中。
