# CloudTV Next — Rust + GPUI Windows 客户端（分支 `cloudtv-next`）

> 这是与旧 Windows 端（`main` 分支的 `windows/`，C# + WinUI）区分开的新分支/新产品名。应用名 **CloudTV Next**，二进制 `cloudtv-next`，工程目录仍是 `windows-gpui/`。旧端代码不改；数据目录暂时复用 `%LOCALAPPDATA%\CloudTV` 以继承旧端的状态和 DPAPI 网盘会话。

这是 `windows/`（C# + WinUI 3）之外的隔离试验工程，按 2026-12-26 的方向先验证两件事再决定是否重写：

1. GPUI 在 Windows 上能否用中文 IME 正常输入；
2. mpv 画面能否嵌入 GPUI 窗口，并且全屏/键盘焦点不出问题。

**结论：两个 spike 都通过。** 下一步可以按 Rust + GPUI 重写；磁力改为网盘/直链优先、磁力兜底（不再把边下边播当主路径）。

工具链：Rust 1.101.0（workspace-local `.tvcloud-build\rust` 安装，未改系统 PATH）、GPUI 0.3.0、`raw-window-handle` 0.6。

## Spike 1：中文 IME 输入

IME spike 程序 `cloudtv-ime-spike` 是 GPUI 0.3.0 的 `examples/input.rs` 适配（放入 `src/text_input.rs`），窗口里是一个原生绘制的文本输入框。

运行：

```powershell
cargo run --manifest-path .\windows-gpui\Cargo.toml --bin cloudtv-ime-spike
```

实测（Microsoft Pinyin，Windows 10 22H2）：

- 聚焦输入框后先按 Shift 切到中文模式（初始英文模式时 `nihao` 会直接落成拉丁字母）；
- 输入 `nihao` 时 GPUI 正确收到 IME composition（窗口里显示为组合串，候选窗是独立系统窗口，不在窗口截图里）；
- 按空格后 **`你好` 正常提交进输入框**：`docs\spike-ime-committed.png`。

GPUI Windows 后端的事件循环里确实处理了 `WM_IME_STARTCOMPOSITION` / `WM_IME_COMPOSITION`，`EntityInputHandler` 用 `replace_and_mark_text_in_range` 接收组合串和结果串。中文输入这一关通过。

![中文 IME 提交成功](docs/spike-ime-committed.png)

## Spike 2：mpv 嵌进 GPUI 窗口

`src/bin/video_spike.rs` 用 `raw-window-handle` 从 GPUI `Window` 取到 Win32 HWND，在窗口内创建一个自身不接收输入的 `STATIC` 子窗口，把 `--wid=<child>` 交给随项目现有的 `mpv.exe`，用本项目现有的 `mpv.exe` 播放 Sintel 预告片；GPUI 用 `canvas` 的 prepaint bounds 把子窗口同步到视频占位区域。

```powershell
cargo run --manifest-path .\windows-gpui\Cargo.toml --bin video_spike -- `
  "$env:LOCALAPPDATA\CloudTV\mpv\mpv.exe" `
  "windows\CloudTv.Desktop\Assets\Media\sintel_trailer.mp4"
```

实测：

- mpv 画面在 GPUI 窗口的占位区域里正常播放（d3d11va + gpu-next，窗口内文字仍是 GPUI 自绘）：`docs\spike-video.png`；
- 在 mpv 子窗口显示时按 **F11**，GPUI 收到按键并调用 `window.toggle_fullscreen()`，窗口变为 2160×1440 全屏，mpv 子窗口随 canvas bounds 自动铺大，**焦点没有跑进 mpv**：`docs\spike-video-fullscreen.png`；
- Ctrl+Q 用 GPUI action 退出后，`mpv.exe` 被 `VideoHost::drop()` 杀掉，没有残留进程。

![mpv 子窗口嵌在 GPUI 窗口里](docs/spike-video.png)

![F11 全屏](docs/spike-video-fullscreen.png)

## 必须记住的限制

- **这是 mpv 子 HWND 嵌入，不是 libmpv 帧合成。** GPUI 0.3.0 的 Windows 后端没有实现 `PlatformWindow::attach_native_view`（core 的 NativeView 路径目前是 macOS 的 WKWebView 例子）；视频区域是 Win32 子窗口的 airspace，GPUI 的控件不能画在视频上面。控制栏、字幕选择等必须放在视频矩形之外，或者让 mpv 的 OSC 承担。
- 子窗口用了 `WS_EX_NOACTIVATE` + `EnableWindow(false)`，所以键盘/鼠标焦点留在 GPUI；F11/Ctrl+Q 实测有效。点击视频区域是否会把鼠标事件透传给 GPUI，以及跨 DPI 显示器拖动，还没在这一轮验证。
- GPUI 仍是 pre-1.0（0.3.0），后续版本可能破 API；固定版本并锁定 `Cargo.lock`。
- **换 UI 不会改善磁力速度。** 磁力体验单独改：网盘/直链优先；磁力只做后台下载/兜底，不再以公网 P2P 边下边播为主路径。

