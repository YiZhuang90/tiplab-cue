# `llm-clipper` 技术路线与开发计划（V2 定稿 · 经 CC Fable 5.2 审理修订）

> **版本信息**：V2.0（Gemini 4 Carbon 吸收 `docs/REVIEW_FABLE.md` 全部 7 项 P0、11 项 P1 及关键 P2 审理意见后重构定稿）  
> **项目目录**：`<repo>`（Antigravity 插件部署目录：`~/.gemini/config/plugins/llm-clipper/`）  
> **核心定位**：面向 Antigravity 与多模态大模型的跨平台极轻量屏幕切片插件——**全局热键唤醒 → 物理偶数像素框选 + 参数设定（尺寸 / 帧率 / 码率上限 / 麦克风 / 指定路径另存）→ 低开销编码 → 租约式私有环形缓存（默认不写用户目录、自动过期回收）→ 剪贴板文件粘贴与 Antigravity MCP 原生读取双通道直喂大模型**。

---

## 0. V1 → V2 核心修订对照表（针对 CC Fable 审理意见）

| 审理编号 | V1 方案隐患 | V2 修订决策 |
| :--- | :--- | :--- |
| **P0-1** | 假设 Antigravity `read_file` 可无感读取外部缓存 `.mp4`、模型抽帧 >1fps 及音轨生效，未经实测 | 新增前置 **M0 探针验证（0.5–1 天）**：实测外部目录 vs `<workspace>/.llm-clipper/` 授权行为、12px 文字识别率、帧率收益与音轨解析；支持工作区镜像软链/拷贝兜底 |
| **P0-2** | 单全屏透明窗无法同时满足「选区内鼠标穿透 + 不抢被录应用焦点 + 边框不被录进画面」 | 改为 **两阶段窗口状态机**：选区态每屏一窗（`bounds` 定位，记录原前台窗口）；录制态归还焦点，切换为 **4 条穿透细外框窗（外扩 ≥2 物理像素）+ 非激活迷你控制条窗**，Windows 启用 `WDA_EXCLUDEFROMCAPTURE` |
| **P0-3** | 跨屏框选与混合高 DPI 坐标错位；`ddagrab` `output_idx` 与系统显示器序号不一致 | V1 限定**单显示器内框选**（跨屏归入 Backlog）；Rust 侧用 DXGI `EnumAdapters1/EnumOutputs` 矩形反查 `output_idx`；自带 `ffmpeg` 嵌入 `PerMonitorV2` DPI Manifest |
| **P0-4** | `ddagrab` 漏写 `-f lavfi` 与 `hwdownload`；HDR 10bit 报错；`scale` 非等比压扁且重采样糊字；窄 VBV 压糊首帧 I 帧；`dshow` 默认麦克风写法无效 | 本机实测 FFmpeg 8.0.1 修正为 `ddagrab=...:output_fmt=bgra:allow_fallback=1` + `hwdownload,format=bgra`；选区直接吸附**偶数物理像素**（未超限不跑 `scale`）；默认纯 CRF，自定义码率上限强制配对宽缓冲 `bufsize = 6 × maxrate`；显式标注 `BT.709` |
| **P0-5** | `stderr` 未排空会阻塞死锁；默认 x264 lookahead 在 2fps 下有 10s+ 零字节延迟；异常强杀导致 MP4 损坏；无孤儿进程防护 | 独立线程排空 `stderr` 与 `-progress pipe:1`；`-preset slow -threads 2 -x264-params rc-lookahead=2*fps`；**先录抗崩溃 `.part.mkv`，停录后 `-c copy -movflags +faststart` 毫秒级重封装 `.mp4` 并抽首帧缩略图**；绑定 Win `JobObject` / Linux `PR_SET_PDEATHSIG` + `-t 180` 硬顶 |
| **P0-6 / P1-5 / P1-6** | 守护退出即删缓存/5 条淘汰会导致剪贴板与模型重读悬空失效；`/tmp` 权限不安全；共享 `ring_index.json` 并发写冲突 | 迁入用户私有权限目录（`0700`）；废弃共享可变索引，改为每片独立不可变 `<id>.json`；引入**租约式 GC**（最新一条、仍在剪贴板中、访问后 30 分钟租约期内绝不删除；退出不清理，启动与定时巡检回收） |
| **P0-7** | `127.0.0.1` HTTP 端口可被本机恶意网页攻击；MCP 暴露 `start` 与任意路径写入存在隐私与覆写风险 | **彻底弃用 TCP，改用 Windows Named Pipe（限当前用户 SID DACL）+ Unix Domain Socket (`0600`)**；确立**物理同意铁律**（MCP 严禁静默 `start`，只能 `wake/stop/cancel`）；另存路径仅由原生对话框或原生受信任目录选择器设定，强制 `.mp4` 且防覆盖 |
| **P1-1 / P1-2** | Rust + Python 双运行时分发重、协议易错位；两套前端工程维护冗余 | **全栈统一为单一 Rust Cargo Workspace**（`clipper-core` + `clipper-daemon` + `clipper-mcp` 纯 Rust stdio 二进制，零 Python 依赖）；前端合并为**单一 `ui/` Vite 工程**（双入口 `overlay.html` 与单文件 `app.html`） |
| **P1-4 / P2-1 / P2-6 / P2-9** | `<15MB` 与 `<150ms` WebView 冷启动矛盾；`Alt+Shift+V` 撞输入法热键；中文字体打进单文件超体积 | 修正为**分阶段实测口径 + WebView 5 分钟空闲销毁保温策略**；默认热键改为 `Ctrl+Shift+Y`（录制期不拦截全局 `Esc`）；仅内嵌 `Geist Mono` / `Cal Sans` 拉丁数字子集（~50 KB）配系统中文无衬线字体 |

