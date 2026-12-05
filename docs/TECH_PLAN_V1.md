# `llm-clipper` 技术路线与开发计划（V1 · Gemini 4 Carbon 初稿）

> **项目定位**：面向 Antigravity 与多模态大模型的跨平台极轻量屏幕切片录制插件（Global Hotkey + 区域框选 + 低帧率/低码率编码 + 环形临时缓存默认不落盘 + 剪贴板与 MCP Context 双通道直喂大模型）。  
> **目标目录**：`<repo>`（插件安装目标：`~/.gemini/config/plugins/llm-clipper/`）  
> **UI 标准**：严格遵循 `shadcn-gui` 规范（React 19 · TypeScript · Tailwind CSS v4 · Radix `shadcn/ui` · `lucide-react` · `Cal Sans` / `Geist` / `Geist Mono` 离线字体 · `vite-plugin-singlefile` `< 1 MiB` 单文件包）。

---

## 1. 核心设计目标与性能/体积预算

传统录屏软件面向「人类观看」（30–60 fps、4–10 Mbps，10 秒动辄 5–12 MB），而多模态大模型（如 Gemini）对屏幕视频的视觉理解默认以 **1–2 fps** 抽帧采样为主。`llm-clipper` 通过从采集源头匹配大模型的时空采样特性，把性能与容量开销压到极致：

| 指标维度 | 目标预算 | 核心技术手段 |
| :--- | :--- | :--- |
| **体积预算（10s UI 录屏）** | **80 KB – 300 KB**（默认预设） | `2–4 fps` + H.264 `yuv420p` + `-tune stillimage` / VBV 码率上限（`150k–300k`）+ 静态画面 P/B 帧零冗余 |
| **录制期 CPU 占用** | **< 2%**（2–4 fps 档位） | 每秒仅编码 2–4 帧；Windows 优先 GPU 桌面复制（`ddagrab`），macOS `avfoundation`，Linux `x11grab` / PipeWire |
| **后台待机开销** | **守护进程 < 15 MB RAM，0% CPU** | Tauri v2（Rust 原生宿主）常驻系统托盘与全局热键；框选叠加层 Webview 仅在唤醒时显示/激活 |
| **磁盘占用策略** | **默认 0 持久化落盘** | 默认写入系统临时环形缓存池（上限 `5` 条或 `25 MB` / `30 分钟` TTL 自动淘汰）；**仅当用户显式开启/指定 `Save As` 路径时才写入目标目录** |
| **喂给大模型的交互延迟** | **停止录制后 < 500 ms 可用** | FFmpeg `stdin` 优雅写入 `q` + `-movflags +faststart` → 同步写入系统剪贴板文件对象（`Ctrl+V`/`Cmd+V`）并通知 Antigravity MCP Server |

---

## 2. 总体系统架构（双端协同 · 全平台通用）

由于 Antigravity 的 MCP App 运行在严格沙箱化的隔离 iframe（`CSP: default-src 'none'`）中，无法单独注册操作系统级全局热键，也无法跨应用绘制桌面透明框选框。因此采用 **「跨平台原生轻量采集端（Tauri v2） + Antigravity 专属插件端（MCP Server + MCP App + Skill）」** 双端本地协同架构：

```mermaid
flowchart LR
    subgraph OS["跨平台桌面层 (Win / macOS / Linux)"]
        HK["全局快捷键\n(默认 Alt+Shift+V)"] --> OV["Tauri v2 透明框选叠加层\n+ 浮动参数条 (shadcn/ui)"]
        OV -->|"框选 W×H + FPS + 码率 + Mic + 另存路径"| REC["Rust Recorder Core\n(FFmpeg 跨平台管线)"]
        REC --> RING["临时环形缓存池\n(默认不持久化 · 自动 GC)"]
        REC -.->|"仅当指定路径时"| SAVE["用户指定 Save-As 路径"]
        REC --> CLIP["系统剪贴板 (文件对象)\n直接 Ctrl+V / Cmd+V 粘贴"]
    end

    subgraph AGY["Antigravity 插件层 (~/.gemini/config/plugins/llm-clipper)"]
        MCP["Python/Node MCP Server\n(llm_clipper)"]
        PANE["MCP App 侧边栏 / 全局面板\n(ui://llm-clipper/app.html · shadcn/ui)"]
        SKILL["Skill + Rules\n(说“看刚录的视频”自动触发)"]
        MODEL["Antigravity 大模型\n(原生 read_file 读视频 / Context 胶囊)"]
    end

    RING <-->|"本地状态索引 ring_index.json\n+ 本地回环控制端口 127.0.0.1"| MCP
    MCP <-->|"JSON-RPC postMessage\n(@modelcontextprotocol/ext-apps)"| PANE
    PANE -->|"updateModelContext / sendMessage"| MODEL
    SKILL -->|"调用 get_latest_clip 获取路径"| MCP
    MCP -->|"返回绝对路径"| MODEL
```