## 重写进度：应用骨架

新的 `cloudtv` 二进制（`src/bin/cloudtv.rs`）已经不是 spike，是重写版客户端的第一块骨架：

- 左侧栏（发现 / 搜索 / 收藏 / 历史 / 设置）与页面切换；没有旧版的版本角标和底部「Windows 可用版」卡片；
- 发现页在 `cx.background_spawn` 里真实请求 TMDB 中文 addon 的 `tmdb.top`，电影和剧集卡片来自线上（截图 `docs/rewrite-home-shell.png`）；加载失败会显示错误而不是卡住；
- 点击卡片进入详情占位页，可收藏/取消收藏；收藏和历史读的是与 C# 版相同结构、同一个 `%LOCALAPPDATA%\CloudTV\state.json`（测试时用 `CLOUDTV_DATA_ROOT` 隔离），收藏、按集历史、损坏回退到 `.bak` 都有 Rust 单测；
- `src/lib.rs` 暴露 `models` / `state` / `tmdb` 三个无 UI 依赖的模块；`cargo test --lib` 4/4。

运行新应用：

```powershell
cargo run --manifest-path .\windows-gpui\Cargo.toml --bin cloudtv-next
```

下面各节按接入顺序记录了后续进展（搜索、片源、播放页、磁力兜底播放）；**网盘 / 直链优先与登录转存仍在后续阶段**。

![重写版发现页](docs/rewrite-home-shell.png)

### 搜索页（已接）

- `src/text_input.rs` 现在同时是库模块：`TextInput::new(cx, placeholder)` / `.text()`，保留 GPUI 输入示例的选择、剪贴板和 Windows IME 路径；`text_input::bind_keys(cx)` 在应用启动时注册按键。
- 搜索页有输入框 + 「搜索」按钮，按钮读取输入内容后走 `cloudtv_gpui::tmdb::search`（电影 + 剧集两个 TMDB addon 请求），结果显示为卡片，点卡片可进详情占位页。
- 实测（截图 `docs/rewrite-search-results.png`）：在搜索框里输入「沙丘」、点搜索，出现《沙丘3》《沙丘》《沙丘2》《沙丘》(1984) 等 TMDB 实时结果。本轮搜索框内容的注入用的是 `WM_CHAR`；真正的微软拼音组合输入已在前面的 IME spike 里单独验证过。

![重写版搜索页](docs/rewrite-search-results.png)

### 片源列表（已接，磁力兜底）

- 新增 `src/sources.rs`：移植 Torrentio + Knaben 查询（片名/年份/SxxExx 匹配、过滤 trailer/sample、info hash 合并、画质标签/音轨/中字识别、按做种数排序）。
- 点开详情页会异步加载片源候选；页面上明确标「网盘 / 直链优先，磁力兜底 · 当前先接入免费磁力候选」，有「重新查询片源」。截图里是《星际穿越》的实际候选（Torrentio：926 / 545 / 346 / 284 做种等）：`docs/rewrite-detail-sources.png`。
- `cargo test --lib` 当前 **7 passed, 1 ignored**；ignored 的网络探针 `live_probe_torrentio_and_knaben` 可手动跑：
  `cargo test --lib live_probe -- --ignored --nocapture`，实测合并返回 24 条、其中 10 条含 Knaben（最高 1233 做种）。
- 磁力候选现在有「磁力播放」按钮，见下节；网盘转存/直链来源还没有接入。

![重写版详情页片源列表](docs/rewrite-detail-sources.png)

### 播放页（播放器链路已接）

- 新增 `src/player.rs`：创建 render-only 的 Win32 子窗口、以 `--wid` 启动 mpv.exe、经命名管道 JSON IPC 每 250 ms 读 `time-pos / duration / pause / eof-reached`；暂停/继续、±10 秒、全屏按钮和 250 ms 状态刷新已经接到 GPUI 播放页。
- 进程归属：mpv 进入 `KILL_ON_JOB_CLOSE` 的 Job Object；退出播放页时 `PlayerHandle` Drop 会停掉 IPC worker、结束并等待 mpv、销毁子窗口。
- 实测（截图 `docs/rewrite-player.png`）：`cloudtv-next --play <本地视频>` 打开播放页，Sintel 预告片正常显示；点「暂停」显示 `0:22 / 0:52 · 已暂停`，点「+10 秒」后变为 `0:32 / 0:52`（画面同时跳到新位置）；点「退出播放」后 `Get-Process mpv` 为空。`cargo test --lib` 仍是 7 passed + 1 ignored。
- 当前输入：`--play <path>` 本地文件，或详情页候选的「磁力播放」（见下节）。网盘直链与 Range 服务后续已接入（见夸克网盘/云分享章节）；`cargo test --lib` 当前 14 passed + 9 ignored。