> **产品需求保留说明**：审理意见 P2-2/P2-3 曾建议砍掉码率调节并将麦克风/另存大幅延后，但鉴于用户在需求定义阶段已明确要求 **「唤醒后可设置窗口大小、帧率、码率 + 可选麦克风 + 指定路径另存（默认不存）」**，V2 保留这组完整能力，同时采用审理给出的安全与编码处方（宽 VBV 缓冲、原生路径选择、精确音画缓冲对齐）消除工程隐患。

---

## 1. 性能、体积与延迟指标口径（附测量前提）

所有指标均绑定明确测量条件，且遵循 **「UI 文字可读性优先于极端体积压缩」** 原则：

| 指标维度 | 目标值 | 测量条件与工程机制 |
| :--- | :--- | :--- |
| **典型体积（极省档）** | **80 KB – 250 KB / 10s** | 条件：`1280×720` 物理像素、IDE/网页局部交互（≤30% 帧间变化）、`2 fps`、CRF 30、静音。注：若全屏连续高速滚动代码（每帧全变），允许升至 `500–900 KB` 以保 12px 文字可读（除非用户手动开启码率硬上限） |
| **录制期 CPU 占用** | **< 2%（均值）** | 条件：现代 6 核以上处理器、`1080p @ 2–5 fps`、`libx264 -preset slow -threads 2` |
| **后台内存开销** | **冷待机 < 20 MB；保温期 ~85–120 MB** | Rust 守护主进程常驻 `< 20 MB`；首次唤醒创建 WebView 后保温 **5 分钟**（期间再次唤醒 `≤ 150 ms`），5 分钟无操作自动销毁 WebView 窗口回归 `< 20 MB`；首次冷唤醒目标 `≤ 600 ms`（`visible: false` 首帧就绪再显示，零白闪） |
| **停录到就绪延迟** | **p95 < 800 ms** | 从按下停止热键 → `stdin "q\n"` 刷盘 `.part.mkv` → `-c copy +faststart` 重封装 `.mp4` + 生成首帧小图 → 写入剪贴板与原子落入缓存目录 |
| **磁盘策略** | **不写用户工作目录 · 租约过期自动回收** | 默认仅写入平台私有缓存目录（Linux 直接驻留 `$XDG_RUNTIME_DIR` 内存盘）；**仅当用户开启「另存为」并选定目标路径时才持久化保存** |

---

## 2. 总体系统架构（纯 Rust 单一工作区 + 单一 Vite 前端）

去掉全部 Python / Node 运行时依赖，整个插件由 **1 个 Cargo Workspace（产出 2 个轻量原生二进制）+ 1 个 Vite 前端工程 + FFmpeg 独立可执行文件 Sidecar** 构成：

