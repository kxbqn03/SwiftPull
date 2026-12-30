<p align="center">
  <img src="docs/icon.png" width="96" height="96" alt="SwiftPull Logo" />
</p>

<h1 align="center">SwiftPull</h1>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.101+-DEA584?logo=rust&logoColor=white" alt="Rust" />
  <img src="https://img.shields.io/badge/UI-GPUI_0.3_Liquid_Glass-38BDF8" alt="UI" />
  <img src="https://img.shields.io/badge/Platform-Windows-0078D6?logo=windows&logoColor=white" alt="Platform" />
  <img src="https://img.shields.io/badge/License-MIT-22C55E" alt="License" />
</p>

纯 Rust 编写的 **Apple 液态玻璃（Liquid Glass）** 多线程下载器与网盘直链统一调度客户端（UI 与核心逻辑 100% Rust，零 JS / 零 HTML / 零 WebView）。

## 界面预览（Screenshots）

![SwiftPull 下载任务 — Apple 液态玻璃与 128 线程自适应限流](docs/screenshots/01-downloads.png)

| 内置引擎托管（Aria2 / Motrix / Gopeed 自动在线） | 网盘解析中心（免登录分享解析 + 官方扫码登录） |
| :---: | :---: |
| ![内置引擎托管](docs/screenshots/03-engines.png) | ![网盘解析中心](docs/screenshots/02-netdisk.png) |

| 外观与液态玻璃材质设置（实时 DWM 切换） |
| :---: |
| ![外观与液态玻璃材质设置](docs/screenshots/04-settings.png) |

## 下载打包版本（Releases）