![重写版播放页](docs/rewrite-player.png)

### 磁力兜底播放（已接，librqbit）

- 新增 `src/torrent.rs`：在进程内跑 `librqbit 9.1.0`（独立 Tokio 运行时线程），绑定 localhost 的 librqbit HTTP API；用 list-only 拿到种子文件表后按候选 `fileIndex`（没有就选最大视频文件）只启用选中的文件，再用 `/torrents/{id}/stream/{file}` 给 mpv 提供支持 Range 的流。DHT 状态不落盘（默认 rqbit 缓存目录在当前环境不可写）。
- 详情页每条候选有「磁力播放」；`spawn_magnet_ticker` 等 `TorrentStatus.url` 出现后创建 mpv 子窗口并把 URL 交给 mpv，页面底部显示「磁力兜底 · 后台下载百分比」。退出播放/换页会同时 Drop `PlayerHandle` 和 `TorrentPlayback`，停止会话与本地服务。
- 实测引擎探针（ignored）：Ubuntu 24.04.5 官方种子经 librqbit 流返回 `206 Partial Content`、`content-range: bytes 0-65535/4080486400`，读到了真实字节并且进度增长。
- **UI 端到端实测**：搜索 Sintel → 详情 → 点 31 做种的 `Sintel.2010.720p...mp4` 的「磁力播放」→ 后台下载 21.4% 时页面显示 `0:01 / 14:48`，11 秒时 23.1% 并正常显示画面（截图 `docs/rewrite-magnet-player.png`）。期间修了一个 bug：mpv 刚打开 HTTP 流时 `time-pos` 等属性尚未就绪会返回 `property unavailable`，之前会把 IPC worker 误判为断开；现在这些属性缺失时保持旧状态，不再退出。
- **现实限制**：公网磁力质量不稳定。同一个探测里 Ubuntu 官方种子能快速拉到数据，而一次 Interstellar/YIFY 测试 peer 握手不少、却长时间没有 payload（不是 UI 卡住）。这正说明磁力只能做兜底，不能把它当主播放路径；网盘/直链优先的解析、转存和播放仍是下一阶段的主要工作。

![重写版磁力兜底播放](docs/rewrite-magnet-player.png)

### 网盘优先：夸克网盘自有文件直链播放（已接）

- 左侧栏新增「网盘」页。`src/cloud.rs` 读取与 C# 同路径的 `cloud-session.json`，用 Windows DPAPI（CurrentUser + `CloudTV.CloudSession.v1` entropy）解出夸克 cookie；文件列表走 `drive-pc.quark.cn/1/clouddrive/file/sort`，点击目录进入、可返回上一级/刷新，视频文件有「播放」按钮。**cookie 不出进程，也不写入命令行**。
- `quark_download_url` 调 `file/download` 拿临时播放地址。Quark 的 `data` 是数组——这是从 C# `FirstString` 移植时漏掉的第一处坑，已修复。
- 新增 `src/cloud_stream.rs`：mpv 不直接访问 Quark 的 HTTPS 下载地址（本机 mpv/curl 会报该 CDN 的 CA 校验失败，又不能为此关闭 TLS 验证），而是访问 `http://127.0.0.1:<随机端口>/stream`；本地代理把 mpv 的 Range 请求转发给上游，并由 reqwest（系统 TLS）附带 Cookie/Referer。等价于 C# 版的 RangeHttpServer / HttpRangeStream 思路。
- **实测**：`根目录 / TVCloud / 23a0174e7eb9` → 文件 `Interstellar ... 2160p UHD ... mkv`（70.22 GB）→ mpv 识别出 HEVC 4K + DTS/TrueHD，界面显示 `0:11 / 2:49:04` 且画面（华纳片头 + 中文字幕）正常出现。截图 `docs/rewrite-cloud-player.png`；文件列表截图 `docs/rewrite-cloud-files.png`。
- 目前接了**夸克网盘自有文件**的直链播放，以及下面一节的夸克云分享搜索/查看文件/转存；百度网盘和 Rust 自己的扫码登录窗口仍待接入（暂时沿用旧版保存的 DPAPI 会话）。大码率 4K 流的起播需要等上游缓冲（实测十几秒），但 Range 代理与播放器链路已经通了。

![重写版夸克网盘文件列表](docs/rewrite-cloud-files.png)

![重写版夸克网盘直链播放](docs/rewrite-cloud-player.png)

### 夸克云分享：搜索 → 查看文件 → 转存并播放