```mermaid
flowchart TB
    subgraph UI["单一 Vite 前端工程 (ui/ · shadcn/ui + Tailwind v4)"]
        OV_HTML["overlay.html\n(选区叠加层与迷你录制控制条)"]
        APP_HTML["dist/app.html (< 1 MiB 单文件)\n(Antigravity MCP App 侧边栏/全局视图)"]
    end

    subgraph RUST["单一 Rust Cargo Workspace"]
        CORE["crates/clipper-core\n(配置模型 · 偶数物理坐标换算 · FFmpeg 命令器 · 租约式环形缓存 · IPC 协议)"]
        DAEMON["crates/clipper-daemon (Tauri v2)\n(单实例托盘 · 全局热键 · 两阶段叠加窗 · FFmpeg 监管 · 原生剪贴板与保存框)"]
        MCP_BIN["crates/clipper-mcp (stdio 二进制)\n(MCP Tools + ui:// 资源服务 · 零外部运行时依赖)"]
    end

    CORE --> DAEMON
    CORE --> MCP_BIN
    OV_HTML --> DAEMON
    APP_HTML --> MCP_BIN

    DAEMON <-->|"OS 私有本地管道\nWin: Named Pipe (当前用户 SID DACL)\nmacOS/Linux: Unix Socket (0600)"| MCP_BIN
    DAEMON -->|"JobObject / PDEATHSIG 监管"| FFMPEG["固定版本 FFmpeg Sidecar\n(内嵌 PerMonitorV2 DPI Manifest)"]
    FFMPEG -->|"1. 录制 .part.mkv\n2. copy 重封装 +faststart .mp4"| RING["私有环形缓存目录 (0700)\n<id>.mp4 + <id>.jpg + <id>.json"]
    DAEMON -.->|"仅用户开启另存时"| EXPORT["用户指定目标路径 (.mp4)"]
    DAEMON -->|"CF_HDROP / NSPasteboard / X11 Selection"| CLIPBOARD["系统剪贴板 (可开关)"]
    MCP_BIN <-->|"stdio JSON-RPC"| AGY["Antigravity Host\n(MCP App 面板 + get_latest_clip + read_file)"]
```

---

## 3. 核心工程设计规范（已消解全部 P0/P1 风险）

### 3.1 两阶段叠加窗状态机与混合高 DPI 映射

#### A. 显示器与物理像素映射（V1 单屏内框选）
1. 唤醒时枚举所有显示器，在鼠标所在（或每个）显示器按其 `bounds` 创建无边框透明窗（严禁使用 `fullscreen: true`，规避 macOS Spaces 切换与 Windows DWM 闪烁）。
2. V1 将拖拽选区钳制在起始显示器边界内（跨显示器拼接移入 Backlog）。
3. 前端仅上报显示器 ID 与 CSS 逻辑坐标；Rust `clipper-core` 统一换算并**向内吸附到偶数物理像素**：
   $$X_{\text{phys}} = 2 \cdot \left\lfloor \frac{x_{\text{css}} \cdot s}{2} \right\rfloor, \quad W_{\text{phys}} = \max\left(64,\; 2 \cdot \left\lfloor \frac{w_{\text{css}} \cdot s}{2} \right\rfloor\right)$$
   保证在 `100% / 125% / 150% / 200%` 任意缩放及副屏负坐标下零重采样糊字、零奇数编码报错。

#### B. 两阶段窗口切换（不抢焦点 + 零边框渗入）
1. **阶段 1 — 选区配置态（Selection State）**：
   - 弹出前记录当前系统前台窗口句柄（Win `GetForegroundWindow` / macOS `frontmostApplication`）。
   - 全屏遮罩窗可交互，支持拖拽框选、8 控点调尺寸，工具条可直接调整：**窗口像素大小 `W×H` / 等比缩放系数、帧率 `FPS`、码率上限 `kbps`（或纯 CRF 档位）、麦克风开关、另存路径开关**。
   - 仅在此阶段响应 `Esc` 退出框选。