### 为什么采集端选 **Tauri v2 (Rust) + React (`shadcn/ui`)**？
1. **真正跨平台（Win / macOS / Linux）**：一套代码同时支持三大桌面系统的无边框透明叠加窗、多显示器坐标转换、系统托盘与全局热键（`tauri-plugin-global-shortcut`）。
2. **极致轻量**：复用系统自带 WebView（Win WebView2 / macOS WKWebView / Linux WebKitGTK），安装包仅 ~5–10 MB，远轻于 Electron（~180 MB）和 PySide6（~150 MB）。
3. **100% UI 组件复用**：采集端的「框选底部浮动控制条」与 Antigravity 侧边栏的「MCP App 面板」**共享同一套 `shadcn/ui` 组件与设计 Token**，视觉体验完全统一。

---

## 3. 核心技术路线详解

### 3.1 跨平台采集与编码管线（FFmpeg 适配矩阵）

启动时自动探测系统 `ffmpeg` 路径（环境变量 / WinGet / Homebrew / apt / 插件目录内置路径）并检测可用输入设备与编码器：

| 操作系统 | 视频区域采集方案 | 可选麦克风采集（默认关闭） | 编码器优先级 |
| :--- | :--- | :--- | :--- |
| **Windows** | 单屏优先 `ddagrab`（GPU 零拷贝）；跨显示器框选自动回退 `gdigrab`（支持虚拟桌面负坐标） | `-f dshow -i audio="<default_mic>"`（或 WASAPI） | 低帧率（≤10fps）优先 `libx264 -preset veryfast -tune stillimage`（文字边缘最清晰且体积最小）；高帧率可选 `h264_nvenc` / `h264_qsv` / `h264_amf` |
| **macOS** | `-f avfoundation -capture_cursor 1 -i "<screen_idx>:none"` + `-vf crop=w:h:x:y` | `avfoundation` 音频流 `:<mic_idx>` | 低帧率 `libx264`；高帧率 `h264_videotoolbox`（前置检查 Screen Recording / Mic TCC 权限） |
| **Linux** | **X11**: `-f x11grab -video_size WxH -i :0.0+X,Y`<br>**Wayland**: 通过 `xdg-desktop-portal` ScreenCast 获取 PipeWire 流并按框选裁剪（若系统装有 `wf-recorder` 可作后备） | PulseAudio / PipeWire (`-f pulse -i default`) | `libx264` / `h264_vaapi` |

#### 关键编码工程细节（防坑清单）
1. **奇数像素自动对齐（必做）**：用户手拖选区极易出现奇数宽高（如 `731×489`），直接送入 `yuv420p` 会导致编码器直接报错退出。统一注入滤镜链：
   ```text
   -vf "scale='trunc(min(iw,MAX_W)/2)*2':'trunc(min(ih,MAX_H)/2)*2':flags=lanczos,format=yuv420p"
   ```
   不仅解决奇数对齐，还支持按缩放系数（如 `1.0x` / `0.75x` / `0.5x` 或最大长边 `720p` / `1080p`）同步降采样。