- `src/cloud.rs` 新增 `search_quark_shares`：直接调用 PanSou 公开 API（`so.252035.xyz`，`cloud_types=quark`，代替 C# 的本地 sidecar + 公开 API 合并），按 URL 去重后最多 8 条；`list_quark_share_files` 用匿名 token/detail 接口 BFS 遍历分享目录（最多 14 页），收集 >5 MB 的视频文件（`fid`、`share_fid_token`、`parent_id`、路径、大小）。
- `prepare_quark_share_playback` 移植 C# `QuarkAccountService.PreparePlaybackAsync`：在夸克网盘 `TVCloud/<shareId>/` 里找同名同大小的文件，已存在就直接复用；否则取新 token 后调用 `sharepage/save`、轮询 `task_id`、必要时回查目录，最后取下载 URL。返回的 URL 仍走 `cloud_stream.rs` 的本地 Range 代理给 mpv。
- 详情页新增「云分享 · 夸克网盘（优先）」区：点「搜索夸克云分享」（关键词是当前影片标题）→ 分享列表（备注/提取码/来源/链接）→「查看文件」→ 文件列表（路径、大小）→「转存并播放」；长备注截到 64 字，避免撑坏布局。
- 实测：详情页《星际穿越》点搜索得到夸克分享；「查看文件」解析出 `Interstellar.2014.BluRay.1080p.x265.10bit.2Audio.MNHF-FRDS.mkv`（8.47 GB）。截图 `docs/rewrite-cloud-share-files.png`。网络探针实测搜索「沙丘」返回 8 条、首个分享解析出 10 个视频；对已有文件 `https://pan.quark.cn/s/23a0174e7eb9`（70.22 GB Interstellar）执行 `prepare_quark_share_playback` 成功走复用路径并拿到 `dl-pc-zb.drive.quark.cn` 下载 URL，**没有往用户的网盘新增文件**。
- **新建转存已实写验证**（ignored 探针 `live_probe_quark_fresh_transfer`）：分享 `https://pan.quark.cn/s/83a867ba90d2` 里的 25,208,266 字节 `Love Death and Robots S02E06 All Through The House.mkv` 走完整的 token → fresh token → save → 轮询 task → 下载 URL 路径；随后在用户夸克 `TVCloud/83a867ba90d2/` 里列出同名同大小文件，并拿到 `dl-pc-zb.pds.quark.cn` 的播放 URL。这个 24 MB 测试文件留在用户的夸克网盘 TVCloud 下作为验证痕迹。Rust 登录窗口与百度云分享后续已接入；`cargo test --lib` 当前 **14 passed, 9 ignored**。

![重写版夸克云分享文件列表](docs/rewrite-cloud-share-files.png)

### 设置页来源开关（已可编辑）

- 设置页的 Torrentio、Knaben、夸克云分享搜索三个来源开关现在可以点击切换，并立即写入 `state.json`；下一次片源查询/云分享搜索会使用新的设置。
- 其余设置（硬件解码、自动播放、播放速度/音量）目前只读，等待后续接入。

### 播放历史与进度

- 本地 `--play`、夸克网盘自有文件、夸克云分享、磁力兜底四条播放路径开始播放时都会写入与 C# 同结构的 `HistoryRecord`（按 `mediaId + season + episode` 唯一）；播放器 ticker 每约 5 秒把 `time-pos / duration` 写入 `state.json`，退出播放或切换页面时再保存一次最后进度。
- 历史页现在显示影片标题（找不到时用 id/本地文件名）、集数、`已播 / 时长`、来源；`--play` 实测 9 秒后 state 中有 1 条记录：`local:sintel_trailer.mp4`，`positionSeconds 5.208333`、`durationSeconds 52.208333`、`providerName 本地`。
- 自动续播（已接）：开始播放时如果同一 `mediaId + season + episode` 的历史进度 ≥5 秒且未到 95%，通过 mpv IPC 发送绝对 seek；播放页显示「已从 0:05 继续播放」。实测再次 `cloudtv-next --play sintel_trailer.mp4` 从 0:05 起播，8 秒后画面进度 0:13、state 里保存 `positionSeconds 10.625`。截图 `docs/rewrite-resume.png`。

![CloudTV Next 从历史进度续播](docs/rewrite-resume.png)

### UI/UX：真实 TMDB 海报（已接）

- 发现页和搜索结果卡片现在会后台下载 TMDB 的 `posterUrl` 到 `<数据目录>/poster-cache/`（内容无关的 FNV 文件名 + 图片扩展名），并用 GPUI `img(PathBuf)` + `ObjectFit::Cover` 直接渲染；未下载/失败时仍显示原来的色块和影片类型徽标。
- 下载不阻塞界面；首批 36 张海报已实测显示（`docs/rewrite-posters.png`）。卡片从纯色块变成真实海报后，发现页/搜索结果页的观感明显更接近成品。

![CloudTV Next 发现页真实海报](docs/rewrite-posters.png)

### 在线字幕（OpenSubtitles，已接）

