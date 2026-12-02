# Daozai Control Center

**把系统控制、图片处理和任务进度放进 Windows 灵动岛。**

由 [OneFingerMaker](https://github.com/OneFingerMaker) 维护的 Windows 桌面工具。收起时查看任务与常驻信息，展开后调节系统、处理图片、取用结果。使用 Rust 与 egui 实现，支持屏幕四边停靠。

**[下载测试版](https://github.com/OneFingerMaker/daozai-control-center/releases)** · [功能与使用说明](docs/USAGE.md) · [发布说明](docs/RELEASE_NOTES.md) · [反馈问题](https://github.com/OneFingerMaker/daozai-control-center/issues)

## 当前版本

| 版本 | 已包含的内容 |
| --- | --- |
| [已发布：Windows 测试版 #4.1](https://github.com/OneFingerMaker/daozai-control-center/releases/tag/windows-test-4-1) | 控制中心、音量、亮度、Wi-Fi、内存清理、系统或自定义截图/录屏、可选性能曲线与实时数据显示平滑 |
| 当前源码：待验收、未出包 | 在 #4.1 基础上增加图片编辑与后台任务流程、30 / 60 / 120 帧设置，以及兼容渲染最高 60 帧优化 |

**当前下载包尚不包含图片任务和帧率选择。** 各测试包仍沿用 `v0.6.73` 文件名，请用 Release 标签和随包的 `BUILD-INFO.txt` 区分批次。具体变化见[发布说明](docs/RELEASE_NOTES.md)。

## 系统控制中心

展开小岛后，点击底部滑杆图标进入控制中心；左上角返回箭头回到原页面。

| 功能 | 可以做什么 |
| --- | --- |
| 音量 | 点击、拖动或滚轮调节系统总音量，切换静音；音乐页独立音量继续保留 |
| 亮度 | 选择内置屏或支持 DDC/CI 的外接显示器，拖动后松开应用 |
| Wi-Fi | 切换网卡、扫描网络、查看信号、开关无线、连接或断开；特殊认证可转到 Windows 设置 |
| 内存清理 | 整理当前用户进程工作集；按需授权整理系统文件缓存、待机内存，分别查看执行结果 |
| 截图与录屏 | 默认调用 Windows 自带工具；可分别配置第三方 EXE、启动参数或全局快捷键 |
| 性能曲线 | 分别勾选 CPU 使用率、内存使用率、磁盘活动率，全部取消可隐藏；展示最近 60 秒 |
| 帧率设置（待出包） | 30 / 60 / 120 帧，默认 60；兼容渲染以 60 为上限，空闲与隐藏时降低刷新 |

截图默认使用 `Win + Shift + S`；系统区域录屏使用 `Win + Shift + R`，需要 Windows 11 和支持录屏的新版截图工具。开始、停止与录制状态由捕获工具管理。

亮度调节取决于显示器和驱动支持，Wi-Fi 扫描受 Windows 权限控制。内存清理不结束进程，缓存重建后应用可能重新占用内存。帧率选项控制显示刷新上限，性能数据仍每秒采样一次，实际流畅度取决于电脑、屏幕和驱动。

## 图片处理与任务岛

**源码已实现，等待验收与确认出包。**

```text
拖入图片 → 框选打码 → 选择格式与尺寸 → 加入任务 → 预览并复制结果
```

从 **控制中心 → 图片任务** 进入“图片与任务”；也可点击置物架左下角“图片处理”，或右键图片选择“处理图片”。

- **编辑图片**：一次导入一张 PNG、JPEG 或 WebP，左键拖框添加实心黑色遮挡，支持撤销、清空、滚轮缩放和右键平移。
- **压缩与转换**：PNG / WebP 使用无损编码，JPEG 可调质量；按原尺寸或最长边 1920 / 1280 / 640 输出，保留长宽比。
- **后台处理**：查看真实处理阶段与可测量的阶段进度，取消或重试任务。收起小岛、切换页面后继续执行，四边任务徽标可返回列表。
- **取用结果**：预览实际编码后的图片及文件大小，复制图片与文件、打开结果、定位文件，或继续编辑结果。

| 编辑与打码 | 处理结果 |
| --- | --- |
| ![本项目图片编辑与实心打码预览](docs/images/control-center/image-editor-redacted.png) | ![本项目 WebP 处理结果与复制操作预览](docs/images/control-center/image-result-webp.png) |

以上为本项目使用合成图片生成的本地界面预览，不代表已完成 Windows 原生拖放和跨应用粘贴验收。

图片在本机处理，原件只读，结果作为独立副本保存在数据目录的 `image-results`。清理任务记录不删除结果文件。输入上限为 64 MiB、2400 万像素；压缩后大小取决于格式、内容与参数。队列当前接入图片处理，其他任务来源的方向见[后续功能建议](docs/PRODUCT_DIRECTIONS.md)。

## 日常功能

在控制中心和图片流程之外，项目继续保留以下能力，可按需要开关或调整显示顺序。

| 分类 | 功能 |
| --- | --- |
| 音乐与视频 | Windows 媒体会话控制、播放进度、封面与同步歌词，具体取决于播放器支持 |
| 通知与验证码 | 微信、QQ 及支持的工作客户端提醒，邮件验证码识别与复制，按需显示通知正文 |
| 日程与待办 | 本机日程、兼容的远程日历、正式邮件邀请、重复待办与提醒 |
| 专注与健康 | 专注/休息计时、饮水和久坐提醒 |
| 文件与剪贴板 | 文件置物架、拖入拖出、文字剪贴板历史与固定条目 |
| 邮箱与 AI 额度 | 多邮箱阅读与整理、支持的 AI 服务额度和余额查询 |
| 天气与设备 | 城市天气、系统性能、蓝牙及支持的 2.4G 设备状态和电量 |
| 外观与扩展 | 多款皮肤、刘海/胶囊、四边停靠、多屏、自动避让与插件体系 |

连接服务所需的账号、授权方式及兼容边界见[使用说明](docs/USAGE.md)。插件生态沿用[上游插件仓](https://github.com/Renly1994/xiaotang-daozai-plugins)，具体能力按插件说明配置。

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
- [本项目发布说明](docs/RELEASE_NOTES.md)：已发布批次、待出包功能与验证状态。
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

**发布规则：** Actions 当前保持停用，提交、推送或修改文档都不会启动安装包构建发布。每次出包均需获得用户对本次的明确确认，再运行手动流程；执行结束后重新停用。分支与协作约定见 [AGENTS.md](AGENTS.md)。

## 项目来源与致谢

本项目基于 [Renly1994/xiaotang-daozai](https://github.com/Renly1994/xiaotang-daozai) 二次开发，起点为上游 `v0.6.73`（[`f133b4a`](https://github.com/Renly1994/xiaotang-daozai/commit/f133b4abb2974e5b2e7137b9ee7bc182fc3f03b3)）。感谢原作者及贡献者提供的桌面信息岛、系统适配、界面和插件基础；上游版本历史保留在 [CHANGELOG.md](CHANGELOG.md)。

本仓库维护系统控制中心、截图/录屏工具配置、分级内存清理、实时数据显示优化、可配置帧率，以及图片处理与任务流程，并维护自己的使用文档和测试版发布记录。

内存清理的分项设计参考 [Mem Reduct](https://github.com/henrypp/memreduct)，采用独立实现，未复制或嵌入其 GPL-3.0 代码。系统缓存调用 [SetSystemFileCacheSize](https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-setsystemfilecachesize)，待机内存使用 Windows Native API，接口声明参考 [phnt](https://github.com/winsiderss/phnt/blob/master/ntexapi.h)。

代码沿用 [MIT License](LICENSE)，保留上游版权声明。“悬浮云”皮肤作者为啵（[@hanhb123](https://github.com/hanhb123)）；第三方代码、图标和品牌标识沿用各自声明，详见[第三方声明](THIRD_PARTY_NOTICES.txt)。
