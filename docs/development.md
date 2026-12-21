# 开发与回归验证

[返回首页](../README.md) · [构建环境](../README.md#从源码构建) · [用户操作](usage.md)

## 代码怎么找

从 `ninix` 根目录打开工作区。旁边的 `ninix-hoyo-sdk` 是独立仓库。主程序和安装组件是两个可执行文件，其他 crate 编译进对应程序。

```text
ninix-dev/
├─ ninix-hoyo-sdk/                 服务接口、传输协议、响应字段
│  └─ src/records/                角色识别、便笺解析与测试
└─ ninix/
   ├─ crates/
   │  ├─ app/src/
   │  │  ├─ main.rs               启动、本地目录锁、窗口和页面生命周期
   │  │  ├─ actions.rs            动作分派与跨页面操作
   │  │  ├─ files.rs              文件选择、拖放和导入队列
   │  │  ├─ play.rs               启动游戏、跟踪进程、保存时长
   │  │  ├─ ui/components/        按钮、标签、指针提示
   │  │  ├─ ui/components.rs      布局、文字、图标、毛玻璃、进度条
   │  │  ├─ ui/layout.rs          页面路由、窗口尺寸、背景与浮层
   │  │  ├─ ui/welcome.rs         首次启动、组件检查与主窗口交接
   │  │  ├─ ui/welcome/view.rs    欢迎页布局、目录选择和键盘操作
   │  │  ├─ store/discovery/      Windows 启动器安装记录与常用目录
   │  │  ├─ ui/discovery/         本机游戏选择器视图
   │  │  ├─ ui/home/              公告与轮播
   │  │  └─ ui/battle/            米游社账号、战绩窗口与便笺卡片
   │  ├─ records/src/              查询键、快照、月报、挑战、备份校验
   │  ├─ core/src/                 抽卡、颂愿、保底规则和 UIGF
   │  ├─ storage/src/              SQLite、事务、备份和恢复
   │  └─ installer/src/            版本清单、分块安装、补丁和校验
   ├─ samples/                     虚构账号与离线战绩
   └─ scripts/                     桌面回归、测试库和发行打包
```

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
| 切换游戏或修改首页 | `ui/home.rs`、`ui/switcher.rs`、`ui/navigation.rs`、`ui/layout.rs`、`actions.rs`。预览、滚动和选择游戏有不同的副作用 |
| 界面动效 | `ui/motion.rs` 定义入场和弹簧动画，`ui/components/controls.rs` 提供按钮悬停效果。动画 ID 随内容稳定，系统关闭动画时直接显示终态 |
| 背景与视频 | `feed.rs` 缓存官方分组，`media.rs` 管理选择和播放，`media/transition.rs` 在切换游戏时保留上一帧并负责释放纹理，`video.rs` 负责解码，`ui/backgrounds.rs` 展示预览 |
| 读写记录 | `files.rs` 处理本地导入，`ui/wish/` 处理同步，`core` 负责合并，`storage` 负责事务。用不同游戏、UID 和卡池验证隔离 |
| 数据目录或表结构 | `crates/storage/src/schema.sql`、数据库版本识别、恢复校验、`scripts/storage_fixture.py` 和 `crates/app/src/profile.rs` |
| 下载协议 | `crates/installer/src/main.rs`、`crates/app/src/download.rs` 和 `crates/app/src/ui/downloads.rs`。两个进程通过标准输入输出逐行交换 JSON。首页预下载卡片和按安装目录缓存的检查结果在 `ui/downloads/preload.rs`，任务列表和目录冲突检查在 `ui/downloads/tasks.rs`。每个任务独占一组安装器管道。预下载的 `info.bytes` 为去重后的补丁总量，`info.disk` 为扣除已缓存整包后的空间估算 |
| SDK | 分别检查两个仓库，在 SDK 目录跑 `cargo test --locked` 和 `cargo test --locked --no-default-features --features uigf`。发布时先提供匹配的 SDK 版本 |

数据库版本 2 以安装目录为下载任务键。打开旧库时先备份到 `data/backups`，再在事务内迁移。恢复旧备份时在临时库中转换。`crates/storage/src/v1_downloads.sql` 只用于识别原有表结构，修改当前表时保留此文件。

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
| 模拟登录、历史页倒计时、增量同步、换号、续期和取消 | `python scripts/sync_test.py`，会在 `target` 中编译独立副本，用模拟响应替换在线请求 |
| 数据目录与备份 | `python scripts/storage_test.py --portable-only` 在临时副本中显式选择「程序目录」，检查首次启动、重启、重复导入和备份。去掉参数可测试恢复和迁移，使用第三方文件选择器时可加 `--mock-dialogs` 模拟路径选择 |
| 首页下载 | `python scripts/home_download_test.py` 在临时副本中使用模拟安装组件，检查首页安装、跨游戏切换、暂停续传和完成入库 |
| 安装组件 | `python scripts/installer_test.py` 检查目录和渠道保护，追加 `--online` 检查五款游戏的国服和海外服清单、已安装版本及预约状态，追加 `--transfer` 在临时目录校验真实分块，暂停后重新打开并续传 |
| 正式清单与热更新 | `cargo test -p ninix-install --locked -- --ignored --test-threads=1` 联网解析五款国服游戏的清单和可用补丁，查询原神资源版本，不写入游戏目录 |
| 过往游戏资源 | `python scripts/resources_test.py`，离线操作临时目录内的模拟动画。单独执行 `cargo test -p ninix cutscenes::tests::restore_in_disposable_install -- --ignored` 可联网验证 7.3.0 版动画恢复，需服务器仍提供此版本 |
| 启动与计时 | `python scripts/launch_test.py`，使用临时编译的测试进程。加 `--pulls 50000` 可测量大记录库下点击启动后 600 毫秒内的最大窗口消息延迟 |
| 账号与记录隔离 | `scripts/profile_test.py`、`scripts/gacha_scope_test.py` |
| 战绩窗口 | `cargo test --locked -p ninix -- --ignored login::tests::empty_webview login::records::tests::inprivate_records login::bridge::tests::login_click --test-threads=1`，联网检查三款游戏访客页是否显示登录或绑定提示，并用独立的本地会话检查登录、角色信息和授权范围 |
| 战绩设备注册 | 运行 `cargo test --locked -p ninix -- --ignored login::device::tests::profile_registers_with_official_service`，用临时配置向米游社注册，不读取本机账号 |
| 战绩窗口离线回归 | `cargo test --locked -p ninix -- --ignored login::window:: login::records:: login::bridge:: --test-threads=1`，验证预热、分享整页截图、网页回调和账号隔离 |
| 首页与导航布局 | `python scripts/layout_test.py`，检查控件位置、选中状态和小窗口布局。窗口操作工具在 `scripts/window_test.py` |
| 动效 | `python scripts/motion_test.py` 检查中间帧和静止状态，按当前 Windows 动画开关选择断言。需要逐帧查看时加 `--frames` |
| 页面或主题 | 业务页面用 `python scripts/pages_test.py`，主题配色用 `python scripts/theme_test.py` |
| 官方背景 | `python scripts/media_test.py --preview-only` 联网检查空库首次播放、背景切换和离线重启。去掉参数可继续验证多游戏切换、视频播放和缓存复用 |
| 视频连续性 | `python scripts/continuity_test.py` 使用 FFmpeg 生成测试视频 |
| 离线性能对比 | `python scripts/perf_test.py --feed target/media-qa-xxxx/cache/official-feed`，传入上一步媒体测试生成的缓存。可用 `--exe` 切换版本，`--repeat` 指定轮数，`--max-private-mib` 设置本机视频首页的私有工作集上限 |

性能脚本在独立目录复制媒体缓存，只测 Ninix 主进程。默认比较三轮静态首页、视频首页、相册和最小化状态，分别输出私有工作集、私有提交量、占用的 CPU 核心数，以及窗口处理空消息的第 95 百分位延迟。空消息耗时不含渲染和屏幕刷新。跨版本比较时请保持视频、屏幕缩放、显卡设置一致。

图像和图标已随源码提供。仅在需要重建时安装 Pillow、NumPy 并运行 `scripts/gen_art.py` 和 `scripts/gen_icon.py`。

## 打包

执行 `python scripts/package.py` 会在 `dist` 生成 Windows x64 包、包含两个项目的对应源码包和 SHA-256 校验清单。分发程序时请一并提供对应源码和许可声明。

打包脚本只收集明确列出的文件。增加运行时文档时更新 `scripts/package.py` 的 `common`，增加 SDK 文件类型时更新 `scripts/workspace.py`。核对压缩包中的两个程序、源码相对路径、许可证和校验清单，排除本地设置、账号、媒体缓存和回归截图。