2. **面向大模型的三档预设 + 自由参数调节**：
   - **`LLM 极省`（默认）**：最大边 `1280px` · **`2 fps`** · 目标码率 **`150 kbps`**（CRF 30 + `maxrate 200k`）· 麦克风关 → **10 秒约 80–160 KB**。
   - **`UI 交互`**：最大边 `1600px` · **`5 fps`** · 目标码率 **`350 kbps`**（CRF 27 + `maxrate 450k`）· 麦克风关 → **10 秒约 200–400 KB**。
   - **`动效诊断`**：原生尺寸（上限 `1920px`）· **`15 fps`** · 目标码率 **`800 kbps`** · 麦克风可选 → **10 秒约 600–950 KB**。
   - **`自定义 (Custom)`**：支持直接拖拽框选边角或输入精确 `W × H`、帧率 `1–30 fps`、码率 `100k–3000k`。
3. **极低代价语音旁白（可选开关）**：
   - 默认 `-an`（零音轨开销）。
   - 开启麦克风时：采用单声道人声窄带编码 `-ac 1 -ar 16000 -c:a aac -b:a 24k`，每秒仅增加 **~3 KB**，即可边指鼠标边向大模型口述复现逻辑。
4. **优雅停录防坏片**：
   - 严禁直接 `kill -9` / `TerminateProcess` 杀掉 FFmpeg（会导致 MP4 缺少 `moov` 原子无法读取）。
   - 通过子进程管道向 FFmpeg `stdin` 写入 `"q\n"`，等待进程写入 `+faststart` 头部正常退出（超时 3 秒再兜底终止）。

---

### 3.2 存储策略：环形临时缓存（默认不落盘） + 显式另存为

为了兼顾「默认不占硬盘」与「录完后用户过几十秒再粘贴或发消息仍可读到文件」：

1. **临时环形缓存池（Ephemeral Ring Buffer，默认行为）**：
   - 目录位置：`${OS_TEMP}/llm-clipper-ring/`（例如 Windows `%TEMP%\llm-clipper-ring\`，macOS/Linux `/tmp/llm-clipper-ring/`）。
   - 淘汰规则：最多保留最近 **`5` 个切片**、总大小不超过 **`25 MB`**、单文件存活不超过 **`30 分钟`**；每次新录完、守护进程启动/退出或点击面板「清空缓存」时立即执行淘汰清理。
   - 索引文件：`ring_index.json`（记录 `clip_id`、`temp_path`、`created_at`、`duration_sec`、`width`、`height`、`fps`、`bitrate_kbps`、`size_bytes`、`has_audio`、`saved_path`）。
2. **显式「另存为至指定 Path」（Opt-in Persistence）**：
   - 配置项包含 `save_enabled: boolean`（**默认 `false`**）与 `save_target_path: string`。
   - **关闭状态（默认）**：仅写入上述临时环形池，绝不污染用户工作目录或桌面。
   - **开启状态**：
     - 若 `save_target_path` 为**目录**，录完自动按 `clip_YYYYMMDD_HHMMSS.mp4` 复制到该目录；
     - 若 `save_target_path` 为具体 `.mp4` **文件路径**，写入该指定路径；
     - 同时在录制完成后的浮窗与 Antigravity 侧边栏提供单次 **「另存此条…」** 快捷操作（事后决定保留某条重要录屏）。

---

### 3.3 双通道投喂大模型设计（Clipboard + Antigravity MCP/Skill）

#### 通道 A：系统剪贴板原生文件复制（全平台大模型通用）
- 录完后自动将生成的 `.mp4` 写入系统剪贴板的**文件引用格式**（而非纯路径文本）：
  - **Windows**：Win32 `CF_HDROP`（在 Antigravity 聊天框、网页版 Gemini/ChatGPT/Claude、通讯软件中直接按 `Ctrl+V` 即可作为文件附件粘贴）。
  - **macOS**：`NSPasteboard` `public.file-url` / `NSFilenamesPboardType`（直接 `Cmd+V`）。
  - **Linux**：X11 `xclip`/`wl-copy` 写入 `text/uri-list` (`file:///...`)。
- 同时在 UI 提供一键切换/复制 `@<绝对路径>` 文本模式，方便终端 CLI 用户直接粘贴路径。