- 新增 `src/subtitles.rs`（移植 C# `OnlineSubtitleService`）：按 IMDb ID 向 Stremio OpenSubtitles v3 addon 查字幕（剧集自动拼 `SxxExx`），中文/English 优先排序，最多 40 条；下载到 `<数据目录>/subtitles/{id}.{srt|ass|ssa|vtt}` 并复用缓存。
- 播放页底部新增「在线字幕 · OpenSubtitles」面板：选中影片带 IMDb ID 时自动搜索；也可以点「搜索字幕」，显示前 3 条和「加载」按钮；加载走 mpv IPC `sub-add <path> select`，`字幕 −0.2s` / `+0.2s` 通过 `sub-delay` 调字幕延迟并显示当前值。
- 网络实测：TT0816692 返回 40 条字幕，前三条均为中文；下载首条得到 154,330 字节的 `.srt`。播放页面板已通过 `--play` 本地播放烟测渲染正常。
- 还没做的：尚未在真实播放中点击「加载」确认画面字幕（`sub-add`/`sub-delay` IPC 命令已实现并通过编译）；自动字幕对齐（C# 的 SubtitleAlignmentService）未移植。

### 百度网盘自有文件（已接）

- `src/cloud.rs` 新增百度网盘 API：`list_baidu_folder`（`xpan/file?method=list`，路径式目录，含 `/` 与 `/CloudTV`）；`baidu_playback_url` 优先走 `api/mediainfo?type=VideoURL`，失败回退 `api/filemetas?dlink=1`，用独立 `cloud::resolve` 手动跟随最多 5 次 302 到签名地址。
- 网盘页新增「夸克网盘 / 百度网盘」两个标签。百度标签读取同一份 `cloud-session.json` 的 DPAPI `baidu` 会话，从 `/` 开始按路径进入目录；视频文件经本地 `LocalCloudStream` Range 代理（带上 `User-Agent: netdisk`）交给 mpv。首次范围请求曾 403，补上 `netdisk` UA 后正常。
- 网络探针 `live_probe_baidu_own_files`：根目录 15 项、`/CloudTV` 4 个文件；对 `Blade Runner 2017 ... mkv` 解析到 `xafj-ct11.baidupcs.com` 签名地址，带 `Range: bytes=0-65535` 返回 `206`、`content-range: bytes 0-65535/79177968311`。
- **UI 实测**：网盘页切「百度网盘」→ `根目录 / CloudTV` → 点《甄嬛传 S01E02》（1.74 GB）「播放」→ mpv 正常显示画面并到 `0:05 / 45:08`。截图 `docs/rewrite-baidu-player.png`，文件列表 `docs/rewrite-baidu-files.png`。
- 仍未接：百度**分享**搜索/解析/转存（目前只有百度自有文件播放）。

![CloudTV Next 百度网盘自有文件播放](docs/rewrite-baidu-player.png)

### 安装包（CloudTV Next 独立安装器）

- 新增 `installer/CloudTVNext.nsi` 和 `package.ps1`：`package.ps1` 构建 release `cloudtv-next.exe`，把 mpv 运行时（`mpv.exe`、`d3dcompiler_43.dll` 和许可证）放到 `mpv\`，附带 README/LICENSE，再用 NSIS 3 打包。
- 输出：`windows-gpui/dist/CloudTVNext-Setup-0.1.0-x64.exe`（约 43 MB，SHA-256 在 `.sha256` 文件里）；默认安装到 `%LOCALAPPDATA%\Programs\CloudTV Next`，快捷方式和卸载登记使用 `CloudTV Next` / `CloudTVNext`，**不会覆盖或卸载旧版 CloudTV**。卸载保留 `%LOCALAPPDATA%\CloudTV`（与旧版共用的状态、DPAPI 会话和缓存）。
- 实测（静默安装到 `.tvcloud-build\cloudtv-next-install-test`）：文件与 `.cloudtv-next-install` 标记齐全，安装后的 `cloudtv-next.exe` 能启动且标题为 CloudTV Next；它用同目录下的 `mpv\mpv.exe` 播放了 Sintel 预告片；静默卸载后安装目录被删除。注意：本测试环境里卸载登记/桌面快捷方式没有观察到（与旧版安装器曾记录的 NSIS 登记限制一致），脚本里已写入这些步骤。
- 重新生成：`pwsh .\windows-gpui\package.ps1`（加 `-SkipBuild` 可复用 release 构建；用 `-SkipInstaller` 只暂存目录）。

### Rust 自带网盘登录窗口（WebView2）

- 新增 `src/login.rs`：在独立线程里用 `tao` 创建窗口、`wry`（WebView2）承载登录页，避免阻塞 GPUI 主事件循环（Windows 下用 `EventLoopBuilderExtWindows::with_any_thread(true)`，否则 tao 会直接 panic）。夸克打开 `https://pan.quark.cn/`，百度打开 `https://pan.baidu.com/disk/main`。
- 登录窗口关闭或检测到登录 cookie 时，收集对应网盘的 cookie，用 DPAPI（CurrentUser + `CloudTV.CloudSession.v1`）加密并写入同一份 `cloud-session.json`，保留另一家网盘的会话；没有登录 cookie 的情况下不会覆盖现有会话（本次烟测关闭窗口后会话文件哈希未变）。
- 网盘页新增「登录夸克网盘 / 登录百度网盘」和「刷新会话」按钮；没有会话时的提示框里也有「打开…登录窗口」。`cloud.rs` 新增 `save_session` + `CryptProtectData`，并加了 DPAPI 往返单测。
- 实测：点「登录夸克网盘」后弹出标题为 `CloudTV Next · 连接夸克网盘` 的 WebView2 窗口，加载出夸克登录页（二维码可见）；关闭登录窗口后 GPUI 主窗口仍存活。**没有完成真实扫码登录**（需要用户手机扫码，本会话未执行）。

