# Ninix 与 Starward 官方 main 的功能差距和建议排期

**四轮计划均已实现。** [游戏库重新定位](usage.md#重新定位已移动的游戏)保留记录和设置。首页时钟打开[游玩统计](usage.md#游玩统计)，[下载设置](usage.md#下载限速和线程)提供共享限速与线程选择。第三轮增加[按安装选择默认账号](usage.md#按安装选择默认账号)和[独立更新插件](usage.md#独立检查和更新插件)。第四轮增加[桌面快捷方式与实例转交](usage.md#桌面快捷方式与实例转交)和[启动器版本检查](usage.md#检查启动器版本)。

[八周排期](#八周排期) · [功能对照](#功能对照) · [第一轮任务](#第一轮任务) · [第二轮验收](#第二轮验收) · [第三轮验收](#第三轮验收) · [第四轮验收](#第四轮验收) · [后续取舍](#后续取舍)

## 对比范围

- Ninix 按提交 `779244f` 的代码核对。参考[使用指南](usage.md)、[开发手册](development.md)和实际调用路径。这里描述的是开发状态，未推断发行包已包含这些功能。
- Starward 只对照 [Scighost/Starward 官方 main](https://github.com/Scighost/Starward/tree/main)。2026-12-22 核对时，最新提交为 [`7970990`](https://github.com/Scighost/Starward/commit/7970990a251f7dfffe3920204dda12beaa3dbf5e)，提交于 2026-12-16，与 [0.19.6 - Anastasya](https://github.com/Scighost/Starward/releases/tag/0.19.6) 指向同一提交。文中源码链接固定到该提交，下次复核时重新查询官方 main。
- 功能对照以源码、文档和已有回归为依据，未逐款实机对测。按安装绑定账号、共享总限速和桌面快捷方式是 Ninix 的实现选择。
- 这一轮仅排 Windows x64。下表中的人日、范围和顺序均为建议，尚未指定开始日期。排序优先考虑数据丢失风险、日常使用频率、对后续功能的帮助和验证成本。

## 八周排期

按 1 名全职开发、每周 5 个工作日估算。每轮 8 人日做功能与对应测试，另留 2 人日给集成回归、体验调整和缺陷修复，共 40 人日。若依赖外部接口或额外设备，先缩减该轮范围。

| 迭代 | 工作拆分 | 交付时怎么验收 |
| --- | --- | --- |
| 第 1–2 周 · 游戏库 | 新功能回归与记录迁移样例 1 天，重新定位 4 天，同名安装标识和排序 3 天 | 模拟换盘后历史与偏好仍在。两份原神可按区服、路径区分，排序并重启后仍选中原来那份 |
| 第 3–4 周 · 游玩统计与限速 | 游玩统计 4 天，多任务共享限速和线程设置 4 天 | 从首页时长进入近 15 天、12 周、12 月统计。两款游戏同时下载，合计速度遵守设置，暂停一项后另一项能利用剩余带宽 |
| 第 5–6 周 · 账号和更新 | 按安装选默认米游社账号 4 天，独立检测并更新游戏插件 4 天 | 两份安装可绑定不同账号，授权失效时提示重选。游戏主版本相同、插件有更新时可以单独处理，检查阶段不建任务 |
| 第 7–8 周 · 快速启动和维护 | 桌面快捷方式及已运行实例转交 5 天，Ninix 自身的版本检查 3 天 | 主窗口打开、已进托盘和未启动三种状态下，快捷方式都只启动指定安装一次。能查看新版说明并前往下载，离线不检查 |

**为什么这样排。** 先解决安装路径变化后记录跟着丢失的问题，再让用户查看历史趋势。账号偏好和快捷方式都需要稳定地指向某一份安装，放在重新定位和同名区分之后。第 2 轮的限速与统计可以独立验收。

**容易低估的工作。** 每个下载任务独占一个安装器进程。主程序统一分配下载额度，已加入双任务动态限速、暂停和恢复测试。第 3 轮的账号默认值只适用于目前已有授权启动能力的三款国服游戏，没设偏好时保持原行为。

**第 8 周的边界。** 快捷方式只引用本机已登记的安装，不接受外部传入的程序路径、任意参数或账号票据。启动器更新已提供提示、版本说明和下载入口。两个可执行文件的自动替换、校验和失败回滚另行排期。

## 功能对照

### 已有基础，按差异补齐

| 方向 | Ninix 当前能力 | Starward 参照和可补的部分 | 建议 |
| --- | --- | --- | --- |
| 安装路径和游戏库 | [发现、添加和移除](../crates/app/src/ui/library.rs)，可重新定位、查看区服、调整多份安装顺序 | [重新定位、占用大小、卸载](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/GameLauncher/GameLauncherSettingDialog.xaml)和[固定顺序](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/GameSelector/GameEntryService.cs) | 首轮已实现重定位与排序。统计目录占用、移动文件和卸载分开做 |
| 游玩时间 | [累计时长与单次记录](../crates/storage/src/library.rs)，只跟踪本次直接启动的进程 | [日、周、月趋势和日界线](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/PlayTime/PlayTimeStatsDialog.xaml)，[独立计时进程](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/PlayTime/PlayTimeRecordService.cs) | 已提供[日、周、月统计](usage.md#游玩统计)和每日起点。外部启动、关闭后继续计时另做 |
| 下载控制 | [并行下载、暂停、续传、预下载](usage.md#首页下载与更新)。[共享限速和每个任务的线程数](usage.md#下载限速和线程)可在界面设置 | [下载限速](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/Setting/DownloadSetting.xaml)和[预合并工具](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/GameInstall/PreMerge/PreMergeWindow.xaml) | 已实现限速和线程设置。预合并需另测空间占用 |
| 游戏账号 | [米游社多账号切换和国服三款游戏授权启动](usage.md#米游社账号和启动游戏)，每份安装可指定默认账号或跟随当前账号，开关按账号记忆 | [游戏侧账号切换](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/GameAccount/GameAccountSwitcher.xaml)与社区账号选择属于不同操作 | 第三轮已复用现有授权，保留账号开关，不复制游戏登录状态 |
| 截图 | [多目录、预览、多选和 JPG/PNG 批量转换](usage.md#截图相册) | [主动截图、格式质量、HDR 转 SDR、自动复制](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/Setting/ScreenshotSetting.xaml) | 后续先做可配置截图热键与保存位置，HDR 和新编码单独验收 |
| 战绩与便笺 | [三款国服游戏的主要挑战、月报、便笺和竖版战绩](usage.md#米游社工具箱)已有覆盖 | [HoYoLAB 海外战绩入口、崩坏3 和星布谷地页面](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/GameRecord/GameRecordPage.xaml.cs)，[小组件](https://github.com/Scighost/Starward/tree/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/Widget) | 先验证海外角色和授权能否复用。网页入口和原生报表分开估算 |
| 抽卡 | [按 UID 增量同步、混合导入、UIGF 导出、保底规划](usage.md#抽卡数据与计算口径) | [社区账号批量同步、云游戏入口、按时间删除记录](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/Gacha/GachaLogPage.xaml) | 优先多账号批量更新和逐账号重试。删除前先预览影响范围并可备份 |
| 渠道和资讯 | 多款游戏支持国服、国际服下载安装，海外安装仍展示国服资讯。能发现部分 B 服目录，安装器只接受已支持的官服渠道 | [渠道配置和测试服入口](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/GameSelector/LauncherConfigSettingDialog.xaml) | 先分区服选择资讯源。渠道服按游戏验证安装、更新、启动和账号支持，分别开放 |

### 独立入口与后续计划

| 方向 | 参照与当前差异 | 建议 |
| --- | --- | --- |
| 插件更新 | Starward [单独检查插件状态](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/GameLauncher/GameLauncherPage.xaml.cs)。Ninix 支持[首页提示与手动校验](usage.md#独立检查和更新插件) | 第三轮已支持独立任务。检查不写任务，更新不改本体版本，不执行插件命令 |
| 快速启动 | Starward [URL 协议](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/docs/UrlProtocol.md)可启动指定游戏、请求计时。Ninix 的[本机快捷方式](../crates/app/src/shortcut.rs)按安装标识启动，[实例转交](../crates/app/src/instance.rs)按数据目录隔离 | 第四轮已支持冷启动、打开窗口和托盘三种场景，复用账号、下载冲突和运行状态检查。公开 URL 协议另行评估 |
| 启动器更新 | Starward 上游有[版本检查和更新服务](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/Update/UpdateService.cs)。Ninix 支持[检查正式版](../crates/app/src/ui/updates.rs)，显示说明并前往下载 | 第四轮已实现检查和提示。主程序与安装组件仍需一起手动更新，自动替换和回滚另行评估 |
| 云游戏 | 上游有[云游戏入口](https://github.com/Scighost/Starward/tree/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/CloudGame)和云游戏抽卡入口。Ninix 可加入普通 EXE，缺少云游戏专用流程 | 先核对支持游戏、区服和可用登录方式，再估算接入成本 |
| 热键、手柄和多语言 | 上游有[唤起窗口与截图热键](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/Setting/HotkeySetting.xaml)、[手柄映射](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/Setting/GamepadControlSetting.xaml)和[语言切换](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/Setting/GeneralSetting.xaml) | 热键和截图一起做。手柄需硬件回归，多语言需先整理界面文案 |

### 上轮四项的剩余工作

| 已有能力 | 后续验证或增量 |
| --- | --- |
| [游戏修复](usage.md#修复游戏) | 已有分块复用、语音增补、暂停和重试。用独立测试安装验证大文件续传和主程序缺失。参照[官方发布说明](https://github.com/Scighost/Starward/releases/tag/0.19.6)，另测原神移除过场动画后热更新能否正常进游戏，以及版本维护时是否意外重下已移除资源 |
| [首页正式更新](../crates/app/src/ui/downloads/preload.rs) | 已按安装目录检测新版，确认后才下载。补测正式版上线时恰好有暂停的旧预下载任务，以及预下载完成后跨版本切换 |
| [游戏设置](usage.md#启动设置与画面) | 已覆盖参数、程序、启动后行为、分辨率、语音及各游戏专属设置。优先实测帧率、HDR、窗口模式。后续可补[显示器 HDR 状态提示、公告提醒偏好及背景音量](https://github.com/Scighost/Starward/blob/7970990a251f7dfffe3920204dda12beaa3dbf5e/src/Starward/Features/GameLauncher/GameLauncherSettingDialog.xaml) |
| [系统托盘](../crates/app/src/tray.rs) | 打开、隐藏、退出已有覆盖。补测资源管理器重启与隐藏时下载完成。托盘最近游戏菜单可作为 Ninix 自选增强，不计作上游缺口 |

## 第一轮任务

| 任务 | 实施范围 | 完成标准 |
| --- | --- | --- |
| 建立样例 · 1 天 | 建两份同名异服安装，准备历史会话、自选背景、额外相册目录、启动偏好和暂停任务。复跑四项核心流程 | 只用隔离目录和虚构数据，可重复复现路径失效、冲突和取消 |
| 重新定位 · 4 天 | 在游戏库提供「重新定位」。先预览新旧路径、游戏和区服，确认后重绑，保留原入口。首版仅选择已经移动好的程序 | 同一安装换盘后，累计与逐次时长、封面、相册和启动偏好保持一致。路径冲突、区服不符、仍在运行或有未完成任务时不更改。模拟保存失败后可以回到原状态 |
| 同名区分与排序 · 3 天 | 安装条目显示区服和路径提示，提供上移、下移。复用已有顺序字段，首页仍只列已添加游戏 | 排序、翻页和重启后当前游戏不变，未安装预览不会入库。未识别区服时直接显示路径，避免猜测 |
| 联调回归 · 2 天 | 验证跨盘改绑、重启、旧备份恢复、游戏栏布局、启动和下载冲突 | 检查两个安装的数据和任务互不覆盖，图片、游戏和旧目录的文件均未被改写 |

**数据关联与验收。** [数据库定义](../crates/storage/src/schema.sql)中的 `games.path_key` 是主键，删除游戏会级联删除 `play_sessions`。不能用现有“先移除、再添加”代替改绑。已用测试验证新键写入、会话转移、旧键清理能在同一事务内成功或整体回滚。

[背景偏好](../crates/app/src/media.rs)、[相册目录](../crates/app/src/ui/album/files.rs)和[加密启动设置](../crates/app/src/launch_options.rs)还涉及数据库外的文件。改绑时先准备新映射并保留旧副本，失败或重启后可恢复。计时统计只按有明细的时段绘图，旧库只有累计时长时保留总数，不推算日期。

回归覆盖[存储层测试](../crates/storage/src/tests.rs)和[游戏库](../crates/app/src/store.rs)的改绑、冲突、回滚用例，以及[游戏库桌面回归](../scripts/library_test.py)。相关检查还包括[存储](../scripts/storage_test.py)、[布局](../scripts/layout_test.py)、[启动偏好](../scripts/game_settings_test.py)与[下载](../scripts/home_download_test.py)桌面回归。

## 第二轮验收

- [游玩统计](../crates/app/src/play/history.rs)按每份安装、指定的本地日界线计算。覆盖跨年换周、闰日、没有日期的旧记录、运行中会话去重。[桌面回归](../scripts/playtime_test.py)检查首页入口、时间范围和设置保存。
- [共享限速](../crates/app/src/download/bandwidth.rs)由主程序按请求顺序发放额度，[安装组件](../crates/installer/src/bandwidth.rs)把额度分给该任务的线程。[双进程回归](../scripts/download_limit_test.py)使用模拟安装器，先核对两个任务的合计速度，再提高上限、暂停其中一个、恢复并核对新的线程数。该测试测量已发放的额度，真实服务器吞吐、网络缓冲和磁盘速度另行实测。
- [下载设置](../crates/app/src/ui/downloads/tuning.rs)允许输入小数，手动线程数优先于环境变量。选择自动时沿用原先的环境变量或硬件默认值。

## 第三轮验收

- [默认账号](../crates/app/src/ui/battle/profile.rs)按安装读取，复用米游社授权。用[两份同名安装](../scripts/install_account_test.py)验证互不影响和重启恢复。账号退出、缺少授权或关闭游戏登录时提示重选。真实票据签发与游戏进程登录需另行验证。
- [插件更新](../crates/installer/src/packages/plugins.rs)独立读取官方清单。[安装器测试](../crates/installer/src/tests.rs)模拟本体已是最新版、同版本文件损坏、清单变动和无效安装包。[首页下载回归](../scripts/home_download_test.py)检查两个入口、确认前不建任务、暂停和重启续传。

## 第四轮验收

- [快捷方式](../crates/app/src/shortcut.rs)使用 Windows Shell 创建，保留已有同名文件。两个同名安装通过不同标识区分，游戏重新定位后继续使用原标识。重复打开 Ninix 时恢复已有窗口，不重复打开数据库。
- [桌面回归](../scripts/launcher_test.py)用两个虚构安装验证冷启动、主窗口和托盘转交、重复触发、下载冲突、失效链接和游玩记录。临时副本把链接写到模拟桌面，使用模拟发行说明核对自动检查、离线、手动检查和发行页地址。

## 后续取舍

1. **第一批候选**为截图热键、海外资讯源、按账号批量更新抽卡、游戏占用统计。可根据多账号和国际服用户反馈调整顺序。
2. **独立评估**游戏目录移动、卸载和版本预合并。移动涉及跨盘复制和断点恢复，卸载需要识别用户文件，预合并需要测额外磁盘占用。这三项均不纳入第一轮重新定位。
