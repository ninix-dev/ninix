# Ninix 0.1.0

Ninix 是一款基于 Rust 和 GPUI 的 Windows x64 游戏启动器。可以在同一个窗口启动游戏、查看游玩时长、整理截图和分析抽卡记录。原神、崩坏：星穹铁道和绝区零的在线功能由 [ninix-hoyo-sdk](https://github.com/ninix-dev/ninix-hoyo-sdk) 提供。

## 快速开始

1. 运行 `Ninix.exe`。在左上角「游戏库」中扫描安装目录，或直接把游戏主程序拖入窗口。添加游戏不会自动启动它。
2. 选择游戏，点击「开始游戏」。右下角显示本次运行时间，游戏库显示累计时长。游戏下载、更新和修复仍使用官方工具。
3. 打开左侧「抽卡记录」，选择「从游戏更新 → 允许并更新」，在游戏内打开本人的祈愿、跃迁或调频历史。程序会等待最多 60 秒，识别到对应页面后自动同步。千星奇域颂愿使用独立入口。
4. 如需战绩和实时便笺，点击左下角头像，在官方通行证窗口登录并确认「连接账号」。游戏登录授权默认关闭，离线功能无需登录。

详细操作、网络请求范围、账号权限、数据备份与[独立演示账号](docs/usage.md#独立体验演示账号)见[使用指南](docs/usage.md)。

| 功能 | 支持范围 |
| --- | --- |
| 游戏库与首页 | 添加本地游戏、启动计时、官方公告和轮播、动态或静态背景、八套深色主题 |
| 截图相册 | 按游戏和日期浏览、预览、批量另存为 JPG 或 PNG |
| 抽卡记录 | 多 UID、增量同步、UIGF 导入导出、分池统计、保底规划 |
| 战绩与流水 | 国服角色、实时便笺、挑战记录、旅行者札记、账号自助查询 |

## 数据与隐私

- 默认数据目录为 `%LOCALAPPDATA%\Ninix`。已有游戏库可能沿用旧目录，可从「设置 → 本地数据」查看实际位置。用 `NINIX_DATA_DIR` 可指定独立目录。
- 游戏库、UID、抽卡记录和本地路径以明文保存。登录会话和普通抽卡临时授权由 Windows DPAPI 按用户加密。请勿公开数据目录、授权链接或进程参数。
- 在「设置 → 官方内容」切换为「仅用缓存」可停止新查询。已发出的请求和独立网页可能继续联网。可在离线状态下导入[虚构抽卡记录](samples/demo.json)、[颂愿记录](samples/beyond.json)和[战绩示例](samples/battle.json)。

## 从源码构建

需要 Windows x64、Rustup、Visual Studio Build Tools 的 C++ 桌面开发组件和 Windows SDK。项目指定 Rust 1.100.1 和 MSVC 工具链。网页登录依赖 Microsoft Edge WebView2，视频播放使用 Windows Media Foundation。

在同一父目录检出两个仓库。若使用完整源码包，解压后进入其中的 `ninix` 目录即可执行构建命令。

```powershell
git clone https://github.com/ninix-dev/ninix-hoyo-sdk.git
git clone https://github.com/ninix-dev/ninix.git
Set-Location ninix
cargo build --release --locked -p ninix
.\target\release\ninix.exe
```

`crates/app` 管理 GPUI 界面、WinHTTP、用户授权与本机存储。`crates/core` 负责抽卡记录解析、合并和统计。Cargo 通过 `../ninix-hoyo-sdk` 引入 SDK 并启用 `uigf` 特性。编译后的程序无需单独安装 SDK。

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
| 启动与计时 | `python scripts/launch_test.py`，使用临时编译的测试进程 |
| 账号与记录隔离 | `scripts/profile_test.py`、`scripts/gacha_scope_test.py` |
| 首页、各页面、主题和动效 | `scripts/window_test.py`、`scripts/layout_test.py`、`scripts/pages_test.py`、`scripts/theme_test.py`、`scripts/motion_test.py` |
| 多媒体 | `scripts/continuity_test.py` 使用 FFmpeg 生成测试视频，`scripts/media_test.py` 需要联网 |

图像和图标已随源码提供。仅在需要重建时安装 Pillow、NumPy 并运行 `scripts/gen_art.py` 和 `scripts/gen_icon.py`。

执行 `python scripts/package.py` 会在 `dist` 生成 Windows x64 包、包含两个项目的对应源码包和 SHA-256 校验清单。分发程序时请一并提供对应源码和许可声明。

## 许可与归属

本项目使用 **GNU GPL 第 3 版（GPL-3.0-only）**，详见 [LICENSE](LICENSE) 和 [NOTICE](NOTICE)。内置图标中来自 Lucide 与 Feather 的部分保留[原许可](https://github.com/ninix-dev/ninix/blob/main/crates/app/assets/icons/LICENSE-LUCIDE)。第三方依赖及其许可随发行包提供。

Ninix 是独立项目，与米哈游、HoYoverse 和 Starward 无隶属关系。游戏名称、标志、美术、视频和资讯归各自权利人所有。官方媒体按需获取，不包含在源码中。
