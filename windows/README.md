# CloudTV for Windows · 0.1.0 原型

Windows 客户端的第一版可运行原型：**WinUI 3 · C# · .NET 10**。  
它把「发现 → 搜索 → 详情 → 选源 → 播放 → 收藏 / 历史」整条交互链走通，验证原生 Windows 外壳和本地状态层。

![CloudTV for Windows 预览](artifacts/preview.jpg)

> 这一版验证的是界面、交互与本地状态。真实的网盘授权、查源、匹配和 libmpv 播放内核**还没有接入**，详情页与设置页也明确标注了这一点。请看下面的「原型边界」。

## 已经能做什么

- **发现** — 4 个可切换的「编辑精选」头图（换一部 / 圆点）；热门电影 11 部、高分剧集 4 部的横向片单；有收藏或历史后，首页会多出「继续观看」与「我的收藏」。
- **搜索** — 片名、原名、演员、类型、电影/剧集即时过滤；全部 / 电影 / 剧集筛选；热门搜索词；结果计数与空结果状态。
- **详情 & 选源** — 宽幅背景、海报、中文简介、主演、类型；6 条演示候选（阿里云盘 / 夸克网盘 / 免费磁力，覆盖 4K、1080P、REMUX、HDR 等标签）；支持「画质优先 / 做种数优先」排序；可切换收藏并看到反馈。
- **播放** — WinUI `MediaPlayerElement` 播放内置的 Sintel 预告片（1280×720，52 秒，可循环），带系统播放控制条；设置里的「打开片源后自动播放」已接入。
- **收藏 / 历史** — 空状态、收藏网格、最近观看列表、继续播放、清空历史（二次确认）。一个作品只保留最近一次观看记录。
- **设置** — 硬件加速、自动字幕匹配开关会持久化偏好（界面写明尚未接入真实引擎）；自动播放开关已接入播放页；网盘连接为明确的「未接入」占位；外观与关于。
- **本地状态** — `%LOCALAPPDATA%\CloudTV\state.json`。若该目录不可写，会回退到 exe 旁的 `profile\state.json`。冒烟测试用独立的 `smoke` / `smoke-profile` 目录，不污染正常数据。

## 运行

### 打包版

解压 `windows/dist/CloudTV-win-x64.zip`，双击 `CloudTV.exe`。这是 x64、自包含的 WinUI 3 应用（已包含 Windows App SDK 运行时），不需要另装 .NET。要求 Windows 10 1809 或更高版本。

### 从源码构建

需要 .NET 10 SDK。在 `windows` 目录执行：

```powershell
pwsh .\build.ps1
# 产物：CloudTv.Desktop\bin\x64\Debug\net10.0-windows10.0.19041.0\win-x64\CloudTv.exe
```

`build.ps1` 会依次查找 `CLOUDTV_DOTNET` 环境变量、`%USERPROFILE%\.dotnet10\dotnet.exe` 和 PATH 上的 `dotnet`。本机已把 .NET 10 SDK 装在 `%USERPROFILE%\.dotnet10`。加 `-Configuration Release` 可构建 Release，`-Run` 会在构建后启动。

### 冒烟测试 / 重新生成截图

先构建 Debug，再执行：

```powershell
pwsh .\tools\run-smoke.ps1
```

脚本用 `--smoke` 启动应用（隔离的本地状态），在 UI 线程上自动走完整条流程，把 17 张界面截图、`smoke-report.json` 和一张真实播放窗口抓屏写到 `artifacts\screenshots`。它会检查报告里的 `passed`，全部通过才以成功退出。

### 重新抓取演示素材

```powershell
python .\tools\fetch_media.py
```

需要 Pillow 和网络。会从 Cinemeta / Metahub 下载海报与背景图，下载 Blender 的 Sintel 预告片，并从仓库现有的 wordmark / Android 图标生成应用图标。

## 验证结果

最近一次 `run-smoke.ps1`（2026-12-26，Windows 10 22H2 x64 / 19045 / 200% DPI）：

| 检查 | 结果 |
| --- | --- |
| 搜索「沙丘」 | 命中唯一作品 `dune-part-two` |
| 电影 + 科幻筛选 | 7 部，全部是电影且包含科幻 |
| 搜索无结果 | 空状态，0 部 |
| 详情页加载《星际穿越》 | 通过 |
| 画质优先 | `magnet-4k → aliyun-4k → quark-4k → aliyun-1080p → magnet-1080p → quark-1080p` |
| 收藏并持久化 | `favorites=["interstellar"]` |
| 做种数优先 | 两个磁力候选排在最前（`magnet-1080p` 242 做种、`magnet-4k` 122 做种） |
| 本地演示片段播放 | `state=Playing`，视频宽 1280，时长 52.2 秒 |
| 播放记录写入历史 | 1 条：`interstellar` / `magnet-4k` |
| 设置开关写入本机偏好 | `HardwareDecoding true → false` |

共 **10/10 项通过**，完整记录见 [smoke-report.json](artifacts/screenshots/smoke-report.json)。