2. **阶段 2 — 录制态（Recording State）**：
   - 用户点击「开始录制」（或按回车/主热键）瞬间：**隐藏/销毁全屏遮罩窗，立即将焦点归还给原前台窗口**，确保被录软件的弹出菜单、Hover 提示框与光标状态不被打断。
   - **选区指示框**：切换为围绕采集区外侧的 **4 条独立纯原生穿透细条窗**（`WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`），绘制在采集物理矩形**外侧 ≥ 2 物理像素处**（几何硬隔离，杜绝高 DPI 抗锯齿渗入成片）。
   - **浮动控制胶囊窗**：独立无激活小窗（`WS_EX_NOACTIVATE` / macOS `NSPanel` `nonactivatingPanel` + `canJoinAllSpaces` + `fullScreenAuxiliary`），默认置于选区下方外侧 `6px`；若选区贴近屏幕底边则自动上翻至选区上方外侧，全屏录制时自动退避至副屏或收进系统托盘。
   - **双重防自遮挡**：除几何外扩隔离外，Windows 10 2004+ 统一对指示框窗与控制胶囊窗开启 `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)`（Tauri `set_content_protected(true)`），即使控制胶囊不得已叠放在全屏选区内也**完全透明不入画**。
   - **热键安全**：默认主热键设为 **`Ctrl+Shift+Y`**（避开 Windows `Alt+Shift` 输入法切换冲突，支持自定义与冲突提示）；**录制态绝不注册全局 `Esc`**，仅用 `Ctrl+Shift+Y` 或点击控制条「停止 / 取消」结束。

---

### 3.2 跨平台 FFmpeg 采集、编码与零坏片停录管线

#### A. 本机已核实的平台采集命令与编码配方
> 已在本机 `FFmpeg 8.0.1` 实测确认 `ddagrab` 支持 `output_fmt=bgra`（8-bit BGRA，规避 HDR 10-bit/FP16 屏报错）与 `allow_fallback=1`。

- **Windows 主路径（DXGI Desktop Duplication）**：
  - Rust 通过 `IDXGIFactory1::EnumAdapters1` → `IDXGIAdapter1::EnumOutputs` 读取 `DXGI_OUTPUT_DESC.DesktopCoordinates`，与目标显示器物理矩形精确匹配出适配器及 `output_idx`（兼容核显+独显混合输出笔记本）。
  ```text
  ffmpeg -hide_banner -nostats -loglevel warning -progress pipe:1
    -thread_queue_size 512
    -f lavfi -i "ddagrab=output_idx=N:framerate=FPS:offset_x=X:offset_y=Y:video_size=WxH:draw_mouse=1:output_fmt=bgra:allow_fallback=1"
    [若开启麦克风: -thread_queue_size 512 -f dshow -audio_buffer_size 50 -i audio="@device_cm_..."]
    -vf "hwdownload,format=bgra,[仅当超最大边或手动缩放时: scale=W_out:H_out:flags=bicubic,]format=yuv420p"
    [若开启麦克风: -af "aresample=async=1:first_pts=0" -c:a aac -ac 1 -ar 16000 -b:a 24k]
    [若关闭麦克风: -an]
    -fps_mode cfr -c:v libx264 -preset slow -crf CRF
    [仅当用户指定码率上限 R kbps 时追加: -maxrate Rk -bufsize (6*R)k]
    -g (10*FPS) -bf 2 -threads 2 -x264-params "rc-lookahead=(2*FPS)"
    -colorspace bt709 -color_primaries bt709 -color_trc bt709
    -t 180 -f matroska "<clip_id>.part.mkv"
  ```
- **Windows 降级路径**：当 `ddagrab` 初始化失败（如跨 GPU 限制或远程桌面会话）时自动切换 `-f gdigrab`（自带 `ffmpeg.exe` 嵌入 `PerMonitorV2` Manifest 确保物理像素对齐）。
- **macOS 路径**：每次录制前动态执行 `-f avfoundation -list_devices true` 解析当前屏幕设备索引（防止外接 iPhone/摄像头改变序号），以 `-f avfoundation -capture_cursor 1 -framerate FPS -i "<screen_idx>:<mic_idx|none>"` 配合物理坐标 `crop=W:H:X:Y` 采集。守护进程通过 `open -a` / LaunchAgent 独立启动并维持稳定代码签名，确保 macOS TCC 录屏与麦克风权限归属正确。
- **Linux 路径（V1 明确限定 X11）**：X11 会话下使用 `-f x11grab -framerate FPS -video_size WxH -i :0.0+X,Y`（音频 `-f pulse`）。启动时检测 `XDG_SESSION_TYPE == "wayland"` 则明确弹窗提示「V1 暂仅支持 X11，Wayland Portal 后端见后续版本」，绝不静默录制黑屏。