#### 通道 B：Antigravity 专属原生联动（零粘贴体验）
1. **MCP Server (`server/mcp_server.py`)**：
   - **模型可见工具（`visibility: ["model", "app"]`）**：
     - `open_clipper()`：打开 `ui://llm-clipper/app.html` 侧边栏/全局视图（带 `aux_pane` 与 `global` 双入口），返回当前守护进程状态、预设与最新切片元信息。
     - `get_latest_clip(count: int = 1)`：返回最近录制切片的绝对路径、时长、分辨率、帧率、文件大小（KB）、是否含语音。Agent 拿到路径后直接调用 Antigravity 内置 `read_file(Path=...)` 原生读取视频。
     - `wake_clipper_overlay(preset: str | None = None)`：即使系统热键与其他软件冲突，用户也可在对话或侧边栏一键唤醒桌面框选器。
   - **仅前端可见工具（`visibility: ["app"]`）**：
     - `app_get_state()`、`app_update_settings(...)`、`app_control_recording(action="wake"|"start"|"stop"|"cancel")`、`app_copy_clip(clip_id, mode="file"|"path")`、`app_save_clip_as(clip_id, target_path)`、`app_purge_ring()`、`app_get_clip_poster(clip_id)`（注意：严格遵守 MCP `CallToolResult < 1 MiB` 限制，视频预览缩略图采用首帧轻量 JPEG/WebP Data URI，避免将大体积 MP4 Base64 塞入 Trajectory）。
2. **MCP App Context 胶囊注入（`updateModelContext`）**：
   - 在侧边栏点击某条切片的 **「挂载到下一条消息 (Attach Context)」** 时，调用 `@modelcontextprotocol/ext-apps` 的 `app.updateModelContext()`（先通过 `app.getHostCapabilities()` 检测当前视图是否支持），将切片路径与规格注入下一条对话消息提示胶囊；或点击 **「立即发送分析」** 调用 `app.sendMessage()`。
3. **插件内置 Skill (`skills/llm-clipper/SKILL.md`) 与 Rule (`rules/AGENTS.md`)**：
   - 约定触发词：当用户说「看我刚录的视频」「分析最新录屏」「刚录了一段复现」时，Agent 自动先调 `get_latest_clip` 拿到 `temp_path`（或 `saved_path`），随即调用 `read_file` 直接读取该 `.mp4` 文件分析画面与旁白。

---

## 4. UI 视觉与交互设计规范（严格对齐 `shadcn-gui`）

全部界面统一采用**简体中文**（不混杂中英标签），遵循 Linear / Vercel Geist 高密度低噪点风格：

### 4.1 桌面框选叠加层 + 浮动控制条（Overlay HUD）
按下全局快捷键（默认 `Alt+Shift+V`，可在面板修改）后唤醒：
- **框选区**：四周遮罩暗化，选区边框 `1px` 高对比度实线 + 8 个拖拽控点；左上角 `Geist Mono` `tabular-nums` 实时角标显示 `728 × 464 px · 缩放 1.0x`。录制中选区外框变为 `success` 绿或醒目状态边框（不遮挡选区内像素，控点外移 `2px` 避免录进画面）。
- **紧贴选区下方的单行紧凑工具条（高度对齐 `h-8` / `32px`，圆角 `rounded-lg`，纯边框无厚重阴影）**：
  1. **预设分段滑块 (`TabsList` 带平滑滑动胶囊)**：`极省 2f` | `交互 5f` | `动效 15f` | `自定义`
  2. **参数微调 (`Custom` 展开或紧凑 `Select`/`Input`)**：尺寸缩放（`100%` / `75%` / `50%` 或直接输入 `W×H`）、帧率 `FPS`、码率 `kbps`（全部 `tabular-nums`）
  3. **麦克风图标开关 (`size-7` toggle + Tooltip)**：`MicOff`（默认静音）↔ `Mic`（16kHz 语音旁白）
  4. **另存路径折叠开关 (`FolderOutput` toggle)**：默认关闭（仅临时环）；点亮后展开单行目标路径输入/浏览框
  5. **主操作按钮**：`开始录制`（回车 / 空格直达）→ 录制中平滑过渡为实时计时与预估体积 `● 00:06 · 112 KB · 停止 (Alt+Shift+V)` + `取消 (Esc)`

