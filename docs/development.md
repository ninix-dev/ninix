# 开发与回归验证

[返回首页](../README.md) · [构建环境](../README.md#从源码构建) · [用户操作](usage.md)

## 代码怎么找

从 `ninix` 根目录打开工作区。同级的 `ninix-hoyo-sdk` 和 `ninix-kuro-sdk` 是两个独立 Git 仓库，主程序通过相对路径依赖它们。主程序和安装组件是两个可执行文件，其他 crate 编译进对应程序。

```text
ninix-dev/
├─ ninix-hoyo-sdk/                 服务接口、传输协议、响应字段
│  └─ src/records/                角色识别、便笺解析与测试
├─ ninix-kuro-sdk/                 库洛产品目录、官方内容与资源清单
│  ├─ src/launcher.rs             公告、图标与背景地址和解析
│  ├─ src/resources.rs            区服、版本、画质档位和完整文件索引
│  └─ src/install.rs              鸣潮目录提示、启动外壳、客户端与截图路径
└─ ninix/
   ├─ crates/
   │  ├─ build.rs、ninix.rc        主程序和安装器共用的 Windows 版本资源
   │  ├─ install_state.rs          两端共用的安装目录标记
   │  ├─ game_files.rs             两端共用的目录固定、数据流检查与按句柄删除
   │  ├─ app/src/
   │  │  ├─ main.rs               启动、本地目录锁、窗口和页面生命周期
   │  │  ├─ catalog.rs            跨厂商产品标识、能力判断与 SDK 路由
   │  │  ├─ instance.rs           按数据目录查找主窗口，转交显示窗口或启动请求
   │  │  ├─ shortcut.rs           生成 Windows 桌面链接，按本机安装标识启动
   │  │  ├─ ui/updates.rs         官网与 GitHub 版本查询、测试版筛选、更新弹窗
   │  │  ├─ self_update.rs        更新包校验、替换、回滚与重启
   │  │  ├─ setup.rs              Windows 安装包入口、运行实例核对与安装调用
   │  │  ├─ ui/setup.rs           安装、更新确认和完成页面
   │  │  ├─ ui/components/onboarding.rs  安装与首次设置的共用界面
   │  │  ├─ actions.rs            动作分派与跨页面操作
   │  │  ├─ files.rs              文件选择、拖放和导入队列
   │  │  ├─ tray.rs               通知区域图标、关闭行为与窗口恢复
   │  │  ├─ launch_options.rs     按安装加密保存启动偏好与默认账号 ID，graphics.rs 处理游戏专属画面配置
   │  │  ├─ ui/game_settings/     安装概览、启动设置、画面与语音、过往动画
   │  │  ├─ play.rs               启动游戏、跟踪进程、保存时长
   │  │  ├─ play/history.rs       拆分跨日会话，汇总日、周和月时长
   │  │  ├─ ui/playtime.rs        首页游玩统计和每日起点
   │  │  ├─ download/bandwidth.rs 多进程共享下载额度
   │  │  ├─ ui/downloads/alerts.rs 通知中心和检查设置，通知记录与去重在 media/game_updates.rs
   │  │  ├─ ui/downloads/center.rs 游戏更新中心、后台检查和批量确认，界面在 center/view.rs
   │  │  ├─ ui/downloads/queue.rs 下载调度、并行上限和同盘空间预估
   │  │  ├─ ui/downloads/manager.rs 任务列表、拖动排序和磁盘入口
   │  │  ├─ ui/downloads/tuning.rs 下载限速和线程设置
   │  │  ├─ ui/components/        按钮、标签、指针提示、共用设置控件
   │  │  ├─ ui/components.rs      布局、文字、图标、毛玻璃、进度条
   │  │  ├─ ui/layout.rs          页面路由、窗口尺寸、背景与浮层
   │  │  ├─ ui/settings.rs        全局设置布局、主题预览、联网和托盘选项
   │  │  ├─ ui/storage.rs         数据目录、数据库备份与恢复、迁移确认和缓存管理
   │  │  ├─ ui/welcome.rs         首次启动、组件检查与主窗口交接
   │  │  ├─ ui/welcome/view.rs    欢迎页布局、目录选择和键盘操作
   │  │  ├─ store/discovery/      Windows 启动器安装记录与常用目录
   │  │  ├─ store/relocate.rs     区服识别、路径改绑、偏好迁移与中断恢复
   │  │  ├─ store/installation.rs  卸载与迁移共用的目录边界、文件快照和占用检查
   │  │  ├─ store/volumes.rs      本机磁盘枚举和盘符识别
   │  │  ├─ ui/library/space.rs   存储空间总览、异步统计和盘符筛选
   │  │  ├─ ui/library/space/     磁盘卡片、批量清理确认与结果
   │  │  ├─ store/cleanup.rs      下载缓存识别、清理预览与按句柄删除
   │  │  ├─ store/migration.rs    安装目录统计、迁移预览与目标位置检查
   │  │  ├─ store/migration/      文件复制、校验与清理
   │  │  ├─ store/uninstall.rs    本地卸载清单、路径保护和删除
   │  │  ├─ ui/library/           游戏库路径选择、存储管理、移除和卸载确认
   │  │  ├─ ui/discovery/         本机游戏选择器视图
   │  │  ├─ ui/home/              公告与轮播
   │  │  └─ ui/battle/            米游社账号、战绩窗口、便笺卡片与签到福利
   │  ├─ records/src/              查询键、快照、月报、挑战、备份校验
   │  ├─ core/src/                 抽卡、颂愿、保底规则和 UIGF
   │  ├─ storage/src/              SQLite、事务、备份和恢复
   │  └─ installer/src/            版本清单、分块安装、补丁和校验
   ├─ samples/                     虚构账号与离线战绩
   ├─ site/                        静态官网模板、样式和交互
   └─ scripts/                     桌面回归、测试库、发行打包和官网生成
```

### 接入游戏厂商

- `catalog::Product` 表示目录中的游戏。首页「＋」从 `Product::all` 读取目录，预览只保存在内存中。已安装的游戏按主程序完整路径区分，原有数据库、下载任务和媒体缓存的键保持不变。
- 在对应 SDK 内定义厂商特有的路径和协议。库洛 SDK 解析路径与公开接口的响应，网络请求和文件读写由宿主负责。Ninix 在后台读取注册表、扫描本机文件和匹配进程。扫描同时找到《鸣潮》启动外壳与同一安装的客户端时保留外壳，单独添加的客户端仍按原路径计时。
- 首页内容与下载任务以 `Product` 区分厂商，`Product::key` 保持原有米哈游键，鸣潮使用 `wuwa`。`records` 和 `screenshots` 分别提供角色记录与截图目录。卸载仍限米哈游产品，还需核对主程序、区服及资源目录。不要用游戏名称或预览下标构造安装任务。
- 新增 SDK 后同步检查 `scripts/workspace.py` 的源码清单、`scripts/package.py` 的依赖归属和 `scripts/package_test.py` 的源码包断言。桌面回归的源码副本与发行源码包使用同一份 SDK 清单。

### 修改便笺

```mermaid
flowchart LR
    A["在线查询"] --> B["桌面端传输"]
    B --> C["SDK 校验响应"]
    D["本地 JSON"] --> E["备份校验与去重"]
    C --> F["核对游戏和角色"]
    E --> F
    F --> G["SDK 解析 DailyNote"]
    G --> H["ninix-records 生成快照"]
    H --> I["当前角色缓存"]
    I --> J["首页便笺"]
    I --> K["米游社工具箱"]
    I --> L["竖版战绩"]
```

1. 在 SDK 的 `src/records/notes.rs` 中把服务端字段转为 `DailyNote`。解析入口接收 `data` 对象。用 `Option` 区分缺失和零值，确认新字段适用的游戏。
2. 在 `crates/records/src/parse/notes.rs` 决定怎样生成指标和任务。在线返回和备份都先经过 `parse::snapshot` 校验角色，再生成同一种报告。战绩备份由 `backup.rs` 按查询键去重，不注入在线角色列表。
3. `crates/app/src/ui/battle.rs` 调度后台查询。`Role::fresh` 判断缓存是否有效。主页和工具箱共享同一角色的快照，竖版窗口也读取它。回写前核对账号代号、角色和当前查询，切页不应将响应送给新角色。
4. `ui/battle/toolbox/daily.rs` 处理摘要与弹层，`daily/cards.rs` 绘制详情。检查体力缺失、长文本和五位数上限，并在 `scripts/layout_test.py` 的窄窗口样例中复现。

星穹铁道的 `period_score` 和 `period_max_score` 对应共享周期积分。`rogue_tourn_weekly_*` 反映差分宇宙的额外拟合值，不能当作周期积分或解锁条件。合并前不同玩法各自结算的旧快照可能缺少共享数据。保留其余便笺信息，不推算积分。

### 修改其他功能

| 任务 | 需要一起检查的代码 |
| --- | --- |
| 首次进入主页 | `main.rs` 接收欢迎页交接。`store/discovery.rs` 负责有界扫描，`ui/discovery.rs` 管理勾选与取消，`files.rs` 统一处理确认入库。在临时程序副本旁的 `Games` 里放置虚构主程序做离线检查，验证跳过、选择与重启 |
| 切换游戏或修改首页 | `ui/home.rs`、`ui/switcher.rs`、`ui/navigation.rs`、`ui/layout.rs`、`actions.rs`。头像栏和底栏网格只列游戏库中的安装，只有首页「＋」菜单可预览未添加的游戏 |
| 窗口与标题栏 | `fixed_window.rs` 管理主窗口和欢迎页的逻辑尺寸、显示器工作区与 DPI。非首页的标题栏在 `ui.rs` 中独立绘制，避免 GPUI 复用视频前景时丢失原生命中区域。关闭到托盘由 `tray.rs` 处理 |
| 界面动效 | `ui/motion.rs` 定义入场和弹簧动画，`ui/components/controls.rs` 提供按钮悬停效果。动画 ID 随内容稳定，系统关闭动画时直接显示终态 |
| 设置界面 | `ui/components/preferences.rs` 提供共用控件，以及游戏设置和下载设置的弹窗与标题栏。下载设置从全局设置和任务列表进入，使用 `ui/downloads/tuning.rs` 中的同一份草稿逻辑。游戏设置的基本信息与资源管理在 `ui/game_settings/view.rs`，启动和画面表单在 `ui/game_settings/options/form.rs`，由 `ui/game_settings/options.rs` 统一管理草稿和保存 |
| 背景与视频 | `feed.rs` 缓存官方分组，`media.rs` 管理选择和播放，`media/transition.rs` 在切换游戏时保留上一帧并负责释放纹理，`video.rs` 负责解码，`ui/backgrounds.rs` 展示预览 |
| 读写记录 | `files.rs` 处理本地导入，`ui/wish/` 处理同步，`core` 负责合并，`storage` 负责事务。用不同游戏、UID 和卡池验证隔离 |
| 抽卡页面 | `ui/gacha/scope.rs` 在后台核对支持抽卡的主程序是否存在，按安装和 UID 加载账号。`ui/switcher.rs` 的底栏与网格共用筛选后的游戏库下标。没有匹配安装时不读取或更新其他游戏的记录。`timeline.rs` 构建记录索引，`dashboard.rs` 绘制单池分析，`cards.rs` 负责卡池对比和共用的稀有度筛选与虚拟列表 |
| 米游社签到 | SDK 的 `src/checkin.rs` 负责国服活动、会话筛选和先查后签。桌面端 `ui/battle/checkin.rs` 按账号、游戏、区服、UID 和北京时间日期检查请求，`checkin/view.rs` 显示累计奖励。离开页面使待发送的请求失效。仅用模拟传输测试提交，不把签到状态写入战绩备份 |
| 游戏库排序与定位 | `ui/library.rs` 和 `ui/library/location.rs` 负责排序、后台核对与预览，`store.rs` 排队保存。`store/relocate.rs` 在数据库提交前暂存新旧路径的设置，启动时依据数据库状态恢复。`storage/src/library.rs` 在同一事务中迁移游玩明细，避免删除旧路径触发级联丢失。定位前用 `store/process.rs` 核对同名进程的实际路径。`game-channels.json` 记录最近一次识别的区服，随数据目录迁移 |
| 数据目录或表结构 | `crates/storage/src/schema.sql`、数据库版本识别、恢复校验、`scripts/storage_fixture.py` 和 `crates/app/src/profile.rs` |
| 游戏进程与计时 | `play.rs` 在主窗口初始化后定期检查尚未启动或计时的安装。`store/process.rs` 在后台用一次快照按名称筛选，在当前 Windows 会话核对完整路径并保留进程句柄。`store.rs` 用安装路径、PID 和进程创建时间生成会话 ID。接管前复查游戏库和进程状态，恢复同一会话时从累计基数扣除已保存的秒数，再叠加实时会话 |
| 游玩统计 | `storage/src/library.rs` 以路径键读取 `play_sessions`。`ui/playtime.rs` 等待保存完成后在后台汇总，回写前核对弹窗、请求和安装路径。实时会话按 ID 排除已有快照，再叠加本次时长。`play/history.rs` 用本地日期和整点起始时间分日，周一换周 |
| 下载协议 | `crates/installer/src/main.rs`、`crates/app/src/download.rs` 和 `crates/app/src/ui/downloads.rs`。两个进程通过标准输入输出逐行交换 JSON。首页正式更新、预下载卡片和按安装目录缓存的检查结果在 `ui/downloads/preload.rs`，任务标识和目录冲突检查在 `ui/downloads/tasks.rs`。每个任务独占一组安装器管道。预下载的 `info.bytes` 为去重后的补丁总量，`info.disk` 为扣除已缓存整包后的空间估算。进度中的 `written` 为本次安装进程已写入的资源字节数，不用压缩传输量抵扣安装大小。安装器预检发现空间不足时，错误响应的可选字段 `required` 表示所需可用字节数，已含临时空间 |
| SDK | 在涉及的 SDK 仓库运行 `cargo test --locked`。米哈游 SDK 另测 `cargo test --locked --no-default-features --features uigf`。再验证主项目，发布时先提供匹配的 SDK 版本 |

《鸣潮》在 `crates/installer/src/kuro.rs` 分派 `wuwa_cn` 和 `wuwa_global`，支持 `info`、`install`、`update`，语音字段为 0。新安装选 HD，更新读取已有分级。安装器校验官方文件索引并按路径去重，复用 `assets.rs` 的分段续传和原子替换，所有文件校验通过后才写 `launcherDownloadConfig.json`。首页的公告、背景和图标在 `feed.rs` 读取，图片模式和仅用缓存模式沿用 `media.rs` 的视频下载限制。

米哈游游戏的 `info` 和 `repairinfo` 只查版本，不落任务。后者允许主程序缺失，跳过预下载估算。`repair` 必须匹配正式版，按原目录和语音进行全量校验，复用安装任务的暂停、进度保存和重试逻辑。返回 `done.repaired` 表示重建的主清单文件数，不含附加包。修复跳过补丁与过期文件清理。

安装器在游戏目录持有临时锁 `.ninix-lock`。新安装用 `.ninix-install` 记录续传信息。已有安装在正式更新或修复时，先在 `.ninix-update` 中写入目标版本，再合并补丁或校验文件。文件替换、附加包处理和版本配置写入全部成功后才清除标记。预下载和独立插件任务不改变这些标记。启动线程在申请登录票据前和启动前核对目录状态，移除任务、切换数据目录或重启都不会解除保护。

迁移由 `ui/library/migration.rs` 管理。后台按 `catalog::install_root` 统计安装内的文件，确认后复查任务、目录快照和目标磁盘空间。`store/migration/copy.rs` 取得安装锁，独占新建目标，逐文件复制并回读校验 SHA-256。保留两端的文件句柄，回到界面线程核对弹窗与路径后复用重新定位事务。首次迁移在提交前取消或失败只清理副本，提交后只清理已核对的原件和空目录，清理失败保留新路径。

全局存储空间按盘符汇总。后台逐份调用 `Target::storage` 与 `preview_cleanup`，只保留占用摘要和清理计划。离开或刷新后丢弃旧扫描结果。批量清理绑定确认时的路径、类别和计划，逐份复查运行状态、下载任务和相册。清理失败单独报告，继续处理其余目录。磁盘已用比例包含其他应用和系统文件，游戏占用按逻辑文件大小统计。

游戏资源清理由 `ui/library/migration/cleanup.rs` 调度。`store/cleanup.rs` 在本地检查补丁和分块的编号、文件头或校验值，只识别安装器规定的续传文件名。非空的 `predownload` 记录会保护 `ldiff` 和 `chunk`，除非可确认目标版本已安装。确认后重新读取相册、检查任务、获取安装锁并重新扫描。先核对整份计划和所选文件的句柄，再按句柄逐个删除，不递归删除目录。新增缓存命名规则时同步检查 `installer/src/assets.rs` 和清理用例。

`store/migration/journal.rs` 在 `data/migrations` 按原主程序路径保存迁移记录。重启后进入存储管理，按卷和文件标识核对安装根目录、未完成标记和副本。恢复与清理共用相同检查，按原目录枚举文件并比对已有前缀。恢复中途取消保留记录，遇到未登记或变化的内容停止。忽略记录不改动游戏文件。

原神、星铁和绝区零的独立语音包使用 `voiceinfo` 查询、`voiceadd` 安装和 `voiceremove` 卸载。查询按官方语音清单统计本地文件大小。写操作的 `audio` 只选一位，`target` 绑定正式版本、原语音组合和清单摘要。`installer/src/assets/voice.rs` 复用安装锁、分块续传和进度协议。安装时补齐缺少的共享文件，卸载时保留其他清单共用的路径。卸载前锁定并核对所有待删文件，在首次删除前写入 `.ninix-update`，提交语音记录后解除保护。

卸载由桌面端离线执行。`ui/library/removal.rs` 按主程序路径绑定确认框，预览和确认时都检查运行状态、重叠下载任务与相册配置。`store/uninstall.rs` 在确认后取得同一把安装锁，重新核对文件路径、大小和时间，固定各层目录并独占主程序。只清理已识别的顶层文件、对应的 `*_Data`、`chunk`、`ldiff` 和 `.ninix-parts`，跳过截图与自定义相册。先删资源，最后删主程序和配置。成功后才复用移除条目的逻辑。普通移除不会调用文件清理。

首页的 `info.plugin_update` 仅在本地与正式版相同时检查，插件接口异常不影响本体版本。`plugininfo` 只读检查，返回待更新列表、总量和 `plugin_target`。`plugin` 启动和续传时重算游戏版本与插件清单摘要，不依赖游戏补丁、语音和预下载接口。`crates/installer/src/packages/plugins.rs` 复用官方附加包下载、解压和文件校验，暂存目录通过验证后才替换文件。独立更新遇到写入失败或暂停时撤回已替换的文件，无法还原时保留原件并提示路径。安装器忽略插件命令和 DXSETUP。新增下载操作时要同时核对两端的查询判断、任务恢复、备份校验与首页入口。

《原神》的自动检查开关保存在 `settings.json` 的 `hot_update_checks` 中，以主程序路径为键。未记录偏好时默认开启，手动关闭保存 `false`，移除安装时清除该键。开启后首页和「更新与预下载」的 `info` 请求带上 `check_hot: true`。安装器仅在游戏未运行、主版本一致且没有待更新插件时调用 `hot::check`，只读比对资源清单、下载偏好、补丁和版本标记。`hot_update` 表示有可用热更新，`hot_check_failed` 表示检查失败，不影响其他版本信息。用户确认后才创建 `hot` 任务，获取安装锁后重新检查并同步。正式更新、插件更新和热更新完成后清除该目录的检查结果，首页下次刷新时重新查询。

`login/passport.rs` 参考 [Starward 0.19.6 的 HypLoginWindow](https://github.com/Scighost/Starward/blob/0.19.6/src/Starward/Features/Passport/HypLoginWindow.xaml.cs)，在 WebView2 的独立 InPrivate 窗口内加载国服 HYP 登录组件。`login/passport/assets.rs` 固定 NuGet 包版本和五个静态文件的 SHA-256。落盘前和读取缓存后均校验，升级组件时同步检查资源列表、摘要及宿主回调。

`login/passport.js` 只在登录主页面提供宿主接口。通行证主动调用 `sendBetaLoginCredential` 后，宿主核对当前窗口和消息来源。SDK 的 `launch::PassportLogin` 核验账号 ID、MID 和 SToken，按 [PassportService](https://github.com/Scighost/Starward/blob/0.19.6/src/Starward/Features/Passport/PassportService.cs) 的顺序换取 LToken 和 CookieToken。两种会话分别保存在 `records::Session` 中。`ui/battle/profile.rs` 查询绑定角色，回写前核对账号、游戏和联网状态。不得记录授权回调、接口原文或启动参数。

账号选择在 `ui/game_settings/options/form.rs`，可选范围由 `store/relocate.rs` 后台读取的渠道配置决定。启动线程读取每份安装的偏好后，`ui/battle/profile.rs` 按固定 ID 或当前账号选取会话。已识别的国服官服开启游戏登录且缺少授权时停止启动。签名、产品信息和渠道校验通过后才可申请票据。验证与签发优先使用同一份已注册的设备 ID 和指纹。通行证签发接口的 `game_biz` 使用 `LauncherGame::id()`，安装渠道和角色查询仍用业务标识。刷新时核对账号、原会话和授权有效状态，保留当前账号和角色选择。

数据库版本 6 新增队列顺序、继续标记和预计占用。旧任务按原顺序迁移，默认暂停。版本 5 为下载任务增加 `voiceadd` 和 `voiceremove` 操作，保留版本 4 的 `plugin`、版本 3 的 `repair` 和版本 2 的安装目录任务键。打开旧库时先备份到 `data/backups`，再在事务内迁移。恢复旧备份时在临时库中转换。`crates/storage/src/v1_downloads.sql` 至 `v5_downloads.sql` 用于校验旧备份，修改当前表时保留原始定义。

### 桌面入口和程序更新

- `--launch` 只接受一个非零的 32 个十六进制字符组成的安装标识。它保存在每份安装的加密启动设置中，重置偏好时保留，移除安装时清除。后台匹配游戏库后，启动线程再次核对标识及正在运行的程序路径。路径导入与启动请求分开处理。
- `session.lock` 仍是独占依据。已占用时，根据规范化数据目录的摘要查找同一桌面的主窗口。`WM_COPYDATA` 只传固定长度的标识，零值用于唤醒。接收端通过异步队列交给 GPUI，发送超时不重试。
- Windows 安装包从临时目录运行自带的 `NinixSetup.exe`，使用启动器的 GPUI 和内置资源，不加载用户配置。确认更新后，按主窗口所属进程的完整映像路径匹配目标目录，也能找到托盘窗口。仅在用户选择「关闭并更新」后发送带标记的 `WM_CLOSE`。启动器检查任务、保存游戏库后退出，等待超时不强制终止。确认文件可写后由同一份 NSIS 安装包执行 `/S`，再次检查目录和两个程序文件。直接调用 `/S` 不请求关闭启动器。
- 启动器通过 WinHTTP 获取 [官网更新清单](https://ninix.zhenxin.me/updates.json)，失败时查询 GitHub Releases 前 30 条记录。跳过草稿和无效标签，按 `semver` 优先级从高到低排列比当前版本新的记录，忽略构建元数据。
- `settings.json` 的 `include_prereleases` 默认关闭。GitHub 标记为预发布或版本号带预发布后缀时，仅在开启后提示。切换开关会从同一批结果重新选择版本，标题栏、弹窗和下载链接共用所选结果。`skip_update_check` 单独控制启动时自动检查，手动检查同样受离线设置限制。
- 点击「更新并重启」才下载便携 ZIP 和同名 `.sig`。下载地址由固定域名和已解析的版本生成。官网不可用时请求 GitHub 附件，只允许无凭据的公开附件跳转一次到 `release-assets.githubusercontent.com`。下载后验证大小、SHA-256 和内置公钥的 SSH 签名，再解压到同卷临时目录。两种发行方式共用 `self_update.rs` 中的文件清单，变更便携包内容时须同步维护兼容性。
- 替换前复查任务并保存游戏库。依次将旧文件移入暂存目录、安装新文件，最后更新主程序。失败时逆序回滚。新进程等旧进程退出再清理备份、打开数据目录。安装版仅在卸载项路径匹配时刷新版本号。

### 后台自动检查与通知中心

`media.rs` 的常驻时钟在判断首页可见性前调用 `check_preload`。`ui/downloads/preload.rs` 按安装目录共享在途查询和上次检查时间，优先选中安装，最多同时检查 3 份。手动检查会取消未完成的自动查询。回写前核对管道实例、安装路径、运行状态、热更新开关和联网设置。自动检查使用只读的 `Op::Info`，不占用下载队列。

`settings.json` 中的 `game_check_hours` 默认 6，支持 1、3、6、12，0 表示关闭。`mute_game_notifications` 只控制 Windows 横幅。`game_updates` 保存各安装的开关与每种更新的最近版本、区服、时间和已读状态。已完成的版本留作去重，迁移和重新定位沿用 `store/relocate.rs` 的恢复流程。鸣潮的客户端与外壳共用外壳路径作为键。

`ui/downloads/alerts.rs` 将 3 秒内的提醒合并为一条托盘通知。`tray.rs` 通过 `NIN_BALLOONUSERCLICK` 处理点击，转交 `Request::GameUpdates`，由主线程打开更新中心。自动检查与应用自身的更新检查相互独立。

### 游戏更新中心

`ui/downloads/center.rs` 按产品和规范化安装目录去重，同时最多发起 3 份检查。`Control::inspect_job` 只接受已安装游戏的查询，不持有任务数据库。插件更新另查 `PluginInfo` 获取目标标识。主版本、插件和热更新按首页顺序选择，预下载独立勾选。停止、刷新或关闭窗口会取消未完成的查询。回调按检查实例和安装路径核对，只把有效版本结果写回首页缓存。

确认时按游戏库顺序逐份复查安装和运行状态。单项与批量操作共用 `queue::confirmed` 和 `Downloads::enqueue`，通过原有任务队列限制并行数量、复查空间和保护目录。检查失败、已暂停的任务和无需更新的安装不会加入新任务。

### 下载队列与磁盘空间

确认下载后先写入 `download_tasks`，再按 `position` 顺序调度。`queued` 区分上次参与调度和手动暂停的任务。重启或切换到离线模式时保留队列，用户继续后才启动安装进程。进度按目录写入，排序和批量暂停用单独的事务更新调度字段。目录冲突、游戏运行状态和语音限制在入队和启动前各查一次。

`queue.rs` 在后台读取本地磁盘可用空间。只使用最新一轮结果，先扣除同盘运行中和正在暂停的任务，再依次为本轮新任务预留空间。预下载按剩余分块计算，新安装和语音下载按资源大小扣除已写入字节。无法预估时同盘串行。空间不足或磁盘不可用时每 15 秒复查。这里的预留只用于调度，不会提前创建占位文件。

### 多任务共享下载额度

下载设置保存在 `settings.json` 的 `downloads` 下。`parallel` 为并行任务上限（1 至 6，默认 2）。`limit_kib` 表示所有任务合计的 KiB/s，0 表示不限速。`threads` 为每个任务的工作线程数，0 表示自动，手动设置优先于环境变量。`day_start` 单独存储本地日界线小时。

首行任务增加 `threads` 和 `metered`，默认分别为 0 和 false。由主程序启动的实际传输开启 `metered`，后台探测与清单查询不申请额度。安装器仍接受独立发出的旧格式请求。两端应配套发布。

- `installer/src/bandwidth.rs` 让每个进程的所有线程共用余额，余额用完后通过标准输出发送 `{"kind":"budget"}`。每个进程最多有一个未决请求。
- `app/src/download/bandwidth.rs` 让各任务按申请顺序共用同一时间表，通过标准输入返回字节额度，例如 `{"grant":65536}`，单次最多 512 KiB。限速时每次以约 20 毫秒的传输量为上限。校验、解压或暂停时停止申请，其他任务可使用空出的额度。修改限速会唤醒等待中的线程，已经发出的余额仍可使用。
- `installer/src/network.rs` 按实际接收的数据消耗额度，续传偏移不重复计费。`pause` 或控制管道断开会中断传输。恢复时使用最新的线程设置。

## 本地验证

日常改动从最小范围开始。只改文档时检查链接和 `git diff --check` 即可。只调战绩解析时运行 `cargo test -p ninix-records --locked`。只调界面时先用 `cargo clippy -p ninix --all-targets --locked -- -D warnings` 检查，再用 `cargo build --release --locked -p ninix` 构建一次，选择下方对应的桌面脚本。涉及安装器时用 `cargo build --release --locked -p ninix -p ninix-install` 一起构建。

跨 crate 改动或发行前在主仓库根目录检查整个工作区。默认编译并行度见 `.cargo/config.toml`。

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked
```

手动测试请使用[独立的数据目录](usage.md#独立体验演示账号)。要复现首次启动，另建临时目录，复制两个可执行文件后在没有 `NINIX_DATA_DIR` 的环境中运行。回归脚本会自行准备临时目录。`sync_test.py` 等脚本会替换临时源码中的特定代码片段，移动文件或改签名时同步检查脚本定位。

## 桌面回归

默认测试使用本地样例，依赖在线服务或本地视频的用例单独标为忽略。桌面回归需 Python 3.11 或更新版本、Pillow、100% 的系统缩放及可容纳 1280 × 720 内容区的桌面。先构建 Release，再从仓库根目录运行相应脚本。

| 目的 | 命令或脚本 |
| --- | --- |
| 模拟登录、签到验证与防重复提交、增量同步、换号、续期和取消 | `python scripts/sync_test.py` 在 `target` 中编译独立副本，用模拟响应替换在线请求，检查网页登录取消、回调、会话交换和战绩账号校验。签到用例检查状态返回空区服时，查询和提交仍使用当前角色的 UID 和区服 |
| 快捷方式与版本检查 | `python scripts/launcher_test.py` 用隔离的模拟安装验证启动、转交、唤醒、下载冲突、移除更新任务后的启动保护、暂停预下载、失效链接和防重复。加 `--probe` 编译临时副本，在临时桌面生成真实链接，模拟发行页查询和跳转，验证离线、自动检查、测试版开关、重启后偏好和下载地址 |
| 数据目录与备份 | `python scripts/storage_test.py --portable-only` 在临时副本中显式选择「程序目录」，检查首次启动、重启、重复导入、数据库备份和缓存上限。去掉参数可测试恢复和迁移，使用第三方文件选择器时可加 `--mock-dialogs` 模拟路径选择 |
| Windows 安装包 | `python scripts/setup_test.py` 需要 NSIS 3，使用独立应用标识、临时目录和离线数据验证安装、取消更新、托盘退出、静默保护和同名便携版隔离 |
| 游玩统计与下载设置 | `python scripts/playtime_test.py` 验证三个时间范围、每日起点、外部启动、重开后续计、托盘检测、同名安装隔离，以及下载设置的预设、小数输入、错误纠正、保存和取消 |
| 后台检查与通知 | `python scripts/notifications_test.py` 模拟安装器并向隔离窗口发送托盘回调，验证隐藏窗口时检查全库、重启去重、已读、周期、按安装开关、取消与离线。测试关闭系统横幅 |
| 游戏更新中心 | `python scripts/update_center_test.py` 使用模拟安装器检查离线、并行上限、停止与关闭、重新检查、同名区服、鸣潮双入口、插件与热更新、已有任务隔离、分批确认和首项失败后继续下载。单元测试用 `cargo test --locked -p ninix ui::downloads::center::tests` |
| 下载队列 | `python scripts/download_queue_test.py` 用隔离副本和模拟安装器检查排序、重启、并行上限、手动暂停、自动补位和空间不足。调度单测覆盖同盘预留、跨盘独立和暂停期间的名额 |
| 多任务限速 | `python scripts/download_limit_test.py` 从任务列表打开下载设置，用两个模拟安装进程测量共享额度，覆盖动态调速、暂停让出带宽、恢复时应用新线程数。可用 `--exe` 指定离线测试副本，不会获取真实游戏资源 |
| 首页下载 | `python scripts/home_download_test.py` 在临时副本中使用模拟安装组件，检查首页安装、跨游戏切换、暂停续传、完成入库、正式更新、修复确认、插件检查与重启续传，以及热更新开关、首页提示、确认下载和完成后复查。加 `--kuro` 检查鸣潮安装确认、完成入库和后续更新 |
| 安装组件 | `python scripts/installer_test.py` 检查目录和渠道保护，追加 `--online` 检查五款游戏的国服和海外服清单、已安装版本及预约状态，追加 `--transfer` 在临时目录校验真实分块，暂停后重新打开并续传。`python scripts/installer_test.py --kuro` 检查鸣潮两区服的资源清单和模拟旧版本，可加 `--transfer` 测试国服暂停与续传 |
| 正式清单与热更新 | `cargo test -p ninix-install --locked -- --ignored --test-threads=1` 联网解析五款国服游戏的清单和可用补丁，查询原神资源版本，不写入游戏目录 |
| 过往游戏资源 | `python scripts/resources_test.py` 在临时目录离线检查动画筛选、二次确认、移除和小窗口待恢复列表。国服正在运行时可加 `--global-server` 改用国际服样本。单独执行 `cargo test -p ninix cutscenes::tests::restore_in_disposable_install -- --ignored` 可联网验证 7.3.0 版动画恢复，需服务器仍提供此版本 |
| 游戏库排序和重新定位 | `python scripts/library_test.py` 使用两份同名模拟安装和隔离目录，检查换盘、区服、取消、确认和重启，再从首页定位模拟的《鸣潮》并验证截图相册。系统对话框不兼容时加 `--mock-dialogs`，只在临时源码副本中替换选择器返回路径 |
| 全局存储空间 | `python scripts/disk_space_test.py` 使用临时安装检查磁盘筛选、清理范围、确认前返回、同名安装隔离、文件变化后继续处理及刷新重试。`cargo test --locked -p ninix library::space::tests` 检查排序、容量和清理范围 |
| 游戏资源清理 | `python scripts/resource_cleanup_test.py` 离线检查分类选择、二次确认、预下载与相册保护。`cargo test --locked -p ninix store::cleanup::tests` 验证文件身份和安装锁，测试目录需支持硬链接和附加数据流 |
| 中断恢复与语音包 | `python scripts/storage_management_test.py` 使用临时迁移记录和模拟安装器检查忽略记录、清理副本、迁移续传、语音操作确认与暂停后重启续传。`cargo test --locked -p ninix-install tests::voice` 使用离线清单验证文件增减与保护 |
| 存储管理和迁移 | `python scripts/migration_test.py` 检查分类占用、暂停任务、取消、联接点、迁移和重启，工作区和临时目录分属不同盘符时覆盖跨盘复制。系统选择器不兼容时加 `--mock-dialogs`。路径冲突、提交失败和《鸣潮》双入口用 `cargo test --locked -p ninix store::migration` |
| 移除和卸载 | `python scripts/uninstall_test.py` 用两份同名模拟安装检查暂停任务拦截、取消、截图保护、卸载和仅移除。文件占用与目录校验用 `cargo test --locked -p ninix store::uninstall` |
| 游戏设置与托盘 | `python scripts/game_settings_test.py` 使用虚构主程序验证偏好、重启、启动参数、后台计时和托盘操作。在小窗口展开自定义分辨率与 HDR 亮度，检查关闭时丢弃草稿，不改真实游戏设置 |
| 启动与计时 | `python scripts/launch_test.py`，使用临时编译的测试进程。加 `--pulls 50000` 可测量大记录库下点击启动后 600 毫秒内的最大窗口消息延迟 |
| 按安装选择账号 | `python scripts/install_account_test.py` 用两份同名游戏和两个模拟账号核对独立绑定、重启恢复、取消绑定和账号文件隔离 |
| 账号与记录隔离 | `python scripts/profile_test.py` 检查账号切换、游戏登录开关、取消添加账号、重启恢复和退出。`python scripts/gacha_scope_test.py` 检查跨游戏重号、失效路径、底栏与网格筛选、空库保留备份，以及小窗口中的多池翻页、未知稀有度筛选和返回单池分析。`storage_fixture.gacha_games` 在临时目录创建模拟主程序 |
| 战绩窗口 | `cargo test --locked -p ninix -- --ignored login::tests::empty_webview login::passport::tests:: login::records::tests::records_profiles_isolate login::bridge::tests::record_callbacks --test-threads=1`，联网检查通行证登录表单和三款游戏的访客页，并用独立的本地会话检查登录、角色信息和授权范围 |
| 战绩设备注册 | 运行 `cargo test --locked -p ninix -- --ignored login::device::tests::profile_registers_with_official_service`，用临时配置向米游社注册，不读取本机账号 |
| 公开签到日历 | `cargo test --locked -p ninix -- --ignored ui::battle::checkin::tests::public_calendars`，只读取三款游戏的本月公开奖励，不带凭据，不提交签到 |
| 战绩窗口离线回归 | `cargo test --locked -p ninix -- --ignored login::window:: login::records:: login::bridge:: --test-threads=1`，验证预热、分享整页截图、网页回调和账号隔离 |
| 首页与导航布局 | `python scripts/layout_test.py`，检查控件位置、选中状态、跨厂商预览与小窗口布局。窗口操作工具在 `scripts/window_test.py` |
| 首页游戏排序 | `python scripts/rail_sort_test.py`，采集模拟头像的让位和回落帧，按 Windows 动画设置检查过渡与最终位置。验证抓取点、序号提示、松手前不写库、同名安装、取消、跨页排序和重启 |
| 动效 | `python scripts/motion_test.py` 检查中间帧和静止状态，按当前 Windows 动画开关选择断言。需要逐帧查看时加 `--frames` |
| 页面或主题 | 业务页面用 `python scripts/pages_test.py`，覆盖抽卡页切池、切换稀有度、卡池对比和带入保底规划。主题配色用 `python scripts/theme_test.py` |
| 官方背景 | `python scripts/media_test.py --preview-only` 联网检查空库首次播放、背景切换和离线重启。去掉参数可继续验证多游戏切换、视频播放和缓存复用。`python scripts/media_test.py --kuro` 验证鸣潮公告、图标、图片模式、视频播放与离线重启 |
| 视频连续性 | `python scripts/continuity_test.py` 使用 FFmpeg 生成测试视频 |
| 固定窗口与标题栏 | `python scripts/titlebar_test.py` 用 FFmpeg 生成视频，跨帧检查各页标题栏命中，并验证禁止最大化、最小化、退出与托盘恢复。首页模拟鼠标移入关闭按钮和内容区后回到拖动区。仅当命中异常且系统光标在查询期间移动时补采一次。其他布局测试可用 `SetWindowPos` 主动模拟不同尺寸 |
| 显示器缩放 | `cargo test --locked -p ninix -- --ignored fixed_window::tests::dpi_changes_keep_the_same_viewport --test-threads=1` 在独立窗口中模拟 125%、150%、200% 和 100% 的 DPI 切换，检查 GPUI 的逻辑尺寸，不修改系统设置 |
| 离线性能对比 | `python scripts/perf_test.py --feed target/media-qa-xxxx/cache/official-feed`，传入上一步媒体测试生成的缓存。可用 `--exe` 切换版本，`--repeat` 指定轮数，`--max-private-mib` 设置本机视频首页的私有工作集上限 |

性能脚本在独立目录复制媒体缓存，只测 Ninix 主进程。默认比较三轮静态首页、视频首页、相册和最小化状态，分别输出私有工作集、私有提交量、占用的 CPU 核心数，以及窗口处理空消息的第 95 百分位延迟。空消息耗时不含渲染和屏幕刷新。跨版本比较时请保持视频、屏幕缩放、显卡设置一致。

### 内置插画和图标

图像和图标随源码提供。重建资源时需安装 Pillow 和 NumPy。

- 银狼插画位于 `crates/app/assets/images/default_poster.jpg`。替换后运行 `python scripts/gen_art.py`，按原图比例更新 `default_ambient.jpg`。若主体位置改变，同时检查 `ui/welcome/view.rs` 的取景和窄窗口下的文字对比度。
- 单独重绘「暮色列车」及其模糊背景时运行 `python scripts/gen_art.py --sunset`。
- 运行 `python scripts/gen_icon.py` 重建图标。更新 README 的标志时，将生成的 `target/brand/Ninix.svg` 复制到 `docs/images/ninix.svg`。
- README 的首页截图位于 `docs/images/home.png`。替换时同步更新图片说明，检查画面中是否包含 UID、账号名或本机路径。

## 打包

先同步工作区版本、锁文件和 `NOTICE`，按[本地验证](#本地验证)构建整个工作区。打包需要 NSIS 3（已验证 3.13）。脚本依次查找环境变量 `MAKENSIS` 指定的可执行文件、`PATH` 中的 `makensis.exe` 和仓库内的 `target/tools/nsis/Bin/makensis.exe`。

1. 运行 `python scripts/package_test.py`，在临时目录检查版本不符、旧文件混入、便携数据保留、源码完整性和校验失败。安装测试使用独立的应用标识、开始菜单快捷方式和当前用户卸载项，覆盖中文路径、文件占用、升级、卸载和重装。
2. 运行 `python scripts/package.py`，离线增量构建并核对两个程序的 Windows x64 架构、用途和完整版本号。脚本用同一份文件清单生成便携 ZIP 和 `scripts/setup.nsi` 所需的安装、卸载指令，随后生成安装版 EXE 和配套源码 ZIP。
3. 在 `dist` 中检查 `-setup-x64.exe`、`-windows-x64.zip` 和 `-source.zip`。脚本复核三个发行文件和便携目录内两个程序的 SHA-256，最后更新 `SHA256SUMS.txt`。分发程序时请一并提供对应源码和许可声明。

安装版和便携版不包含 `samples/`。配套源码包保留 `ninix/samples/`，供 Rust 测试和桌面回归使用。部分测试在编译时就会读取示例文件。

打包脚本只收集明确列出的文件。增加随包文档时更新 `scripts/package.py` 的 `common`，增加示例时更新同一脚本的 `samples` 清单，增加 SDK 文件类型时更新 `scripts/workspace.py`。核对压缩包中的两个程序、源码相对路径、许可证和校验清单，排除本地设置、账号、媒体缓存和回归截图。

### 发布自更新和静态官网

1. 在 `dist` 准备本版纯文本更新说明。使用与 `self_update.rs` 公钥匹配的发布密钥，对最终便携 ZIP 执行 `ssh-keygen -Y sign -f "$env:NINIX_SIGNING_KEY" -n ninix-release dist/Ninix-0.1.0-windows-x64.zip`。环境变量指定密钥路径，私钥不随项目分发。重新打包后需要重新签名。
2. 官网构建使用 Python 的 `Markdown` 包。运行 `python scripts/site.py 0.1.0 dist/notes.txt --previous dist/previous.json`，按实际版本和文件名调整参数。`--previous` 指向上一版的 `updates.json`，首次部署可省略。脚本检查摘要和签名，在 `target/site/0.1.0` 生成官网、使用指南、清单和下载目录。官网主题偏好仅存于浏览器。
3. 保留历史下载目录，先上传 `releases/v0.1.0/`，确认 HTTPS 可读。运行 `python scripts/launcher_test.py --probe`，再用 `python scripts/self_update_test.py target/site/0.1.0/updates.json` 验证真实更新。后者用临时副本模拟低版本，读取准备上线的清单，联网获取签名包并检查重启、文件和模拟数据。
4. GitHub 发行附件包括安装版、便携 ZIP、对应的 `.sig`、源码包和 `SHA256SUMS.txt`。核对两处文件一致后再切换官网和更新清单。清单是 JSON 数组，沿用 GitHub 的 `tag_name`、`draft`、`prerelease`、`body` 和 `assets`，每个附件提供 `name`、`size` 和带 `sha256:` 前缀的 `digest`。
5. 发布后执行 `cargo test -p ninix --locked self_update::tests::published_packages_match -- --ignored`，通过启动器的 WinHTTP 客户端从官网和 GitHub 分别下载便携包及签名，验证两条下载线路。该测试不安装更新。