#### B. 参数预设与用户自定义映射
唤醒后工具条支持一键预设或直接修改 **窗口宽高 `W×H`（或缩放 `100%/75%/50%`）、帧率 `1–30 fps`、码率上限 `kbps`（含「自动/无硬顶 CRF」与手动 `150k–3000k`）**：
- **极省档（默认）**：`2 fps` · `CRF 30`（默认不设窄 VBV 保护首帧文字锐度；可选 `250 kbps` 软顶，`bufsize 1500k`）· 最大长边 `1280px`（超限用 `bicubic` 等比缩放，杜绝 `lanczos` 文字振铃，未超限 `1:1` 直出）。
- **交互档**：`5 fps` · `CRF 27` · 最大长边 `1600px`（适合悬停菜单、弹窗切换、拖拽交互；若 M0 探针证实目标模型抽帧固定为 1fps，将在 UI 提示高帧率主要服务于快闪瞬态捕捉）。
- **自定义档**：开放精确 `W×H` 输入、任意帧率（`1–30 fps`）与手动码率上限 `R kbps`（自动计算 `bufsize = 6R`）。*注：文档与 UI 明确告知 `yuv420p` 4:2:0 色度抽样对极细纯红/纯蓝语法高亮小字会有轻微边缘柔化，属全平台解码兼容性的合理折中。*

#### C. 两段式抗崩溃落盘与孤儿进程防护
1. **双线程管道排空**：独立异步任务持续消费 FFmpeg `stderr`（错误告警）与 `stdout`（`-progress pipe:1` 实时解析已编码帧数、时长与字节数驱动 UI 跳字），杜绝管道写满阻塞。
2. **优雅停录 + MKV→MP4 秒级重封装**：
   - 停止时向 `stdin` 写入 `"q\n"` 并 `flush`，等待最多 `3s`；即便超时强杀，已写入的 `<id>.part.mkv` 依然结构完整。
   - 若总帧数 `< 1`（如 `0.3s` 误触），直接判定为取消并清理临时文件。
   - 正常收尾后立即执行 `ffmpeg -i <id>.part.mkv -c copy -movflags +faststart <id>.part.mp4`（几百 KB 耗时 `< 80 ms`），同时抽首帧生成 `<id>.jpg` 缩略图（供 MCP 面板 `data:image/jpeg` 零开销展示），最后先写 `<id>.json` 再原子重命名 `<id>.mp4` 并删除 `.part.mkv`。
3. **防静默孤儿录屏**：Windows 将 FFmpeg 子进程绑定至带 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 的 Job Object 并以 `CREATE_NO_WINDOW` 启动；Linux 设置 `prctl(PR_SET_PDEATHSIG, SIGTERM)`；全平台叠加 `-t 180`（最长 3 分钟，可在设置调高）硬上限，守护进程即使崩溃也绝不遗留后台偷录进程。

---

### 3.3 租约式私有环形缓存 + 显式「另存为指定 Path」