### 4.2 Antigravity MCP App 侧边栏面板 (`420px–600px` 自适应全屏)
遵守 **"One Element, One Job"** 零冗余原则，自上而下仅保留 4 个高信噪比模块：
1. **单行顶栏 (`h-8`)**：应用标题（`Cal Sans`）+ 唯一状态点（`success` 绿 = 录制守护在线 / 录制中，`warning` 琥珀 = 守护未启动附一键拉起）+ 热键徽标 `Alt+Shift+V` + 主按钮 `唤醒框选`。
2. **紧凑核心指标条 (`grid-cols-3`, `tabular-nums`)**：
   - `当前配置`（如 `2 fps · 150 kbps · 静音`）
   - `最新切片`（如 `142 KB · 8.5s`，无切片时稳定显示 `0 KB · --` 零态骨架）
   - `临时缓存池`（如 `2 / 5 条 · 0.3 MB` + 内联 `清空` 按钮）
3. **默认参数与存储配置卡 (`Card`)**：预设切换、分辨率上限/缩放、帧率、码率、麦克风默认状态、全局热键设置、以及 **「默认另存到指定路径」开关 + `Input` 路径框**（默认关闭，标注“默认仅存临时环形缓存，自动清理不占磁盘”）。
4. **最近切片列表 (`Table` / 紧凑卡片列表，最多 5 条)**：首帧缩略图 + 分辨率/帧率/时长/体积（`tabular-nums`）+ 原地形态反馈按钮：
   - `复制文件` → 点击原地变为 `✓ 已复制`（1.5s 恢复）
   - `挂载到对话`（仅当 `hostCapabilities.updateModelContext` 存在时显示）
   - `另存为…`（展开行内路径保存框或触发系统保存对话框）

---

## 5. 目录结构规划 (`<repo>`)

```text
<repo>\
├── plugin.json                     # Antigravity 插件清单 (name: "llm-clipper")
├── mcp_config.json                 # MCP Server 启动配置 (${PLUGIN_ROOT}, ${PLUGIN_DATA})
├── assets/
│   └── logo.svg                    # 128×128 10% 安全边距高对比度图标
├── skills/
│   └── llm-clipper/
│       └── SKILL.md                # 引导 Agent 自动读取最新录屏的技能说明
├── rules/
│   └── AGENTS.md                   # 录屏上下文交互规则
├── server/
│   ├── mcp_server.py               # Python MCP Server (对接守护进程 HTTP/状态文件 + MCP App 资源)
│   └── clipboard_helper.py         # 跨平台剪贴板与环形缓存 GC 兜底工具
├── packages/
│   └── ui-shared/                  # 共享 shadcn/ui 组件库 + Tailwind v4 Token + OFL 字体配置
├── web-mcp-app/                    # Antigravity MCP App 前端 -> 构建产物 ../dist/app.html (< 1 MiB)
├── desktop-daemon/                 # Tauri v2 跨平台系统托盘 + 全局热键 + 透明框选叠加层 + FFmpeg 引擎
│   ├── src-tauri/                  # Rust 核心 (capture, ffmpeg_pipeline, ring_buffer, clipboard, local_api)
│   └── src/                        # 框选叠加层前端 (复用 ui-shared)
├── scripts/
│   ├── install_plugin.ps1          # Windows 热更新安装脚本 (Copy-Item 原地覆盖，防目录锁)
│   └── install_plugin.sh           # macOS / Linux 安装脚本
├── docs/
│   ├── TECH_PLAN_V1.md             # 本文档 (V1)
│   ├── REVIEW_FABLE.md             # CC Fable 审理报告
│   ├── TECH_PLAN_V2.md             # 吸收审理意见后的 V2 定稿
│   └── ROADMAP.md                  # 待开发方向记录（含“一键吸附/跟踪特定应用窗口”）
└── tests/                          # MCP JSON-RPC 协议集成测试 & FFmpeg 体积/编码回归测试
```

