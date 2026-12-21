# Ninix

**Windows 游戏启动器，集游戏下载、日常进度和抽卡记录于一处。**

启动游戏前看一眼体力何时回满，游玩时记录时长，打开游戏内的历史页就能同步抽卡。只想管理本地游戏和记录，可以跳过登录。

**Windows x64**　·　**Rust + GPUI**　·　**v0.1.0**　·　**GPL-3.0-only**

[发行页面](https://github.com/ninix-dev/ninix/releases)　·　[快速开始](#快速开始)　·　[完整使用指南](docs/usage.md)　·　[数据与备份](#数据与备份)　·　[源码构建](#从源码构建)　·　[开发手册](docs/development.md)

## 快速开始

1. **解压并启动**　将 Windows x64 压缩包完整解压，双击 `Ninix.exe`。保留同目录的 `ninix-install.exe`，下载和更新游戏时会用到它。首次启动时，欢迎页会检查安装组件和 WebView2。默认推荐「用户目录」。确认路径后点「进入 Ninix」，游戏安装目录稍后再选。
2. **添加游戏**　首次进入空游戏库的主页会自动查找本机游戏。核对路径，勾选后点「添加所选」。也可以「跳过」，以后从「Ninix → 游戏库 → 查找本机游戏」重新查找。要下载新游戏，点首页右侧「＋」打开目录。
3. **开始游戏**　点击右侧头像选中游戏，再点右下角「开始游戏」。开放预下载时，按钮上方的卡片会显示新版本和预计下载量，点卡片可查看详情并确认下载。旁边的齿轮用于手动检查更新和管理游戏设置。滚动头像栏只翻页，预览目录里的游戏也不会创建安装记录。

**先用样例试试**　发行包内有[三个虚构抽卡账号](samples/demo.json)、[千星奇域颂愿](samples/beyond.json)、[原神战绩快照](samples/battle.json)和[星铁便笺](samples/star-rail.json)。抽卡与颂愿会合并到当前数据库，建议按[演示指南](docs/usage.md#独立体验演示账号)用独立目录打开。战绩快照只在本次会话中显示。

## 常用入口

| 想做什么 | 从哪里开始 | 提示 |
| --- | --- | --- |
| 用米游社账号登录游戏 | 左侧头像 → [使用当前账号登录游戏](docs/usage.md#米游社账号和启动游戏) | 登录米游社后默认开启，支持原神、星穹铁道和绝区零的国服官服 |
| 看体力、周常和派遣 | 首页右上角 → [实时便笺](docs/usage.md#米游社工具箱) | 登录米游社后显示当前角色和预计回满时刻。星铁的差分宇宙与货币战争共用「周期积分」 |
| 更新抽卡记录 | 抽卡记录 → 从游戏更新 → 允许并更新 | 在游戏内打开自己的祈愿、跃迁或调频历史。可按 UID 和卡池查看，支持 [UIGF 导入导出](docs/usage.md#抽卡数据与计算口径) |
| 估算保底 | 卡池详情 → 带入保底规划 | 核对保证状态、已有抽数和目标份数。千星奇域颂愿有独立入口 |
| 查战绩、月报和收支 | [米游社工具箱](docs/usage.md#米游社工具箱)或[账号记录](docs/usage.md#连接自己的账号) | 战绩、抽卡历史与服务中心流水各自授权 |
| 整理截图 | [截图相册](docs/usage.md#截图相册) | 按游戏和日期浏览，批量另存为 JPG 或 PNG |
| 设置背景与主题 | Ninix → 游戏背景，或设置 → [外观主题](docs/usage.md#深色主题与动画) | 每款游戏可选官方视频、图片或本地媒体，界面提供八套深色主题 |
| 暂停或继续下载 | 首页启动区的进度圆环 | 切换了游戏，可在「＋」中选回正在下载的游戏。退出后可续传 |

## 游戏支持

| 游戏 | 下载与更新 | 国服角色与记录 |
| --- | --- | --- |
| 原神 | 国服、国际服。另支持热更新与[过往动画管理](docs/usage.md#游戏设置与过往游戏资源) | 祈愿、千星奇域颂愿、便笺、旅行者札记、深境螺旋等 |
| 崩坏：星穹铁道 | 国服、国际服 | 跃迁、便笺、开拓月历、模拟宇宙、忘却之庭等 |
| 绝区零 | 国服、国际服 | 调频、便笺、绳网月报、式舆防卫战、危局强袭战 |
| 崩坏3、星布谷地 | 崩坏3 支持国服和欧美服，星布谷地支持国服、国际服 | 可用本地游戏库和游玩计时 |
| 崩坏：因缘精灵 | 按官方开放状态显示预约或下载入口 | 以官方目录为准 |
| 其他本地游戏 | 添加受信任的主程序 | 启动与计时 |

不同游戏可以同时下载、更新或预下载。首页下载图标上的数字是未完成任务数，点击可分别暂停、继续或查看详情。安装组件按官方清单分块下载和校验，预下载以官方开放时间为准。渠道服、测试服、网络路径和含符号链接的目录暂不支持安装。请避免多个启动器同时更新同一目录。详见[下载与更新](docs/usage.md#首页下载与更新)。

## 数据与备份

**换电脑前先备份。** 在「设置 → 本地数据」点「备份数据库」。运行时数据库使用 WAL，单独复制 `ninix.db` 可能漏掉最近的记录。恢复数据库不会恢复游戏本体、截图、登录状态或外观偏好。

| 位置 | 内容 | 迁移时留意 |
| --- | --- | --- |
| `config.ini` | 存储位置 | 便携模式下退出程序后随整个目录一起移动 |
| `data/ninix.db` | 游戏路径、时长、UID、抽卡、颂愿与下载任务 | 明文存储，请保护好数据库和备份 |
| `data/settings.json` | 外观和联网偏好 | 用「迁移目录」一起保留设置与本地记录 |
| `data/credentials/` | 米游社会话、设备信息和普通抽卡临时授权 | Windows DPAPI 按用户加密，换电脑或 Windows 用户后需重新登录 |
| `cache/` | 官方媒体、头像和网页缓存 | 清理后可能需要重新下载 |

「用户目录」使用当前 Windows 账户的本地应用数据文件夹。该位置不可用时，欢迎页依次尝试「文档目录」和「程序目录」，也可自定义位置。便携使用时请选择「程序目录」。详细路径及恢复步骤见[数据与备份](docs/usage.md#数据与备份)。反馈问题时请移除 Cookie、授权链接、启动参数、UID 和本地路径。

## 常见问题

<details>
<summary>可以只用本地数据吗？</summary>

在「设置 → 官方内容」切到「仅用缓存」。可继续启动本地游戏、查看已导入的抽卡数据和战绩快照。新查询将暂停，已经发出的请求和独立网页可能继续联网。[查看联网范围](docs/usage.md#首页与联网范围)

</details>

<details>
<summary>为什么首页没有体力，或者背景只有海报？</summary>

先核对当前游戏、米游社账号和角色。便笺缓存 5 分钟，点击卡片后可以手动刷新。缺少体力字段时不会用任务进度代替。背景默认优先播放视频，加载中或播放失败会显示海报。可在「游戏背景」确认当前模式和可用版本。[查看背景设置](docs/usage.md#视频图片与高斯模糊)

</details>

<details>
<summary>怎样升级便携版？</summary>

退出 Ninix 后更新同一版本的 `Ninix.exe` 和 `ninix-install.exe`，保留原来的 `config.ini` 和 `data/`。切换磁盘可用[迁移目录](docs/usage.md#备份恢复和迁移)。旧开发版的业务 JSON 不会自动导入或删除。

</details>

## 从源码构建

准备 Windows x64、Rustup、Visual Studio Build Tools 的「使用 C++ 的桌面开发」组件和 Windows SDK。仓库指定 Rust 1.100.1 和 MSVC。网页登录与战绩网页使用 Microsoft Edge WebView2，视频播放使用 Windows Media Foundation。发行包内置 SQLite，无需安装 .NET 或单独部署 SDK。

主仓库通过相对路径引用独立的 [ninix-hoyo-sdk](https://github.com/ninix-dev/ninix-hoyo-sdk)。请检出到**同一父目录**。使用配套源码包时，直接进入其中的 `ninix` 目录执行构建命令。

```powershell
git clone https://github.com/ninix-dev/ninix-hoyo-sdk.git
git clone https://github.com/ninix-dev/ninix.git
Set-Location ninix
cargo build --workspace --release --locked
```

产物位于 `target\release\`。开发时给程序指定独立的数据根目录。

```powershell
$env:NINIX_DATA_DIR = Join-Path $PWD 'target\dev-profile'
.\target\release\ninix.exe
```

## 开发和验证

工作区按职责划分，战绩和抽卡规则都可在不启动桌面的情况下测试。

| 模块 | 职责 |
| --- | --- |
| `crates/app` | GPUI 页面和共用组件、Windows 集成、后台调度、联网授权与缓存 |
| `crates/records` | 战绩查询键、便笺、月报、挑战报告和离线备份校验 |
| `crates/core` | 抽卡与颂愿解析、合并、统计和保底计算 |
| `crates/storage` | SQLite 读写、迁移、事务和备份 |
| `crates/installer` | 独立的游戏下载、更新和校验进程 |
| `../ninix-hoyo-sdk` | 服务接口、响应字段和客户端模型，由宿主提供传输 |

日常只需验证改动涉及的模块。例如调整便笺解析时，运行 `cargo test -p ninix-records --locked` 即可。跨模块改动或发行前再检查整个工作区。

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

桌面回归和打包另需 Python 3.11+，图像检查需要 Pillow。[开发手册](docs/development.md)列出了代码入口、分模块回归、联网测试和配套源码打包方法。

## 许可与归属

本项目使用 **GNU GPL 第 3 版（GPL-3.0-only）**，详见 [LICENSE](LICENSE) 和 [NOTICE](NOTICE)。内置图标中来自 Lucide 与 Feather 的部分保留[原许可](https://github.com/ninix-dev/ninix/blob/main/crates/app/assets/icons/LICENSE-LUCIDE)。第三方依赖及其许可随发行包提供。

Ninix 是独立项目，与米哈游、HoYoverse 和 Starward 无隶属关系。游戏名称、标志、美术、视频和资讯归各自权利人所有。官方媒体按需获取，不包含在源码中。