1. **平台私有缓存目录（替代不安全的共享 `/tmp`）**：
   - **Windows**：`%LOCALAPPDATA%\llm-clipper\ring\`
   - **macOS**：`~/Library/Caches/llm-clipper/ring/`（权限 `0700`）
   - **Linux**：`$XDG_RUNTIME_DIR/llm-clipper/ring/`（权限 `0700`，内核 `tmpfs` 内存盘，断电/注销自动消失）
   - *若 M0 验证发现 Antigravity `read_file` 读取工作区外 `%LOCALAPPDATA%` 会频繁弹权限确认，则支持在当前活跃工作区 `.llm-clipper/ring/`（自动加入 `.gitignore` 排除提示）按需建立硬链接/轻量副本。*
2. **无锁不可变单文件元数据**：
   - 彻底取消多写者共享 `ring_index.json`。每条切片对应独立的 `<clip_id>.json`、`<clip_id>.mp4`、`<clip_id>.jpg`，**仅守护进程拥有写权限与 GC 权限**；MCP 二进制在线时走 IPC 查询，守护进程未运行时直接只读扫描目录。
3. **租约式（Lease-Based）GC 防竞态规则**：
   - 每条切片初始租约为 `created_at + 30 min`；每当触发「复制到剪贴板」「MCP `get_latest_clip` 读取」「挂载到对话胶囊」时，自动将该片租约续期至 **`now + 30 min`**。
   - **GC 三不删铁律**：① 永远保留最新录制的一条；② 租约尚未过期的不删；③ 仍驻留在系统剪贴板中的不删（通过比对写入剪贴板时记录的 Win32 `GetClipboardSequenceNumber()` / macOS `NSPasteboard.changeCount`）。
   - **退出不误删**：守护进程退出时**不清空**缓存（防止用户录完退出工具后按 `Ctrl+V` 粘贴失效），改在守护进程启动时及每 5 分钟后台巡检淘汰无租约过期文件（硬上限最多保留 12 条防极端堆积）。
4. **显式「另存为至给定 Path」（默认关闭，指定才存）**：
   - 默认关闭：不向任何用户文档/桌面/项目目录写持久化文件。
   - 开启方式：用户在**原生框选工具条**或**托盘设置**中点亮「另存为」，通过系统原生目录/文件保存对话框选定目标路径（或在原生界面填入目标目录），录完自动复制一份持久化 `.mp4`（默认自动防重名追加时间戳，不静默覆盖已有文件）。录制完成后也可在侧边栏点击「另存此条…」调起守护进程的原生保存对话框。

---

### 3.4 安全控制面与双通道投喂大模型

#### A. 零网页攻击面的本地 IPC + 物理同意铁律
1. **弃用本地 HTTP 端口**：`clipper-mcp` 与 `clipper-daemon` 之间完全采用 OS 原生本地管道通信：
   - **Windows**：Named Pipe `\\.\pipe\llm-clipper-<CurrentUserSID>`，配置安全描述符 DACL 仅允许当前登录用户读写，并开启 `FILE_FLAG_FIRST_PIPE_INSTANCE | PIPE_REJECT_REMOTE_CLIENTS`。
   - **macOS / Linux**：位于 `0700` 私有目录下的 Unix Domain Socket（权限 `0600`）。
   - 任何浏览器网页、DNS Rebinding 或跨用户进程均无法连接该管道。
2. **物理同意铁律**：MCP 接口仅提供 `wake_overlay`（弹出框选窗等待用户确认）、`stop_recording`、`cancel_recording`、`get_latest_clip`、`trigger_native_save_dialog`——**绝不提供无人值守静默开始录屏的 `start` 接口**，彻底阻断提示词注入偷拍屏幕的可能。

#### B. 双通道投喂机制
1. **通道 A（系统剪贴板，可开关，默认开启）**：
   - 使用 Rust 原生调用写入文件剪贴板对象：Windows `OpenClipboard`（带 8 次指数退避重试防剪贴板管理器锁冲突）写入 `CF_HDROP` + `Preferred DropEffect = DROPEFFECT_COPY`；macOS `NSPasteboard` 写入 `NSURL` 文件引用；Linux X11 由守护进程持续持有 `CLIPBOARD` Selection 并同时提供 `text/uri-list` 与 `x-special/gnome-copied-files`。
   - 支持直接粘贴进 Antigravity 聊天框及支持视频上传的客户端（如 Gemini Web；注：针对不支持直接传视频的模型如 Claude，已在 Roadmap 规划「一键导出关键帧拼图网格 PNG」后备模式）。
2. **通道 B（Antigravity 专属插件：MCP Server + MCP App + Skill）**：
   - **`clipper-mcp` 工具设计**：
     - `open_clipper()`（`model` + `app`，挂载 `aux_pane` 与 `global` 双入口，指向 `ui://llm-clipper/app.html`）：打开侧边栏面板并返回状态快照与最近切片元数据（内联 `<id>.jpg` 小尺寸缩略图 `data:image/jpeg;base64,...`，总响应严格控制在 `< 100 KB`，远低于 1 MiB 上限）。
     - `get_latest_clip(count: int = 1)`（`model` + `app`）：续期租约并返回最新切片的绝对路径、分辨率、帧率、时长、体积与 `expires_at`；配合内置 `skills/llm-clipper/SKILL.md` 与 `rules/AGENTS.md`，用户只需说 **「看我刚录的视频」**，Agent 自动调 `get_latest_clip` → 调 `read_file` 原生读取该 `.mp4`（若文件已过期不存在，明确提示用户重录）。
     - `wake_clipper_overlay()`（`model` + `app`）：一键唤醒原生框选层（如果守护进程未启动，在 Windows/Linux 下直接拉起独立进程，在 macOS 下通过 `open -a` 拉起以保持独立 TCC 权限归属）。
     - 前端专属工具（`visibility: ["app"]`）：`app_get_state`、`app_copy_clip`、`app_save_clip_dialog`、`app_purge_expired`。采用 **单一配置写源原则**：采集参数统一在原生侧（叠加工具条/托盘）修改并落盘，MCP 面板实时同步展示并专注负责「预览回放缩略图、一键挂载 `app.updateModelContext()` 胶囊、复制文件/路径、触发原生另存为」。