### 百度云分享（搜索 / 文件解析 / 转存并播放）

- `cloud.rs` 新增 `search_baidu_shares`（PanSou `cloud_types=baidu`）、`list_baidu_share_files` 和 `prepare_baidu_share_playback`：解析分享页 `bdstoken/share_uk/shareid`、提取码校验、`share/list` 最多 24 目录 BFS 收集视频；转存走 `/share/transfer` 到 `/CloudTV`（已存在同名文件则复用），再调用已有的 `baidu_playback_url` 返回签名地址。
- 详情页云分享区现在是「夸克 / 百度网盘」，按设置里的两个来源开关搜索并合并显示；分享行标出「夸克」或「百度」。查看文件和「转存并播放」会按 provider 分派；百度走 `baidu_session` cookie，播放代理附带 `User-Agent: netdisk`。
- 实测（ignored 探针 `live_probe_baidu_share_search_and_list`）：搜索「流浪地球」得到 6 个百度分享；第一个分享解析出 `/装歌分享/电影/流浪地球1/` 下的 `The.Wandering.Earth.2019.1080p.NF.WEB-DL.DDP5.1.Atmos.H.264.mkv`（5.78 GB）。
- 未完成验证：混合搜索的 **UI** 实测时 PanSou 夸克接口超时（等待 45 秒），这次界面只显示错误，没有走完百度结果点击；百度分享的**新转存**（会写入用户百度网盘）未实际执行，代码编译通过但未像夸克新转存那样实写验证。

### 发现页磁力源补全、全屏与播放快捷键

- TMDB `tmdb.top` 返回的热门条目通常没有 `imdb_id`，导致 Torrentio 直接跳过、Knaben 用中文名也匹配不到。现在打开详情先请求 `tmdb.elfhosted.com/zh/meta/{movie|series}/{id}.json` 补全 `imdb_id`，缺英文原名时再查 Cinemeta `name`，随后才查磁力源。实测发现页「沙丘3」从 0 个源变为 `tt31378509` + Knaben 候选「Dune.Part.Three.2026.1080p.CAM.EN-OnlyFlix」（903 做种）。
- 全屏（2026-12-27 改为四模式控件）：默认 / 宽屏 / 全屏 / 悬浮。全屏为无边框窗口，视频铺满窗口并保留底部控制条（之后鼠标不动会自动隐藏）。按 **F11** 或 **Esc** 回到普通播放页；默认窗口态 **Esc** 退出播放，播放页 **Space** 暂停/继续，**←/→** 跳转 ±10 秒。
- 其他 UI 清理：长磁力文件名/网盘文件名截断，避免「磁力播放」按钮被挤出右侧；等待首帧时状态改为「正在缓冲…」，磁力状态行不再重复「磁力兜底」；侧栏历史图标从字体缺失的 `↺` 换成 `◷`。

### 缓存清理机制（防止越用越大）

- 新增 `src/cache.rs`：每次启动自动清理上次遗留的 `torrent-cache`（磁力边下边播的临时数据，实测单个电影可达数 GB）；退出/切换播放时 `TorrentPlayback` 的 worker 在会话结束后删除**本会话专属目录**（`torrent-cache/session-<pid>-<nanos>/`），新会话不会和旧会话互相覆盖。
- `poster-cache` 最多保留最新 160 个/128 MB，`subtitles` 最多 400 个/64 MB；超出后按文件修改时间从最旧开始删。WebView2 登录 profile 只清 `Cache` / `Code Cache` / `GPUCache` / ShaderCache / Service Worker CacheStorage 等临时目录，**不删 Cookie 与 Local Storage**；旧版 C# 的 `torrents/`、`webview2/` 目录不在清理范围内。
- 设置页新增「缓存与空间」：显示海报/字幕/登录页/磁力缓存占用和合计，「立即清理缓存」清空 Rust 版所有缓存（设置、收藏、历史、网盘登录会话不删），清理后刷新占用。启动时会显示「启动时已自动清理缓存 X GB」提示。
- 实测：启动新版本自动清掉了预览数据目录的 `torrent-cache`（5.14 GB、53 个文件）以及 WebView2 临时缓存；设置页点「立即清理缓存」后总量从 4.6 MB 降到 2.2 MB（47 个文件），海报缓存清空，登录 profile 基础数据保留；单元测试 `cache::tests::cleanup_removes_caches_but_preserves_user_data_and_legacy_folders` 通过。

