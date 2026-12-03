<p align="center">
  <img src="docs/images/brand/readme-banner.svg" alt="Daozai Control Center — 把常用操作，留在桌面这一角" width="100%">
</p>

<p align="center">
  <a href="https://github.com/OneFingerMaker/daozai-control-center/releases/tag/windows-test-9-1"><img alt="当前版本 v0.6.75 测试版" src="https://img.shields.io/badge/版本-v0.6.75%20测试版-65e2c5?style=flat-square&labelColor=17212f"></a>
  <img alt="Windows 10 / 11 x64" src="https://img.shields.io/badge/平台-Windows%2010%20%2F%2011%20x64-7bb8ff?style=flat-square&labelColor=17212f">
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/开源-MIT-ced7e3?style=flat-square&labelColor=17212f"></a>
  <img alt="Rust 与 egui" src="https://img.shields.io/badge/构建-Rust%20%2B%20egui-e5b894?style=flat-square&labelColor=17212f">
</p>

<p align="center">
  <b>一个收起时安静、展开后顺手的 Windows 桌面灵动岛。</b><br>
  调系统、听音乐、看通知、处理图片，让高频操作少走几步。
</p>

<p align="center">
  <a href="https://github.com/OneFingerMaker/daozai-control-center/releases/download/windows-test-9-1/Daozai-Setup-v0.6.75-x64.exe"><b>下载安装版</b></a> &nbsp; · &nbsp;
  <a href="https://github.com/OneFingerMaker/daozai-control-center/releases/download/windows-test-9-1/Daozai-v0.6.75-windows-x64.zip">免安装 ZIP</a> &nbsp; · &nbsp;
  <a href="docs/USAGE.md">使用指南</a> &nbsp; · &nbsp;
  <a href="docs/RELEASE_NOTES.md">更新说明</a> &nbsp; · &nbsp;
  <a href="https://github.com/OneFingerMaker/daozai-control-center/issues">反馈问题</a>
</p>

---

## 桌面少一点切换，手边多一点便利

