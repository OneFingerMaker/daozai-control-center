# Daozai Control Center

**把系统控制、图片处理、日常信息和任务进度放进 Windows 灵动岛。**

由 [OneFingerMaker](https://github.com/OneFingerMaker) 维护的 Windows 桌面工具。收起时查看任务与常驻信息，展开后调节系统、处理图片、取用结果。使用 Rust 与 egui 实现，支持屏幕四边停靠。

**[下载测试版](https://github.com/OneFingerMaker/daozai-control-center/releases)** · [功能与使用说明](docs/USAGE.md) · [发布说明](docs/RELEASE_NOTES.md) · [反馈问题](https://github.com/OneFingerMaker/daozai-control-center/issues)

## 当前版本

| 版本 | 已包含的内容 |
| --- | --- |
| [当前测试版：v0.6.75（#9.1）](https://github.com/OneFingerMaker/daozai-control-center/releases/tag/windows-test-9-1) | 新增功能总览、应用通知隐私、通知中心与验证码复制、音乐卡片和封面取色、可选 Windows 11 任务栏模式；保留控制中心、图片任务、性能曲线和原有功能 |
| [上一测试版：v0.6.74（#8.1）](https://github.com/OneFingerMaker/daozai-control-center/releases/tag/windows-test-8-1) | 控制中心、音量、亮度、Wi-Fi、截图录屏、实时性能曲线，以及可排序的工作台与托盘入口、图片编辑与后台任务、液态交互、图片剪贴板、A 股／美股行情、系统内存优化、自定义磨砂配色、30 / 60 / 120 帧设置与兼容渲染最高 60 帧优化 |
| [历史测试版：#4.1](https://github.com/OneFingerMaker/daozai-control-center/releases/tag/windows-test-4-1) | 早期控制中心、系统控制与截图录屏；不包含 v0.6.74 新增的工作台、图片流程和交互模块 |

当前安装版为 `Daozai-Setup-v0.6.75-x64.exe`，免安装版为 `Daozai-v0.6.75-windows-x64.zip`。本次批次为 #9.1，源码 `5a07bcf`，随包提供 `BUILD-INFO.txt` 与 `SHA256SUMS.txt`。Windows 全目标测试、安装升级卸载、诊断及包检查通过，下载后校验通过；硬件、原生任务栏和跨应用效果仍需用户设备验收。完整记录见[发布说明](docs/RELEASE_NOTES.md)。

## v0.6.75 新增：通知、音乐与任务栏体验

参考 [DotIsle 5.2 视频](https://www.bilibili.com/video/BV1Ph1AzUEbi/)与[官方项目](https://github.com/Heiamer/DotIsle)，从现有功能开始逐步改进。本轮增加岛内功能总览，在「设置 → 外观」直接调整展开方式和暂停／恢复，并为收到过 Windows 通知的应用分别设置接收和正文隐私。

以下改动已合入 `main` 并包含于 [v0.6.75 测试包](https://github.com/OneFingerMaker/daozai-control-center/releases/tag/windows-test-9-1)。具体操作见[使用指南](docs/USAGE.md)，阶段与后续方向见[渐进优化说明](docs/DOTISLE_MIGRATION.md)。

第二阶段补齐[通知中心](docs/NOTIFICATION_CENTER.md)：最近 50 条本次运行记录、按来源筛选、已读和详情；系统通知验证码可在弹窗或列表一键复制，遵循应用隐私和本地复制时限。岛内勿扰暂停弹窗和提示音，通知仍进入中心，关闭后不补弹旧提醒。现有邮件验证码、聊天账号和插件操作保持原入口。

第三阶段优化[音乐界面与卡片材质](docs/MUSIC_EXPERIENCE.md)：封面、歌曲信息、歌词和播控分区更清楚；可选专辑封面取色，换图短暂过渡，无图回到中性色。工作台、更多功能与通知卡片共用细边层次和悬停／按压节奏，保留原有操作与皮肤、歌词插件。

第四阶段加入可选的 [Windows 11 任务栏模式](docs/TASKBAR_MODE.md)：歌词／音乐摘要、悬停播控、点击原音乐详情，默认关闭。仅在目标屏幕任务栏有可识别的空白时显示，自动隐藏或位置不可用时收起；原四边停靠与全部功能继续保留。请使用本次测试安装包验证原生任务栏效果。

## 工作台与系统控制

当前测试版中，展开小岛并切换到「工作台」，也可以右键 Windows 托盘中的岛仔图标并选择「打开工作台」。底部滑杆图标的位置跟随已保存的页面顺序。工作台关闭时，托盘入口会打开工作台设置。工作台可以调音量、静音、截图、录屏、查看后台任务和复制最新结果，也提供图片处理、开发任务或 AI 额度、待办、置物架和日程入口。未启用的入口显示「去开启」，点击可前往页面管理。

工作台内选择「系统控制」，可调节音量和亮度、管理 Wi-Fi 或清理内存。历史 #4.1 下载包使用底部滑杆直接打开控制中心。

![本项目工作台预览](docs/images/control-center/workbench-home.png)

| 功能 | 可以做什么 |
| --- | --- |
| 音量 | 点击、拖动或滚轮调节系统总音量，切换静音；音乐页独立音量继续保留 |
| 亮度 | 选择内置屏或支持 DDC/CI 的外接显示器，拖动后松开应用 |
| Wi-Fi | 切换网卡、扫描网络、查看信号、开关无线、连接或断开；特殊认证可转到 Windows 设置 |
| 内存清理 | 进程整理、系统优化和高级清理，按操作查看分项结果 |
| 截图与录屏 | 默认调用 Windows 自带工具；可分别配置第三方 EXE、启动参数或全局快捷键 |
| 性能曲线 | 分别勾选 CPU 使用率、内存使用率、磁盘活动率，全部取消可隐藏；展示最近 60 秒 |
| 帧率设置 | 30 / 60 / 120 帧，默认 60；兼容渲染以 60 为上限，空闲与隐藏时降低刷新 |

当前测试版的「内存优化 → 系统优化」统一提供系统工作集、文件缓存和低优先级待机页的清理。全部待机页清理由「高级清理」提供。

截图默认使用 `Win + Shift + S`；系统区域录屏使用 `Win + Shift + R`，需要 Windows 11 和支持录屏的新版截图工具。开始、停止与录制状态由捕获工具管理。

亮度调节取决于显示器和驱动支持，Wi-Fi 扫描受 Windows 权限控制。内存清理不结束进程，缓存重建后应用可能重新占用内存。帧率选项控制显示刷新上限，性能数据仍每秒采样一次，实际流畅度取决于电脑、屏幕和驱动。

## 图片处理与任务岛

**已包含于 [v0.6.74 Windows 测试版](https://github.com/OneFingerMaker/daozai-control-center/releases/tag/windows-test-8-1)。**

```text
导入或拖入图片 → 编辑打码 → 选择导出预设 → 后台处理 → 复制或拖出结果
```

从 **工作台 → 图片处理** 进入“图片与任务”；「系统控制 → 图片任务」、置物架「图片处理」和图片右键菜单也可进入。

“编辑／导出设置／任务／结果”四个页签分开操作：空白画布可直接点击选图，在更大的编辑画布上打码，用 `Ctrl+Z` 撤销打码或恢复误清空的遮挡；关闭或换图前保护已有打码。选好预设后，点击开始处理或按 `Ctrl+Enter` 加入后台任务。

| 导出预设 | 默认设置 |
| --- | --- |
| 清晰留存 | PNG 无损，原尺寸 |
| 日常分享 | JPEG 质量 80，最长边 1920 |
| 网页无损 | WebP 无损，最长边 1280 |

格式、质量和尺寸仍可自定义，缩小保持比例且不放大原图。“任务”页提供状态筛选、处理摘要和分页，可取消或重试；点击任务可完整阅读错误与提交参数，返回后保留分类和页码。页签与收起徽标区分进行中、成功、失败和取消。“结果”页预览实际编码图片和大小，支持复制、打开、定位、继续编辑，以及拖到文件夹或接收文件的应用。复制反馈随对应结果保留，后续错误优先显示，长提示可点“详情”展开。

| 编辑与打码 | 处理结果 |
| --- | --- |
| ![本项目图片编辑与实心打码预览](docs/images/control-center/image-editor-redacted.png) | ![本项目 WebP 处理结果与复制操作预览](docs/images/control-center/image-result-webp.png) |

以上为当前界面的本地合成图预览；Windows 原生焦点、拖放和跨应用粘贴仍需真机验收。

图片在本机处理，原件只读，结果作为独立副本保存在数据目录的 `image-results`。清理任务记录不删除结果文件。输入上限为 64 MiB、2400 万像素；压缩后大小取决于格式、内容与参数。队列当前接入图片处理，其他任务来源的方向见[后续功能建议](docs/PRODUCT_DIRECTIONS.md)。

## 灵动交互与更多功能

在 **工作台或系统控制右上角 → 更多功能** 使用新入口：

- **灵动交互**：悬停、点击或保持展开；双击中间拖动把手暂停展开，点击岛旁“恢复”重新打开。拖动时出现液桥、拉细、断滴与回吸反馈，保留原四边吸附、多屏和居中磁吸；原有宠物表情增加按压反馈。五套主题继续保留。
- **图片剪贴板**：文字与图片混排，缩略图、固定、删除与一键复制，本机保存。原文件置物架和图片处理保持可用。
- **自选行情**：A 股／美股自选，最近价格、涨跌与真实同日分时；显示来源时间和延时状态，关闭页面停止新的自动查询。

功能与数据边界见[灵动体验指南](docs/ISLAND_EXPERIENCE.md)。独立 AI 操作助手及其截图、键鼠自动执行入口已移除，原 AI 额度与 Codex 任务插件保留。

本轮外观和交互参考 [rWisland](https://github.com/AsamiAkito/wisland)，在现有 Rust／egui 架构内实现，未引入 PySide6 运行时。上述功能已包含于 v0.6.74 测试版，Windows 真机效果与跨应用行为仍按发布说明验收。

![更多功能的本地绘制预览](docs/images/control-center/island-more-tools.png)

## 日常功能

在工作台和图片流程之外，项目继续保留以下能力，可按需要开关或调整显示顺序。

| 分类 | 功能 |
| --- | --- |
| 音乐与视频 | Windows 媒体会话控制、播放进度、封面与同步歌词，具体取决于播放器支持 |
| 通知与验证码 | 微信、QQ 及支持的工作客户端提醒，邮件验证码识别与复制，按需显示通知正文 |
| 日程与待办 | 本机日程、兼容的远程日历、正式邮件邀请、重复待办与提醒 |
| 文件与剪贴板 | 文件置物架、拖入拖出、文字与图片剪贴板历史、固定条目 |
| 邮箱与 AI 额度 | 多邮箱阅读与整理、支持的 AI 服务额度和余额查询 |
| 天气与设备 | 城市天气、系统性能、蓝牙及支持的 2.4G 设备状态和电量 |
| 外观与扩展 | 多款皮肤、刘海/胶囊、四边停靠、多屏、自动避让与插件体系 |

连接服务所需的账号、授权方式及兼容边界见[使用说明](docs/USAGE.md)。插件生态沿用[上游插件仓](https://github.com/Renly1994/xiaotang-daozai-plugins)，具体能力按插件说明配置。

## 功能排序与页面颜色

在 **设置 → 页面管理** 中拖动左侧手柄或点击上下箭头调整功能顺序，包含工作台和已启用的插件页面。调整后的顺序会在重启后保留。

在 **设置 → 外观** 中调整底色、强调色和玻璃不透明度。新配置默认使用深色半透明磨砂玻璃，旧配置保留原皮肤，也可点击「恢复默认外观」。番茄专注、健康提醒和作者支持入口已移除。详见[功能排序与外观变更](docs/island-customization.md)。

## 下载安装

适用于 **Windows 10 / 11 x64**。仓库为私有时，需要登录有访问权限的 GitHub 账号。

1. 打开[本仓库 Releases](https://github.com/OneFingerMaker/daozai-control-center/releases)，先阅读对应批次的发布说明。
2. 安装版下载 `Daozai-Setup-…-x64.exe`；免安装版下载 ZIP 并完整解压后运行 `daozai.exe`。
3. 从托盘退出正在运行的岛仔，再安装或更新。安装程序和配置目录继续沿用 Daozai 名称，升级和卸载保留用户数据。
4. 后续测试版继续从本仓库 Releases 下载；需要回退时安装较早的测试版。

程序未做代码签名，Windows 可能显示发布者未知；可用随包的 `SHA256SUMS.txt` 核对文件。测试版关闭上游启动自动更新检查；程序内的手动更新入口仍指向上游正式版，不能用于获取本仓库测试更新。

默认用户数据保存在 `%APPDATA%\Daozai`。邮箱、日历、AI 服务等按需连接，详细的数据保存与网络访问说明见[隐私与安全](docs/PRIVACY.md)。

## 使用与开发文档

- [功能与使用说明](docs/USAGE.md)：操作路径、账号连接和常见问题。
- [灵动体验指南](docs/ISLAND_EXPERIENCE.md)：交互模式、图片剪贴板、自选行情。
- [本项目发布说明](docs/RELEASE_NOTES.md)：已发布批次、更新内容与验证状态。
- [后续功能建议](docs/PRODUCT_DIRECTIONS.md)：候选方向及首版范围。
- [参与开发](CONTRIBUTING.md)：本地开发、代码导航与贡献方式。
- [插件 SDK](docs/plugins/sdk-v1-design.md)：现有扩展能力与接口约定。
- [第三方声明](THIRD_PARTY_NOTICES.txt)与[依赖说明](docs/DEPENDENCIES.md)：依赖、素材及许可信息。

## 从源码构建与参与开发

在 Windows 上准备 Rust stable、MSVC C++ 构建工具与 Windows SDK。为开发实例指定独立数据目录：

```powershell
$env:DAOZAI_DATA_DIR = Join-Path $env:TEMP 'daozai-control-center-dev'
cargo run --locked --features sdk-js,sdk-material --bin daozai
```

本地回归测试：

```powershell
$env:DAOZAI_TEST_BUILD = "1"
cargo test --locked --all-targets --features record,sdk-js,sdk-material --target x86_64-pc-windows-msvc -- --test-threads=1
```

完整 Windows 安装包需包含无线电量增强组件，相关目录见[开发指南](CONTRIBUTING.md)，打包逻辑见[打包脚本](scripts/package.ps1)。本地检查和交叉编译不能替代 Windows 真机的显示器、Wi-Fi、管理员授权、拖放与粘贴验收。

**发布规则：** Actions 默认保持停用，提交、推送或修改文档都不会启动安装包构建发布。每次出包均需获得用户对本次的明确确认，再从 `main` 手动运行发布流程。执行结束后重新停用。分支与协作约定见 [AGENTS.md](AGENTS.md)。

## 项目来源与致谢

本项目基于 [Renly1994/xiaotang-daozai](https://github.com/Renly1994/xiaotang-daozai) 二次开发，起点为上游 `v0.6.73`（[`f133b4a`](https://github.com/Renly1994/xiaotang-daozai/commit/f133b4abb2974e5b2e7137b9ee7bc182fc3f03b3)）。感谢原作者及贡献者提供的桌面信息岛、系统适配、界面和插件基础；上游版本历史保留在 [CHANGELOG.md](CHANGELOG.md)。

本仓库维护系统控制中心、截图/录屏工具配置、分级内存清理、实时数据显示优化、可配置帧率、图片处理与任务流程，以及液态交互、图片剪贴板和自选行情，并维护自己的使用文档和测试版发布记录。

内存清理的分项设计参考 [Mem Reduct](https://github.com/henrypp/memreduct)，采用独立实现，未复制或嵌入其 GPL-3.0 代码。系统缓存调用 [SetSystemFileCacheSize](https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-setsystemfilecachesize)，待机内存使用 Windows Native API，接口声明参考 [phnt](https://github.com/winsiderss/phnt/blob/master/ntexapi.h)。

代码沿用 [MIT License](LICENSE)，保留上游版权声明。“悬浮云”皮肤作者为啵（[@hanhb123](https://github.com/hanhb123)）；第三方代码、图标和品牌标识沿用各自声明，详见[第三方声明](THIRD_PARTY_NOTICES.txt)。