### 百度网盘分享 UA 兼容修复（2026-12-27）

- 百度分享页开始把旧的 Android/netdisk UA 从 `/s/<id>` 重定向到没有 `bdstoken` 的 `/wap/init`。Rust 版此前仍把旧 UA 用于 `baidu_share_context`（分享页、提取码 verify），有与旧版相同的问题；现已改为桌面 Chrome UA（分享页 / verify / list 一致），并补充「百度网盘-链接不存在」「分享的文件已经被取消」失效页判断。ignored 探针在改后再次通过：搜索「流浪地球」6 个分享，首个分享解析出 1 个 5.78 GB 视频。
- 旧版新增的「从历史记录按 fs_id 直接续播百度网盘文件」属于历史续播功能，Rust 版历史记录目前没有持久化分享 URL/提取码/文件标识，因此不走这条恢复路径；这是功能差异，不是本次 UA 播放故障。

### 列表文本溢出修复（2026-12-27）

- 详情页云分享行、分享文件行、磁力候选行、网盘文件行、字幕候选、历史记录以及首页/搜索卡片统一使用 `flex_1() + min_w(px(0.)) + truncate()`，省略号由实际布局宽度决定，右侧操作按钮加 `flex_none()` 不再被长文字挤出去；云分享备注原来的 64 字硬截断不够（2× 缩放下仍然超出）改为 180 字 + 真实布局截断。
- 实测详情页搜索「小鬼当家」：长备注按行宽显示省略号，7 个结果的「查看文件」按钮都完整显示在右侧，窗口不再出现文字越界。

### 云分享列表交互修复（2026-12-27）

- 之前点「查看文件」后的文件列表固定追加在所有云分享的最下方，用户点了第一条也要翻过其余结果才能看到文件。现在文件列表在**被点击的分享卡片内部就地展开**（蓝色边框标出选中项，按钮变成「收起」）；再点卡片文字或「收起」即可折叠，点其他分享会切换展开到该条。
- 整个分享卡片左半部分（标题/备注区域）也可以点击，不再只能点右边的小按钮；解析中显示「解析中…」、失败显示「重试」、转存中显示「转存中…」并禁止折叠，避免状态错乱；异步解析/转存结果带 generation 校验，切换分享或折叠后不会被旧结果打断。
- 加载/转存提示按 provider 显示「夸克 / 百度」及对应目标目录（夸克 TVCloud / 百度 /CloudTV），不再把百度分享显示成「正在解析夸克分享…」「转存到夸克网盘」。
- 实测「小鬼当家」：点第一条卡片后文件列表在其内部展开（6 个视频，按钮完整可见、有蓝色选中框），再点头部可折叠；「查看文件」按钮随后恢复。

### 字幕匹配、历史/收藏标题与历史直接续播（2026-12-27）