---

## 4. UI 视觉与工程规范（遵循 `shadcn-gui` 且瘦身打包）

1. **单一前端目录 `ui/`**：共用一套 `shadcn/ui` 组件（`Button`, `Card`, `Badge`, `Tabs`, `Select`, `Input`, `Switch`, `Tooltip`）与纯中性色板（浅色 `#f4f4f4` 画布 + `#fafafa` 卡片 + `#e2e2e4` 细边框；深色 `#09090b` 画布 + `#18181b` 卡片；状态色严格区分 `success` 绿 = 就绪/录制中、`warning` 琥珀 = 守护离线、`destructive` 红 = 采集异常）。
2. **全简体中文与字体子集优化**：界面文案统一简体中文；不打包体积庞大的中文字库，仅离线打包 `Geist Mono` 与 `Cal Sans` 的拉丁/数字 WOFF2 子集（合计 `< 60 KB`，所有数值强制 `tabular-nums`），中文统一回退 `"PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif`，确保 `dist/app.html` 单文件体积 `< 350 KB`（远低于 `1 MiB` 红线）且零外部请求。
3. **精炼叠加工具条（One Element, One Job）**：
   - 默认收拢态仅一行 `h-8` (`32px`)：`[极省 2f | 交互 5f | 自定义]` 滑动胶囊 + 实时偶数组装像素尺寸 `1280×720` + `Mic` 图标开关 + `另存` 图标开关（开启时右侧平滑展开目标路径胶囊） + 主按钮 `开始录制 (Enter)`。
   - 切到 `自定义` 时行内平滑展开 `W×H / 缩放`、`FPS`、`码率上限 kbps` 微调框；录制中平滑切换为 `● 00:08 · 148 KB · 停止 (Ctrl+Shift+Y)` + `取消`。

---

## 5. 目录结构定稿 (`<repo>`)

```text
<repo>\
├── Cargo.toml                      # Rust Workspace (clipper-core, clipper-daemon, clipper-mcp)
├── crates/
│   ├── clipper-core/               # 偶数物理坐标换算、FFmpeg 命令构建、租约缓存、NamedPipe/UDS IPC 协议
│   ├── clipper-daemon/             # Tauri v2 守护进程 (两阶段窗口、DXGI/TCC 枚举、JobObject、原生剪贴板/保存框)
│   └── clipper-mcp/                # 纯 Rust stdio MCP Server 二进制 (服务 tools 与 ui://llm-clipper/app.html)
├── ui/                             # 单一 Vite + React 19 + Tailwind v4 + shadcn/ui 前端工程
│   ├── overlay.html                # 守护进程选区与控制条入口
│   ├── app.html                    # Antigravity MCP App 入口 (经 vite-plugin-singlefile 输出至 ../dist/app.html)
│   └── src/
├── bin/                            # 平台固定版本 FFmpeg Sidecar (含 PerMonitorV2 DPI Manifest 及 GPL 许可说明)
├── plugin.json                     # Antigravity 插件清单 (name: "llm-clipper")
├── mcp_config.json                 # 直接指向 ${PLUGIN_ROOT}/bin/clipper-mcp(.exe)
├── assets/
│   └── logo.svg                    # 128×128 高对比度插件图标
├── skills/
│   └── llm-clipper/SKILL.md        # 引导 Agent 调用 get_latest_clip + read_file 的技能文件
├── rules/
│   └── AGENTS.md                   # 录屏读取与过期重录提示规则
├── scripts/
│   ├── install_plugin.ps1          # Windows 原地覆盖热更新脚本 (Copy-Item -Force，严禁删根目录防句柄锁)
│   └── install_plugin.sh           # macOS / Linux 安装脚本
├── docs/
│   ├── TECH_PLAN_V1.md             # V1 初稿
│   ├── REVIEW_FABLE.md             # CC Fable 5.2 审理报告
│   ├── TECH_PLAN_V2.md             # 本文档 (V2 定稿)
│   └── ROADMAP.md                  # 待开发演进路线
└── tests/                          # 1px 彩色靶图无渗入像素断言 + 体积/可读性回归 + MCP stdio JSON-RPC 测试
```

---

## 6. 风险前置的分阶段开发计划（M0 → M5）

抛弃 V1「一开始三平台铺摊子、核心假设留到最后验证」的倒置顺序，改为 **风险前置、纵向打通、逐平台加固**：

