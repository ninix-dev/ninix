<p align="center">
  <img src="docs/images/ninix.svg" width="104" alt="Ninix">
</p>

<h1 align="center">Ninix</h1>

<p align="center">Windows 游戏启动器，支持游戏安装与更新、游玩计时、实时便笺和抽卡记录管理。</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-x64-326BA8?style=flat" alt="Windows x64">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--only-5267A5?style=flat" alt="GPL-3.0-only"></a>
</p>

<p align="center">
  <a href="https://ninix.zhenxin.me/">官网下载</a> ·
  <a href="#从源码构建">从源码构建</a> ·
  <a href="https://github.com/ninix-dev/ninix/releases">发行页</a> ·
  <a href="docs/usage.md">使用指南</a> ·
  <a href="docs/development.md">开发手册</a> ·
  <a href="https://github.com/ninix-dev/ninix/issues">反馈问题</a>
</p>

如果你同时安装了原神的国服和国际服，可以把两份安装都加入游戏库，分别保存启动设置和游玩时长。启动本地游戏和查看已导入的记录都无需登录米游社。

![Ninix 首页，展示《崩坏：星穹铁道》的实时便笺、活动公告和版本预下载状态](docs/images/home.png)

## 主要功能

- 查找本机游戏，创建桌面快捷方式，按日、周或月查看游玩时长。
- 并行下载、更新或预下载多款米哈游游戏，支持暂停、续传和文件修复。
- 开发版支持[安装和更新《鸣潮》](docs/usage.md#添加鸣潮)国服与国际服，展示官方公告、图标和动态背景。
- 查看原神、崩坏：星穹铁道和绝区零国服角色的体力回满时间、派遣进度、挑战战绩和月报。
- 按游戏、UID 和卡池统计抽卡记录，支持 UIGF 导入导出和保底规划。

## 快速开始

在 Windows x64 上，从[官网](https://ninix.zhenxin.me/)或 [GitHub 发行页](https://github.com/ninix-dev/ninix/releases)选择安装版或便携版。

- **安装版**　双击以 `-setup-x64.exe` 结尾的文件，按提示安装。以后可从开始菜单打开 Ninix。
- **便携版**　完整解压以 `-windows-x64.zip` 结尾的文件，双击 `Ninix.exe`。保留同目录的 `ninix-install.exe`，下载和更新游戏时会用到它。

从 0.1.0 正式版起，可在「设置 → 检查更新」中点击「更新并重启」。默认只提示正式版，可选择[接收测试版更新](docs/usage.md#检查启动器版本)。Beta 2 用户首次升级仍需手动安装。

### 从源码构建

安装 Git、Rustup 和 Visual Studio Build Tools，选择「使用 C++ 的桌面开发」工作负载和 Windows SDK。Rustup 会按 [rust-toolchain.toml](https://github.com/ninix-dev/ninix/blob/main/rust-toolchain.toml) 选择工具链，使用 MSVC 目标。

开发版依赖独立的 [ninix-hoyo-sdk](https://github.com/ninix-dev/ninix-hoyo-sdk) 和 [ninix-kuro-sdk](https://github.com/ninix-dev/ninix-kuro-sdk)。在同一父目录打开 PowerShell，依次运行以下命令。使用配套源码包时，保留解压后的目录结构，从 `Set-Location ninix` 开始。

```powershell
git clone https://github.com/ninix-dev/ninix-hoyo-sdk.git
git clone https://github.com/ninix-dev/ninix-kuro-sdk.git
git clone https://github.com/ninix-dev/ninix.git
Set-Location ninix
cargo build --workspace --release --locked
.\target\release\ninix.exe
```

### 首次启动

1. 在欢迎页选择数据存储位置，通常保留「用户目录」，点击「进入 Ninix」。便携使用时选「程序目录」。游戏安装目录稍后单独选择。
2. 核对自动找到的游戏路径，勾选后点击「添加所选」。还没安装游戏时，点击「跳过」，再通过首页右侧「＋」选择可下载的游戏。
3. 点击首页右侧的游戏头像，再点右下角的「开始游戏」。按住头像上下拖动可调整顺序。

网页登录和战绩网页需要 Microsoft Edge WebView2。缺少该组件时仍可使用本地功能。

## 常用操作

- **同步抽卡记录**　在「抽卡记录」中选择「从游戏更新 → 允许并更新」，然后在游戏内打开自己的祈愿、跃迁或调频历史页。同步后在左侧选择卡池，查看垫抽、出货分布和抽取记录。
- **查看实时便笺**　从左侧头像登录米游社，选择角色。点击首页右上角的便笺查看体力和派遣进度。[米游社工具箱](docs/usage.md#米游社工具箱)还可查看挑战和月报。
- **备份记录**　在「设置 → 本地数据」点击「备份数据库」。备份包含游戏路径、时长和抽卡记录，不包含游戏文件、登录凭据或设置。详见[备份、恢复和迁移](docs/usage.md#备份恢复和迁移)。

无需登录也能试用便笺和抽卡统计。安装版和便携版不附带示例。可从[仓库的 samples 目录](https://github.com/ninix-dev/ninix/tree/main/samples)下载示例，按[演示指南](docs/usage.md#独立体验演示账号)使用独立数据目录，避免将虚构记录合并到日常数据库。

## 文档与开发

- [使用指南](docs/usage.md)涵盖[支持的游戏和区服](docs/usage.md#首页下载与更新)、[账号授权](docs/usage.md#授权与查询范围)和[抽卡统计口径](docs/usage.md#抽卡数据与计算口径)。
- [开发手册](docs/development.md#代码怎么找)列出桌面应用、安装器、战绩、抽卡和存储模块的代码入口，以及[桌面回归](docs/development.md#桌面回归)和[打包流程](docs/development.md#打包)。

在源码根目录 `ninix` 运行工作区测试。后两行命令会为当前 PowerShell 会话指定独立数据目录，跳过首次配置并载入演示账号。

```powershell
cargo test --workspace --locked
$env:NINIX_DATA_DIR = Join-Path $PWD 'target\dev-profile'
.\target\release\ninix.exe .\samples\demo.json
```

提交问题时请提供复现步骤和版本信息，隐去 Cookie、授权链接、启动参数、UID 和本机路径。

## 许可与归属

Ninix 采用 [GNU GPL 第 3 版（GPL-3.0-only）](LICENSE)。第三方代码与资源的归属见 [NOTICE](NOTICE)、[Starward 许可](LICENSE-Starward)和 [Lucide 与 Feather 图标许可](https://github.com/ninix-dev/ninix/blob/main/crates/app/assets/icons/LICENSE-LUCIDE)。

Ninix 是独立项目，与米哈游、HoYoverse、库洛游戏和 Starward 无隶属关系。游戏名称、标志、美术、视频和资讯归各自权利人所有。