前往 [GitHub Releases](https://github.com/kxbqn03/SwiftPull/releases/latest) 下载开箱即用的 Windows x64 便携版压缩包（`SwiftPull-v0.3.9-windows-x64.zip` 及 `.sha256` 校验文件）：

- 内置 `SwiftPull.exe`（Release 优化编译，无控制台黑框，内嵌液态玻璃图标）、`engines/aria2c.exe`、`engines/gopeed-web.exe` 与 `extensions/swiftpull-browser-ext/` 浏览器伴侣扩展。
- 解压后双击 `SwiftPull.exe` 即可使用。
- 内置 **GitHub Releases 在线自动更新**：启动时静默检测新版本，发现更新后可在「系统设置 → 更新与关于」一键下载、校验 SHA-256 并自动覆盖重启。
- **v0.3.9 标准公用 MCP Server（Streamable HTTP `2025-03-26`）**：内置 `http://127.0.0.1:16888/mcp` 全面升级为标准 Streamable HTTP 协议（`202 Accepted` 通知、`Mcp-Session-Id`、`ping`、`GET 405`/`DELETE 204`、批量 JSON-RPC），提供 9 大 AI Agent 工具（单/批量高速下载、`wait_secs` 同步等待落盘路径、单任务详情/等待/筛选列表/暂停/续传/删除/统计），一份配置供 Antigravity / Claude Code / Codex / Cursor 公用。
- **v0.3.8 系统设置全新分类分页重构**：将原先冗长的单页长列表重排为 **5 大清晰分区（常规与后台 / 下载与引擎 / 网络与规则 / 自动化与生态 / 更新与关于）**，顶部固定分区栏 + 一键「保存全部设置」，每项采用左标题说明 + 右对齐开关结构，查找与配置一目了然。
- **v0.3.7 右上角迷你浮窗增强 & 删除记录同步删文件**：右上角液态玻璃迷你下载小窗新增 **「打开位置」**（直接唤起资源管理器并高亮选中下载好的文件）、**「打开文件」** 与顶部 **「5s关闭 / 常驻」** 一键切换按钮；系统设置新增「小窗是否自动关闭」开关与 `3s / 5s / 10s / 30s` 延迟档位；**删除下载记录默认同时删除本地已下载文件**（含 `.swp`/`.aria2`/`.part` 临时文件与 BT 目录，并持久化记忆开关状态）。
- **v0.3.6 开机自启 / 默认挂后台 + 右上角可拖动迷你下载浮窗**：在「系统设置」独立置顶「开机自启、默认挂后台与右上角下载浮窗」开关（开机自启自动附带 `--autostart` 静默驻留托盘、支持「启动默认挂后台」与「关闭最小化到托盘」）；浏览器点下载不再弹出大主窗，自动弹出右上角可拖动液态玻璃小窗。
- **v0.3.5 浏览器接管即时弹窗与自动唤起桌面窗口**：Chrome / Edge 扩展接管大文件或视频下载时，支持扩展弹窗内实时同步展示最近 3 条任务的进度条与网速。
- **v0.3.4 浏览器伴侣扩展体验大升级**：Chrome / Edge 扩展全面升级液态玻璃弹窗与专属图标，新增 **「一键下载当前页视频 (1080P H.264)」「仅提取 MP3」「手动粘贴直发」「实时连接状态灯」** 与 **网页右键菜单直发下载**；客户端 `submit_task` 与 RPC 接口自动识别 B站 / 抖音 / YouTube 网页链接并直接走无水印直链或 H.264+AAC 混流下载。
- **v0.3.3 抖音免 Cookie 1080P 无水印高速直下 & 浏览器扩展一键安装**：支持直接粘贴整段抖音分享口令（如 `7.92 复制打开抖音... https://v.douyin.com/...`），自动剥离口令文字、绕过 `yt-dlp` Cookie 限制，纯 Rust 解析 1080P / 720P 无水印 H.264+AAC MP4 直链与高清封面并满速多线程下载；重构「接入与生态中心」卡片布局彻底消除右侧按钮/文字截断，新增 **一键安装到 Edge / Chrome** 快捷引导按钮。
- **v0.3.2 视频播放兼容性修复**：修复 Bilibili / YouTube 默认选中 `AV1/HEVC` 导致 Windows 自带播放器「有声无画」的问题——默认最高画质与 1080P 预设改为优先 **H.264 (`avc1`) + AAC (`mp4a`)** 全设备通用兼容流，同时保留「原画极限 (含 AV1/HEVC)」选项；混流/转码任务强制校验 `ffmpeg.exe` 就绪，杜绝产出未合并的分离 `.f*.mp4` / `.f*.m4a` 文件。
- **v0.3.1 媒体与 BT 体验重构**：`yt-dlp` 视频/音频下载全面接入「下载任务」列表（实时进度、网速、磁盘写入、Steam 双轨遥测图、支持暂停/续传与自动静默拉取 FFmpeg 混流）；解析结果新增 **160×90 高清封面缩略图预览**、时长/播放量/发布日期/简介、「浏览器预览」、清晰编码/帧率/码率/流类型区分；BT 公共搜源升级为 **Nyaa + APIBay 多源聚合 + 严格关键词相关性过滤**（屏蔽无关英文热榜干扰），支持预览详情页、复制磁力与一键直达「下载任务」。
- **v0.3.0 全生态大版本**：系统托盘常驻 + 桌面液态玻璃悬浮网速胶囊、防休眠锁（WakeLock）+ 全屏游戏自动降速、过期直链无损换链续传、100+ 公共 Tracker 同步与 60s 无源提醒、HLS `.m3u8` 并发合并、HuggingFace 模型加速、内置 `yt-dlp` 全平台视频解析、网页批量资源嗅探、BT 公共搜源与 RSS 自动追更、内置 MCP Server（AI Agent 控制）、局域网手机扫码投递（Remote Drop）、Chrome/Edge 伴侣扩展、SSD 临时缓存、自动解压/Webhook/挂机关机、任务详情抽屉（BT 文件/节点/SHA-256）与数据统计仪表盘！
- **v0.2.2 暂停竞态修复 & Steam 风格遥测**：状态切换防抖守卫彻底消除暂停/继续闪回；每条任务内置 Steam 风格三指标（网络速率 + 峰值 / 磁盘写入 / 进度）与 24 秒双轨实时图。
- **v0.2.1 修复与增强**：全面替换同步文件/目录选择框为 GPUI 原生异步 `prompt_for_paths` 彻底消除 Windows 闪退；补全 Gopeed BT/磁力 Tracker 注入与元数据状态解析；外部引擎轮询器新增断连/任务丢失检测与重试提示。
- **v0.2.0 智能调度引擎**：顶部全能输入栏支持单条/多行批量粘贴，按协议与域名自动选最优引擎、自动分类归档子目录、重名文件防覆盖、并行队列与置顶插队调度、失败自动切换备用引擎（故障自愈），搭配高精度黑曜石玻璃 UI 与实时速率 Sparkline。

## 核心特性

1. **全协议通用下载（Universal Download Support）**
   - 原生支持 **HTTP / HTTPS** 直链、**GitHub Releases** 多源加速（含 `latest.yml` SHA-512 校验）。
   - 支持 **BitTorrent（`.torrent` 种子文件 & `magnet:` 磁力链接）**、**Metalink（`.metalink` / `.meta4`）**、**FTP / SFTP** 与 **迅雷（`thunder://`）** 链接。
   - 种子/磁力/Metalink/FTP 自动路由至内置静默 `aria2c.exe` 托管引擎（启用 DHT / LPD / PEX、常见公共 Tracker、`seed-time=0`），并自动完成磁力元数据 `followedBy` GID 无缝交接与实时文件名同步。
   - 界面提供一键「导入种子」与当前页「粘贴解析」直接下载（不强制跳转标签页）。

2. **Apple 液态玻璃 UI 与物理动画**
   - 基于 `gpui-kit 1.2.0`（`gpui 0.3.0` + `gpui-component 1.2.0` + Full Lucide Icons）直接 GPU 渲染。
   - 接入 Windows DWM 原生玻璃材质实时切换：`液态玻璃`（`Blurred`）、`云母 Mica`（`MicaBackdrop`）、`纯色实底`（`Opaque`），支持深色 / 浅色双主题。
   - 配备 1px 内发光高光折射边（`inset BoxShadow`）、环境漂移光球、页面淡入上滑、弹簧下拉 Toast 胶囊、扫码卡片弹簧浮现、液态流光进度条与呼吸状态灯；全部动画自动遵循系统 `reduce_motion` 设置。
   - Windows GUI 子系统构建，启动与托管子进程全程无黑框。

3. **128 线程自适应限流引擎（Pure Rust）**
   - 动态区间窃取（Work-Stealing）分片多线程下载，HTTP/1.1 独立连接池最高支持 **128 并发**，超过 16 线程错峰建连避免瞬时握手风暴。
   - 内置 **AIMD `HTTP 429 / 503` 退避保护**：触发限流自动乘性降并发（每次 `-25%`）并解析 `Retry-After`，稳定后逐步恢复。
   - **老任务热适配新配置**：修改线程数、代理或 GitHub 镜像后，暂停/失败/排队任务立即落库同步，正在下载的任务自动通过 `reload_task()` 零丢进度热重载。
   - 支持双路探测（代理 + 镜像并发）、国内网盘域名直连分流、断点续传、令牌桶限速及 `SHA-256` / `SHA-512(base64)` 校验。

4. **内置无黑框托管多引擎（Sidecar）**
   - **Native Rust**：内置动态分片引擎，零外部依赖。
   - **Aria2**：自动从 GitHub 官方 Release 拉取并解压 `aria2c.exe`（`1.37.0`），静默托管在 `127.0.0.1:6800/jsonrpc`。
   - **Motrix 兼容端口**：复用同一 `aria2c.exe` 提供 `127.0.0.1:16800/jsonrpc` 兼容端口（免装 Electron 桌面端）。
   - **Gopeed**：自动拉取并解压 `gopeed-web.exe`（`2.0.0`），静默托管在 `127.0.0.1:9999`。
   - **IDM**：自动探测本机 `IDMan.exe`，携带自定义请求头时自动导出 `.ef2` 文件。
   - 退出 SwiftPull 时自动清理全部托管子进程，无残留孤儿进程。

5. **LinkSwift 协议桥接与五大网盘解析**
   - 内置兼容本地服务（默认 `127.0.0.1:16888`），同时支持 **Aria2 JSON-RPC**（`/jsonrpc`）、**Gopeed REST**（`/api/v1/tasks`）与 **LinkSwift IDM 桥接协议**（`/client/{id}` 长度前缀载荷）。
   - 支持免登录解析 **123云盘 / 蓝奏云** 直链，以及免登录读取 **夸克 / 天翼 / 百度** 分享文件列表（自动从整段分享文字识别 URL 与提取码）。
   - 内置**夸克 / 百度官方扫码登录**（纯 Rust 二维码矩阵 / PNG 渲染与状态轮询），凭据通过 `keyring` 加密保存至 Windows 凭据库（长 Cookie 自动落盘本地混淆存储）。
   - 支持直接粘贴 LinkSwift 复制的 `curl` / `aria2c` 命令提取请求头与文件名。

## 技术栈与 Workspace 结构

- **工具链**：Rust `1.101.0`（通过 `rust-toolchain.toml` 局部固定，不影响全局默认环境）
- **核心依赖**：`gpui-kit 1.2.0`、`tokio`、`reqwest`（`rustls-tls-native-roots`）、`axum`、`rusqlite`（bundled SQLite WAL）、`keyring`（`windows-native`）、`zip`、`qrcode`

```text
SwiftPull/
├── Cargo.toml
├── rust-toolchain.toml
└── crates/
    ├── core-model/       # 领域模型、任务状态、GlassMaterial、MAX_THREADS=128、错误类型
    ├── storage/          # SQLite WAL 持久化、TOML 配置、系统凭据库封装
    ├── engine-native/    # 128 线程 Work-Stealing + AIMD 限流退避 + 热重载下载引擎
    ├── engine-adapters/  # Aria2 / Motrix / Gopeed / IDM 适配与无黑框 Sidecar 托管管理器
    ├── rpc-server/       # LinkSwift 兼容本地 HTTP 服务（/jsonrpc, /api/v1/tasks, /client/{id}）
    ├── parser/           # 智能解析、GitHub 双源加速、五网盘分享解析、夸克/百度官方扫码登录
    ├── app-service/      # 独立 Tokio 运行时与 GPUI 前端的线程安全状态协调中心
    └── swiftpull-app/    # Apple 液态玻璃 GPUI 桌面客户端（6 大功能视图）
```

## 编译、测试与运行

```powershell
# 运行全量单元测试与集成测试
cargo test --workspace

# 编译开发版桌面客户端
cargo build -p swiftpull-app

# 编译发布版桌面客户端
cargo build --release -p swiftpull-app

# 启动桌面客户端（可通过 SWIFTPULL_RPC_PORT 临时指定 RPC 端口）
cargo run -p swiftpull-app
```

## 致谢与参考项目（Acknowledgements）

SwiftPull 的协议兼容、下载引擎生态与界面设计离不开以下优秀开源项目与作者的启发与贡献，在此一并致谢：

- @hmjz100 — [hmjz100/LinkSwift](https://github.com/hmjz100/LinkSwift)：网盘直链解析与 Aria2 / Gopeed / IDM 推送协议参考。
- @aria2 — [aria2/aria2](https://github.com/aria2/aria2)：经典多线程下载引擎与 JSON-RPC 协议标准（SwiftPull 运行时按需下载并托管官方 `aria2c`）。
- @GopeedLab — [GopeedLab/gopeed](https://github.com/GopeedLab/gopeed)：现代化高速下载器与 REST API（SwiftPull 运行时按需下载并托管官方 `gopeed-web`）。
- @agalwood — [agalwood/Motrix](https://github.com/agalwood/Motrix)：优秀的开源桌面下载器与 `16800` Aria2 兼容端口生态。
- @XiaoYouChR — [XiaoYouChR/Ghost-Downloader-3](https://github.com/XiaoYouChR/Ghost-Downloader-3)：动态分片高并发多线程下载架构参考。
- @OpenListTeam — [OpenListTeam/OpenList](https://github.com/OpenListTeam/OpenList)：社区驱动的多网盘聚合管理生态参考。
- @zed-industries — [zed-industries/zed](https://github.com/zed-industries/zed)（GPUI）与 @longbridge — [longbridge/gpui-component](https://github.com/longbridge/gpui-component)：纯 Rust GPU 桌面 UI 框架与组件库支持。

## 合规说明与开源协议

- 夸克 / 百度网盘功能仅基于用户本人合法登录的账号 Cookie 调用标准官方 API，**不提供破解会员限速、绕过付费策略、验证码或风控的任何功能**。
- 本仓库不包含 `aria2c.exe` 或 `gopeed-web.exe` 二进制文件；用户在软件内主动触发时才从对应上游官方 GitHub Release 下载到本机运行。
- RPC 密钥与网盘 Cookie 仅保存在本机 Windows 凭据库或本地配置目录，不会写入日志或上传至远端。
- 本项目基于 [MIT License](LICENSE) 开源。