关于截图：除播放页外，截图由应用内 `RenderTargetBitmap` 生成（2070×1362）。`RenderTargetBitmap` 抓不到 `MediaPlayerElement` 的视频表面，因此 `10-player.png` / `10-player-live.png` 是通过 `tools/capture-live-window.ps1` 抓取的真实窗口像素（DWM 可见边界，2074×1365）。冒烟通过 UI 线程调用真实的页面逻辑与导航入口，没有做外部鼠标/键盘自动化。

## 原型边界

| 模块 | 这一版 | 完整版目标 |
| --- | --- | --- |
| 发现 / 搜索 / 详情 / 收藏 / 历史 / 设置 | 已实现 | 保持一致 |
| 片单 | 内置 15 条中文演示数据、本地图片 | 实时目录、元数据与图片缓存 |
| 片源 | `DemoSourceCatalog` 按模板生成 6 条/部 | 阿里 / 夸克 / 磁力真实适配器 |
| 播放 | WinUI `MediaPlayerElement` + 本地 MP4 | libmpv（D3D11VA、libass、HDR）+ FFmpeg |
| 匹配 / 字幕 | 无 | matcher613 ONNX + Silero VAD 字幕对齐（从 Python 移植） |
| 磁力 | 无 | libtorrent |
| 公开搜索 | 无 | PanSou Go（DLL 或子进程） |
| 网盘授权 / 转存 | 设置页只做占位 | WebView2 登录 + DPAPI / Credential Manager + 各网盘 adapter |
| 本机媒体中转 | 无 | Kestrel，仅 127.0.0.1，带随机令牌 |
| 存储 | 本地 JSON | SQLite |
| 安装 / 更新 | 便携目录 + zip | 签名安装包 + 自动更新 |

**所有片源都会播放同一段开源预告片**，片源名、体积、做种数都是演示数据。没有网盘登录、转存、真实查源、实际下载或字幕对齐。设置里的「硬件加速解码」「自动匹配字幕」只会保存偏好。

下一步建议按这个顺序推进：

1. **libmpv 播放内核** —— 替换目前的 `MediaPlayerElement`，验证嵌入渲染、硬解、音轨 / 字幕切换。
2. **真实数据层** —— Cinemeta / TMDB 元数据目录与搜索，再接真实的网盘与磁力候选。
3. **云盘授权与本地中转** —— WebView2 登录、令牌安全存储、Range 转发。
4. **匹配与字幕对齐** —— 移植现有 matcher613 / Silero VAD 逻辑，建立与 Android 版的对照用例。
5. **发布** —— 签名、MSIX / 安装器、自动更新与崩溃报告。

## 项目结构

```text
windows/
├─ CloudTv.Desktop/
│  ├─ App.xaml(.cs)            应用入口、全局样式与主题
│  ├─ MainWindow.xaml(.cs)     自绘标题栏、侧边导航、窗口尺寸与标题栏配色
│  ├─ Controls/MediaCard.*     海报卡片
│  ├─ Models/                  MediaItem、SourceCandidate、AppState 等
│  ├─ Pages/                   Home / Search / Detail / Player / Favorites / History / Settings
│  ├─ Services/                Catalog、LocalStore、DemoSourceCatalog、SmokeRunner
│  └─ Assets/                  catalog.json、海报 / 背景图、wordmark、app.ico、Sintel 预告片
├─ tools/
│  ├─ fetch_media.py           重新抓取演示素材
│  ├─ run-smoke.ps1            自动走完整流程并校验 smoke-report.json
│  └─ capture-live-window.ps1  抓取真实窗口像素（播放页用）
├─ artifacts/
│  ├─ preview.jpg
│  └─ screenshots/             界面截图、真实播放窗口截图、smoke-report.json
├─ build.ps1
└─ README.md
```

关键文件：

- 片单数据：`CloudTv.Desktop/Assets/Data/catalog.json`（新增作品时填 IMDb id，海报路径为 `Assets/Media/{imdbId}-poster.jpg` 与 `-backdrop.jpg`）。
- 演示片源模板：`CloudTv.Desktop/Services/DemoSourceCatalog.cs`。
- 本地状态：`CloudTv.Desktop/Services/LocalStore.cs`。
- 自动验证与截图：`CloudTv.Desktop/Services/SmokeRunner.cs`、`tools/run-smoke.ps1`。

## 素材与许可

- 海报、背景图与元数据来自 Cinemeta / Metahub（同 Android 版使用的公开元数据来源）；图片版权归原权利人，仅用于原型演示，不在代码许可范围内。中文简介为演示用整理文案。
- 演示片段为 Blender Foundation 的 *Sintel* Trailer，**CC BY 3.0**（<https://durian.blender.org/> · <https://creativecommons.org/licenses/by/3.0/>）；播放页底部有署名。
- 应用图标来自仓库现有的 Android 启动图标；wordmark 来自仓库的 `web/wordmark.png`。
- 代码沿用仓库的 GPL-3.0 许可。