---

## 6. 分阶段开发计划与验收标准

### Phase 1：跨平台采集内核与临时环形缓存（M1）
- 实现 FFmpeg 设备/编码器自检、Win/macOS/Linux 命令构建器、奇数分辨率偶数化滤镜、优雅停录（`stdin "q\n"` + `+faststart`）。
- 实现临时环形缓存池（`ring_index.json`、容量/条数/TTL 自动 GC）与可选 `Save-As` 另存逻辑。
- 实现三平台系统剪贴板文件对象写入（Win `CF_HDROP` / macOS `public.file-url` / Linux `text/uri-list`）。
- **验收标准**：在 1080p 区域下实测 `LLM 极省 (2fps, 150k)` 录制 10 秒视频，输出 `.mp4` 体积 **< 300 KB**，可正常播放，按 `Ctrl+V` 能作为文件粘贴，且默认不往项目或用户目录落盘。

### Phase 2：Tauri v2 全局热键与透明框选叠加层（M2）
- 搭建 `desktop-daemon`：托盘常驻、全局快捷键注册与防冲突提示、全屏透明框选交互（新建框选、8 控点调整大小、平移、记住上次框选尺寸）。
- 基于 `shadcn/ui` 构建选区底部单行浮动工具条（预设胶囊、W×H、FPS、码率、麦克风开关、另存路径开关、录制中实时计时与体积估算）。
- 暴露仅监听 `127.0.0.1` 的轻量控制接口供 MCP Server 唤醒与同步状态。
- **验收标准**：按快捷键 < 150 ms 弹出框选层；录制框自身边框不被录进成片；待机内存稳定在低占用区间。

### Phase 3：Antigravity MCP App 面板与插件打包（M3）
- 基于 `shadcn-gui` 构建 `web-mcp-app`，通过 `vite-plugin-singlefile` 打包 `dist/app.html`（体积 `< 1 MiB`、零外部 URL、亮暗色双主题适配）。
- 实现 `server/mcp_server.py`、`plugin.json`、`mcp_config.json`、`skills/llm-clipper/SKILL.md`、`rules/AGENTS.md` 与 `install_plugin.ps1` / `.sh`。
- 打通 `app.updateModelContext()` 胶囊挂载与 `get_latest_clip` + `read_file` 直读闭环。
- **验收标准**：
  1. `tsc --noEmit` 零错误，`dist/app.html < 1 MiB` 且无外链；
  2. MCP stdio JSON-RPC 集成测试（`initialize`、`resources/read`、`tools/list`、`tools/call`）全部通过；
  3. 在 Antigravity 对话中实测说「看我刚录的视频」，模型能自动定位临时环最新 `.mp4` 并准确复述视频中的画面操作。

---

## 7. 待开发方向（Roadmap / Backlog）

已按需求归档至二期演进方向（不在 MVP 首版阻塞主链路）：
1. **一键吸附 / 跟踪特定应用窗口（Window Pin & Follow）**：
   - 唤醒框选时鼠标悬停自动高亮底层应用窗口边界（Win `EnumWindows`+`DwmGetWindowAttribute` / macOS `CGWindowListCopyWindowInfo` / Linux X11/Wayland 窗口句柄），单击即可吸附该窗口尺寸；进阶支持窗口移动时动态跟随或原生单窗口捕获（如 Windows Graphics Capture `HWND` 捕获，即使被其他窗口遮挡也能只录目标窗口）。
2. **录制期鼠标点击涟漪与按键字幕叠加（Click & Keystroke Telemetry）**：
   - 在极低帧率（如 `2 fps`）下，快速点击可能落在两帧之间；后续可在采集层合成轻量视觉点击波纹或把点击坐标时间轴写入切片伴随元数据 JSON，进一步提升大模型对瞬间点击动作的定位精度。
3. **智能静音帧抽稀（VFR / `mpdecimate` 自适应帧率）**：
   - 针对用户思考停顿场景，自动跳过完全静止的重复帧，将 60 秒长流程录屏进一步压缩至百 KB 级。