- 字幕匹配：新增 `subtitles::rank_subtitles`，按中文优先 → English → 其它排序，同语言内按资源名词元重合、分辨率（1080p/2160p…）、来源（BluRay/REMUX/WEB-DL/HDRip/CAM…）、年份、发布组、集数标记（错误季集重罚）和广告/预告片噪声（1XBET、ADS、SAMPLE、TRAILER 扣分）打分。实测 Dune 3：`Dune.Part.Three.2026.1080p.CAM.x264-DKS.srt` 排在原始 API 第一条广告命名的字幕之前；单测覆盖中文优先、版本匹配、集数与广告。
- 自动加载：设置新增「自动匹配并加载字幕」（`autoAlignSubtitles`，默认开）。播放开始后自动搜索；有中文取最高分中文，否则取最高分 English，下载并 `sub-add`；手动搜索只排序不自动切换。字幕搜索和下载带 generation 校验，切换影片后旧结果不会落到新播放器里；排版加上「推荐 ·」和排序说明。
- 全部结果可加载（2026-12-27 修复）：此前字幕面板只 `take(3)`，显示「还有 37 条」却无法加载。嵌套 `overflow_y_scroll()` 的 255px 列表在 4K 窗口下未能稳定滚动，改为**每页 3 条 + 「‹ 上一页 / 下一页 ›」（第 x/y 页 · 共 N 条）**的分页列表，面板高度与原来一致，`subtitle_page` 在重搜/换片时归零；每页的 `index` 仍是全局下标，所以可通过 `subtitle-apply-{index}` 加载任意一条。实测 Home Alone 共 40 条，在分页中可访问全部（每页 3 条，含推荐中文首条）。「已加载字幕」提示改用 `display_text()`（中文字幕名/版本/FPS），不再只显示 `9449914.ass` 这种下载缓存文件名。
- 历史标题：`HistoryRecord.title` 保存播放时的搜索标题（如「小鬼当家」「沙丘3」），旧记录没有标题时打开历史/收藏会用 TMDB 单条详情（tt/tmdb id）或搜索（旧 slug / local 文件名）补全并写回 `favorite_titles` / `history[].title`；列表不会再直接显示 `tmdb:771`、`tt31378509`、转存文件夹名。实测旧收藏 `tmdb:771` 显示「小鬼当家」，旧历史 `blade-runner-2049` 显示「银翼杀手2049」。
- 可点击：收藏行整行可点 → 「查看详情 ›」打开影片详情；历史行整行可点 → 「继续播放 ›」直接续播（`resume_history`）。新播放会把片源引用写入 `history[].sourceId`（`cloudtv:` JSON：磁力 `{magnet,file_index,file_name}`、网盘自有 `{provider,fid,path,name}`、云分享 `{share,file…}`、本地文件 `{path}`）；旧版 `quark-<fid>` / `baidu-<fs_id>` 会自动通过 `quark_download_url` / `/CloudTV` 列表 + `baidu_playback_url` 重新解析；成功后从 `positionSeconds` 续播。
- 实测：旧百度记录「银翼杀手2049」从历史整行点击直接进入播放页，显示「已从 0:04 继续播放」，mpv 启动且播放到 0:05/1:02:30；这是通过旧 `sourceId=baidu-…` → `/CloudTV` 查找 → dlink 解析得到的。**旧 Rust 版写入且 sourceId 为空的 4 条历史**（如「小鬼当家」）走 `resume_missing_source_history` 兜底：显示「正在自动查找可续播的磁力片源…」，自动用当前影片/季集调用 `sources::search`，取第一条磁力候选并重新挂钩 `pending_resume_position` 后直接播放；只有找不到候选或搜索失败时才留在详情页提示手动选源。调试 sandbox 里受写限制只验证到「已自动找到磁力片源并进入播放页启动」这一步，文件写入错误 os error 5 属测试环境，正常安装的 exe 不受此限。
- 附带：播放页头部超长片名加 `flex_1 + min_w(0) + truncate`；`StateStore::save` 在 rename 被拒时会回退为直接写主文件，并保留保存失败提示（调试沙箱里若遇 os error 5 会直接显示）。

### 播放控件、四种显示模式、发现页 Tab 与搜索细化（2026-12-27）

- 新增共享 `render_player_controls`：顶部为可点击进度条（`player-progress`，canvas 记录实际 bounds，鼠标按下按 x 比例 `seek_absolute`；实时填充 `relative(progress)`），底部有播放/暂停、−10 秒、+10 秒、时间/播放状态、模式分段按钮「默认 / 宽屏 / 全屏 / 悬浮」和「退出播放」。默认页与全屏/宽屏/悬浮共用同一套控件；默认视频最小高度降为 190 以容纳进度条。
- 模式（`set_player_mode`）：
  - **默认**：原布局（侧栏 + 标题 + 视频 + 控件 + 字幕面板 + 标题栏）；
  - **宽屏**：窗口大小不变，隐藏侧栏、顶栏、标题和字幕面板，视频占满内容区并保留底部控件；
  - **全屏**：无边框系统全屏（3840×2160 实测），视频铺满，控件 dock 仍在底部；Esc/F11 或点「默认」退出；
  - **悬浮**：`window.resize` 到 520×430 逻辑像素，再用 Win32 `SetWindowPos(HWND_TOPMOST|SWP_NOSIZE)` 移到屏幕右下；控件切换为紧凑三行（进度条 / 播放控制 / 模式行）；点「默认」恢复 1080×700 并在原屏幕位置、取消置顶（实测窗口 1044×920、恢复 2164×1460 内容完整）。
- 非默认模式（宽屏/全屏/悬浮）控制条自动隐藏：player ticker 每 250ms 用 Win32 `GetCursorPos` 检测光标移动，移动即 `controls_visible=true` 并重置 2.6 秒超时；静止 2.6 秒后仅保留视频（悬浮实测隐藏/移动鼠标重新出现均在截图中验证）。默认模式控制条始终显示。悬浮窗仍可鼠标呼出控件后点「默认」恢复。
- 发现页：去掉「热门电影 / 热门剧集」上下堆叠，改成顶部左右两个 Tab「电影 N / 剧集 N」；`discover_tab` 切换后只渲染当前 Tab 的卡片网格，不再需要上下翻动整页。
- 搜索页细化：搜索框装在独立面板；结果区新增「找到 N 条「query」相关结果」+「全部 N / 电影 N / 剧集 N」筛选 Tab（`search_filter`，重新搜索归零），并按筛选渲染卡片；空查询、无结果、筛选无结果各有独立提示文案。