**Daozai Control Center** 由 [OneFingerMaker](https://github.com/OneFingerMaker) 维护，基于小棠岛仔持续开发。收起时查看音乐、通知与常驻信息，展开后直达系统控制、图片处理和任务结果；支持屏幕四边停靠、多屏与按需启用功能。

| 音乐，留在眼前 | 常用操作，集中到工作台 |
| :---: | :---: |
| <img src="docs/images/music-experience/music-dark.png" alt="本项目音乐卡片：封面、同步歌词与播放控制" width="520"> | <img src="docs/images/control-center/workbench-home.png" alt="本项目工作台：图片、截图录屏、系统控制与任务" width="360"> |

<sub>以上为本项目使用示例数据绘制的界面预览；Windows 原生毛玻璃、任务栏和跨应用效果请以实际设备为准。</sub>

## 六种日常用法

| | 能做什么 |
| --- | --- |
| **随手调系统** | 音量、亮度、Wi-Fi、蓝牙与内存整理；CPU、内存、磁盘活动曲线可分别勾选显示。 |
| **听歌不打断** | 系统媒体会话、封面、同步歌词、进度和播放器独立音量；可选封面取色与 Windows 11 任务栏音乐入口。 |
| **通知直接处理** | 通知中心、来源筛选、已读与详情；权限有效时一键复制系统通知验证码，岛内勿扰减少主动打扰。 |
| **图片拖进来就处理** | 框选打码、压缩、PNG / JPEG / WebP 转换；后台查看进度，完成后复制、定位或拖出结果。 |
| **截图录屏一键到达** | 默认调用 Windows 自带工具，也可配置第三方程序、启动参数或快捷键。 |
| **把信息放到合适的位置** | 天气、日程、待办、邮件、文件置物架、文字与图片剪贴板、自选行情、设备电量、AI 额度与插件。 |

### 音乐，跟着你的使用方式变化

展开看封面和歌词，收起保留当前信息；在 Windows 11 上，还可以选择将歌词或歌曲摘要放进任务栏空白区域，悬停显示播控，点击展开音乐详情。

| 深色音乐卡片 | 浅色与封面取色 |
| :---: | :---: |
| ![深色音乐界面](docs/images/music-experience/music-compact.png) | ![浅色音乐界面](docs/images/music-experience/music-light.png) |

任务栏模式与封面取色均**默认关闭**。在「设置 → 音乐」中开启；任务栏空间不足或状态不可识别时收起入口，保留原四边岛体。播放器适配与歌词可用性取决于媒体来源。详见[音乐界面](docs/MUSIC_EXPERIENCE.md)与[任务栏模式](docs/TASKBAR_MODE.md)。

### 从一张图片，到一个可直接使用的结果

**导入或拖入 → 打码编辑 → 选择预设 → 后台处理 → 复制或拖出**

| 编辑与打码 | 结果与复制 |
| :---: | :---: |
| ![图片打码编辑](docs/images/control-center/image-editor-redacted.png) | ![WebP 结果与复制操作](docs/images/control-center/image-result-webp.png) |

内置「清晰留存」「日常分享」「网页无损」预设，也能自定义尺寸、格式和 JPEG 质量。`Ctrl+Z` 撤销打码，`Ctrl+Enter` 开始处理。图片在本机处理，原件只读，结果另存；压缩后大小取决于内容与参数。输入上限为 64 MiB、2400 万像素，当前任务队列主要用于图片处理。

### 通知有入口，隐私有选择

最近 50 条通知保留于本次运行内存，支持按来源筛选、阅读详情和删除；按应用选择接收与正文隐私。正文默认隐藏，验证码复制需要接收、预览及有效时限均满足；收紧隐私不会恢复旧代码。岛内勿扰暂停主动提醒，记录仍可在中心查看。

[了解通知中心](docs/NOTIFICATION_CENTER.md) · [查看数据与隐私说明](docs/PRIVACY.md)

## 三步开始

1. **下载与安装**：选择上方安装版，或将 ZIP 完整解压后运行 `daozai.exe`。更新前从托盘退出旧版。
2. **打开工作台**：展开小岛切换到「工作台」，或右键托盘图标选择「打开工作台」。
3. **留下你常用的功能**：在「设置 → 页面管理」启用、排序页面；在「设置 → 外观」调整皮肤、配色、展开方式与四边停靠。

系统截图默认 `Win + Shift + S`；区域录屏默认 `Win + Shift + R`，需要 Windows 11 与支持录屏的新版截图工具。亮度调节依赖显示器与驱动支持，Wi-Fi 受系统权限控制，部分系统内存清理需要管理员授权。

**流畅度由你选择**：30 / 60 / 120 帧，默认 60；兼容渲染最高 60 帧。空闲与隐藏时按需降低刷新，实际效果取决于屏幕、驱动与电脑负载。

## 下载与版本

当前提供 **v0.6.75 · Windows x64 测试版 #9.1**。项目持续迭代，真实任务栏、多屏、硬件控制与跨应用交互仍需要设备测试，欢迎提交可复现反馈。

| 获取方式 | 适合场景 |
| --- | --- |
| [安装版 EXE](https://github.com/OneFingerMaker/daozai-control-center/releases/download/windows-test-9-1/Daozai-Setup-v0.6.75-x64.exe) | 日常安装或升级，沿用原安装位置与配置。 |
| [免安装 ZIP](https://github.com/OneFingerMaker/daozai-control-center/releases/download/windows-test-9-1/Daozai-v0.6.75-windows-x64.zip) | 完整解压后运行。 |
| [发布页与 SHA-256](https://github.com/OneFingerMaker/daozai-control-center/releases/tag/windows-test-9-1) | 查看更新内容、构建来源、校验文件与历史版本。 |

Windows 全目标测试 **2112 项通过、0 项失败**；安装升级卸载、诊断归档与包检查通过，发布后已核对下载文件校验值。源码为 `5a07bcf`，随包提供 `BUILD-INFO.txt`。这些自动检查不替代真实任务栏 UIA、自动隐藏、混合 DPI 与截图排除验收。[完整验证记录](docs/RELEASE_NOTES.md)

程序尚未做代码签名。测试版关闭上游启动自动更新检查，程序内手动更新仍指向上游正式版；**本项目更新请从本仓库 Releases 下载**。默认用户数据目录为 `%APPDATA%\Daozai`，升级和卸载保留用户数据。

## 深入了解

| 使用 | 开发与扩展 |
| --- | --- |
| [完整使用指南](docs/USAGE.md) | [参与开发](CONTRIBUTING.md) |
| [灵动交互与剪贴板](docs/ISLAND_EXPERIENCE.md) | [插件 SDK](docs/plugins/sdk-v1-design.md) |
| [音乐与材质](docs/MUSIC_EXPERIENCE.md) | [渐进体验设计](docs/DOTISLE_MIGRATION.md) |
| [任务栏模式与测试步骤](docs/TASKBAR_MODE.md) | [后续方向](docs/PRODUCT_DIRECTIONS.md) |
| [通知中心](docs/NOTIFICATION_CENTER.md) | [依赖说明](docs/DEPENDENCIES.md) |
| [隐私与安全](docs/PRIVACY.md) | [第三方声明](THIRD_PARTY_NOTICES.txt) |

<details>
<summary><b>从源码运行</b></summary>

在 Windows 上准备 Rust stable、MSVC C++ 构建工具与 Windows SDK，为开发实例指定独立数据目录：

```powershell
$env:DAOZAI_DATA_DIR = Join-Path $env:TEMP 'daozai-control-center-dev'
cargo run --locked --features sdk-js,sdk-material --bin daozai
```

运行回归测试：

```powershell
$env:DAOZAI_TEST_BUILD = "1"
cargo test --locked --all-targets --features record,sdk-js,sdk-material --target x86_64-pc-windows-msvc -- --test-threads=1
```

完整安装包需包含无线电量增强组件，详见[开发指南](CONTRIBUTING.md)与[打包脚本](scripts/package.ps1)。发布工作流默认停用，每次获确认后才从 `main` 手动运行，结束后重新停用；文档更新不触发出包。

</details>

## 开源与致谢

本项目采用 [MIT License](LICENSE)，基于 [Renly1994/xiaotang-daozai](https://github.com/Renly1994/xiaotang-daozai) 二次开发，起点为上游 `v0.6.73`（[`f133b4a`](https://github.com/Renly1994/xiaotang-daozai/commit/f133b4abb2974e5b2e7137b9ee7bc182fc3f03b3)）。感谢原作者及贡献者提供的桌面信息岛、系统适配和插件基础；[上游历史](CHANGELOG.md)与版权声明继续保留。

交互参考 [rWisland](https://github.com/AsamiAkito/wisland) 与 [DotIsle](https://github.com/Heiamer/DotIsle)，在现有 Rust／egui 架构内独立实现。内存清理分项参考 [Mem Reduct](https://github.com/henrypp/memreduct)，未复制或嵌入其 GPL-3.0 代码。“悬浮云”皮肤作者为啵（[@hanhb123](https://github.com/hanhb123)）；第三方素材与依赖遵循各自声明。

欢迎通过 [Issue](https://github.com/OneFingerMaker/daozai-control-center/issues) 反馈问题，通过 Pull Request 参与改进。反馈时请附 Windows 版本、程序版本、相关开关和复现步骤，并隐藏账号、验证码及其他敏感信息。