| 阶段 | 核心交付内容 | 硬性验收标准 |
| :--- | :--- | :--- |
| **M0 地基实测验证**（开工前 0.5–1 天） | 1. 用本机 FFmpeg 手工生成 2fps/5fps、含/不含 16kHz 语音、静态/滚动 12px 代码样片放入 `%LOCALAPPDATA%\llm-clipper\ring`；<br>2. 在 Antigravity 实测 `read_file` 读取该路径视频的授权行为、12px 文字复述准确率、音轨识别效果及 `tune` 参数对比；<br>3. 实测 Rust MCP 二进制向 Antigravity 返回 `ui://` `_meta` 握手与 WebView2 冷/热唤醒耗时 | 输出 1 页 M0 实测结论表；所有地基假设全部拿到实证数据后再进入 M1 编码 |
| **M1 Windows 核心闭环纵向打通** | 搭建 Cargo Workspace（`core` + `daemon` + `mcp`）与 `ui/`；打通 Windows 单显示器 `Ctrl+Shift+Y` 热键 → 两阶段叠加窗（含 `WDA_EXCLUDEFROMCAPTURE`）→ `ddagrab` + `.part.mkv` → `+faststart .mp4` 重封装 → 私有目录缓存 → `CF_HDROP` 剪贴板粘贴 → `get_latest_clip` + Skill 对话读取 | 1. 在 Antigravity 直接说「看我刚录的视频」完整跑通；<br>2. **1px 彩色靶图自动化测试**逐像素断言四边零边框渗入；<br>3. 停止到可粘贴/可读 p95 `< 800 ms` |
| **M2 参数完备化与 Windows 全面加固** | 1. 叠加工具条完整支持调节**窗口大小 `W×H`、帧率、码率上限（宽缓冲 VBV）**、**原生路径「另存为」开关（默认不存）** 与 **16kHz 麦克风开关**；<br>2. 混合高 DPI 多屏矩阵（DXGI `EnumOutputs` 反查 + `gdigrab` 降级）；<br>3. 租约式 GC、Named Pipe 当前用户 DACL 鉴权、`JobObject` 防孤儿进程、5 分钟 WebView 保温回收 | 1. 通过 `100%+150%`、`100%+200%`、副屏左侧负坐标、竖屏四组 DPI 矩阵测试；<br>2. 模拟 `kill -9` 强杀守护进程/FFmpeg 后零孤儿进程且 `.part.mkv` 可恢复播放；<br>3. 拍手测试音画偏移 ≤ 1 个帧间隔；连续 50 次起停零坏片 |
| **M3 Antigravity MCP App 侧边栏面板** | 完成 `ui/app.html`（`shadcn-gui` 单文件 `< 1 MiB`），集成缩略图预览、`app.updateModelContext()` 胶囊挂载、原地形态复制按钮、触发原生另存框，以及 `install_plugin.ps1` 一键热更新与 JSON-RPC 集成测试 | `tsc --noEmit` 零报错；`dist/app.html < 350 KB` 且零外链；侧边栏与全局视图亮/暗主题切换正常 |
| **M4 macOS 跨平台适配** | `NSPanel` 非激活全屏辅助叠加窗、`avfoundation` 动态设备枚举、`open -a` 独立 TCC 权限归属引导、Developer ID 签名脚本、`NSPasteboard` 文件复制、`install_plugin.sh` | macOS 全屏 Space 上方可正常框选且不抢焦点；首次录屏/麦克风授权引导顺畅 |
| **M5 Linux (X11) 适配** | `x11grab` + PulseAudio 采集、X11 全局热键、守护进程持久持有 `CLIPBOARD` Selection（`text/uri-list` + `gnome-copied-files`）、Wayland 会话检测与清晰提示 | X11 桌面下快捷键录屏、剪贴板粘贴与 Antigravity 读取全链路通过 |

---

## 7. 贯穿全程的自动化工程纪律
1. **像素级零渗入回归测试**：在 `tests/` 内置标准测试靶图（四边各 1 物理像素纯洋红特征框），每次采集管线改动自动录 2 秒并抽帧断言画面内绝不出现指示框像素且靶图四边 1px 完整保留（同时验证无裁剪偏移、无重采样模糊）。
2. **体积与 OCR 可读性双门禁**：固定一组 12px/14px 中英文代码基准画面，自动化校验生成片体积与文字边缘清晰度。
