# `llm-clipper` TECH_PLAN_V1 审理报告（CC Fable 5.2）

> **审理模型**：`claude-fable-5-2`（Claude Code `--effort high`）  
> **审理对象**：`docs/TECH_PLAN_V1.md`（Gemini 4 Carbon 初稿）

---

**结论：方向成立，但按 V1 原样开工会在 M1 就踩中多个必然失败点，不建议直接开工。** 主要问题有三类：通道 B 的地基假设没有验证；FFmpeg 配方里有几处会直接报错或静默失效的硬错误；「一套代码三平台同时交付」低估了叠加窗、采集、权限的平台分叉。

本报告基于文档全文和我对 Tauri、FFmpeg、各平台 API 的了解。我本想在本机跑 `ffmpeg -h filter=ddagrab` 等命令核对选项名，但 Bash 被会话权限拒绝，所以没有做任何实测。Antigravity 的行为我也无法核实。凡标「待实测」的条目请在 M0 验证。

---

## P0 阻断性缺陷（必改）

### P0-1 通道 B 的地基假设未经验证

整条「零粘贴」链路依赖四个未证实的前提：

- Antigravity 的 `read_file` 能把 `.mp4` 当视频送进模型。
- `read_file` 允许读工作区之外的 `%TEMP%` 路径，且不会每次弹授权。
- 模型侧抽帧率高于 1 fps。否则「交互 5f / 动效 15f」预设对模型没有增益。
- 音轨会被送入模型。

另外，模型侧通常会把视频帧大幅降采样。小字号 UI 文字能否被读出，瓶颈很可能在模型侧而不在码率。

**处方**：开工前做 1–2 天的 M0 验证。手敲 FFmpeg 命令录 6 段样片（2/5/15 fps，有无音轨，静态与滚动代码两种内容），放在 `%TEMP%` 下逐项实测，并让模型复述画面里 12px 的文字。任一项不成立，通道 B 都要改设计，例如改为导出关键帧 PNG 序列，或把环形缓存放进工作区可读路径。

### P0-2 录制期叠加层缺少状态机

文档把「全屏暗化遮罩 + 选区边框 + 工具条」当作一个窗口。但录制时这个窗口必须同时满足可见、鼠标穿透、不抢焦点、不被录进去，单窗口做不到：

- Tauri 的 `set_ignore_cursor_events` 是整窗开关，没有逐像素命中，也没有 Electron 的 `forward` 模式。
- 全屏窗一旦持有焦点，被录应用的菜单、悬浮态、下拉框会立刻消失，而这些正是用户要录的内容。

**处方**：拆成两个阶段。

1. **选区阶段**：每个显示器一个无边框透明窗，尺寸取显示器 bounds，不要用 `fullscreen: true`。此阶段可交互、持有焦点。显示前记录原前台窗口。
2. **录制阶段**：销毁或隐藏遮罩窗，把焦点还给原前台窗口。换成 4 条细边框窗加 1 个工具条窗，全部置顶、不激活、不进任务栏。边框窗整窗穿透，工具条窗可点击。

防自遮挡按平台分别处理：

- **Windows**：对边框窗和工具条窗调用 `set_content_protected(true)`，即 `WDA_EXCLUDEFROMCAPTURE`（Win10 2004+）。它对 Desktop Duplication 和 GDI BitBlt 都生效，是唯一可靠的方案。
- **macOS**：`NSWindowSharingNone` 在 macOS 15+ 据报已不被 ScreenCaptureKit 系采集尊重（待实测），只能靠几何隔离。
- **几何隔离规则（三平台通用兜底）**：采集矩形向内吸附到物理像素，边框画在矩形外侧且不少于 2 物理像素。文档里的「1px 边框、控点外移 2px」在 125%/150% 缩放下会因抗锯齿渗进画面。
- **工具条位置**：选区贴屏幕底边或全屏时，「紧贴选区下方」无处可放。需要翻到上方或内嵌的回退规则，无排除能力的平台录制期收进托盘。

**验收**：录一张带 1px 彩色外框的校准靶图，抽帧后逐像素断言四边无边框色。

### P0-3 混合 DPI 多显示器的坐标映射

- **单窗跨屏不可行**。Windows 的 WebView2 整窗只用一个缩放因子；macOS 默认「显示器使用独立空间」，窗口不能跨屏。所以必须每屏一窗。
- **坐标换算**：采集矩形 = 该屏物理原点 + CSS 像素 × 该屏 scaleFactor，四舍五入后再做偶数对齐。这一步全部在 Rust 侧完成，前端只上报 CSS 坐标和显示器 ID。
- **ddagrab 的 `output_idx`** 是 DXGI 适配器下的输出枚举序号，与 Tauri 或 `EnumDisplayMonitors` 的顺序无关。双显卡笔记本上，外接屏可能挂在另一块适配器上。需要用 DXGI `EnumOutputs` 的 `DesktopCoordinates` 匹配显示器矩形来反查。偏移量是相对该输出的物理像素。
- **gdigrab 的 DPI 处理有缺陷**。就我对 `gdigrab.c` 的记忆，它只按主屏的一个比例换算虚拟桌面，混合 DPI 加负坐标时区域会错位（待实测）。

**处方**：

1. V1 禁止跨屏框选，拖拽被夹在起始显示器内。跨屏录制移入 Backlog。
2. ddagrab 为主路径。gdigrab 只作为 ddagrab 初始化失败时的降级。
3. 给自带的 `ffmpeg.exe` 嵌入 PerMonitorV2 DPI manifest，让 gdigrab 的坐标全部是物理像素。
4. 验收矩阵至少覆盖：100%+150%、100%+200%、副屏在主屏左侧（负坐标）、副屏竖放。

### P0-4 FFmpeg 配方的硬错误

| 文档写法 | 实际问题 | 改法 |
| :--- | :--- | :--- |
| ddagrab 接统一的 `-vf scale…` | ddagrab 是 lavfi 源滤镜，输出 D3D11 纹理，直接接软滤镜会报格式转换错误 | `-f lavfi -i ddagrab=…`，滤镜链以 `hwdownload,format=bgra` 开头 |
| HDR 屏未考虑 | 输出可能是 10bit 或浮点格式，`format=bgra` 失败 | 在 ddagrab 上强制 8bit 输出（选项名以实际捆绑版本的帮助为准） |
| `CRF 30 + maxrate 200k`，无 `bufsize` | x264 会忽略没有 bufsize 的 maxrate，上限静默失效 | 见下方 VBV 说明 |
| `scale='trunc(min(iw,MAX_W)/2)*2':'trunc(min(ih,MAX_H)/2)*2'` | 宽高各自截断，2560×600 会变成 1280×600，画面被压扁 | Rust 侧算好等比的目标整数宽高再传入 |
| 用 scale 修奇数宽高 | 731→730 会让整幅画面重采样一遍，文字全部变软 | 在框选阶段把选区吸附到偶数物理像素；未超上限时不加 scale |
| `-i audio="<default_mic>"`（或 WASAPI） | dshow 没有默认设备别名；据我所知 FFmpeg 主线没有 WASAPI 输入 | 用 `-list_devices` 枚举，传设备的 alternative name；中文设备名不要直接拼命令行 |

**关于 VBV**：即使补上 bufsize，小缓冲在低帧率下也有害。1280 宽、文字密集的首个 I 帧在 CRF 30 下约 60–150 KB，远超 200 kbit 的缓冲。VBV 会把首帧压糊，而首帧恰是模型最先采到的那帧。

**处方**：低帧率预设用纯 CRF，不设 VBV。静态画面的 P 帧本来就接近零成本。如果必须有硬上限，`bufsize` 取 `maxrate` 的 4–8 倍。同时删掉「目标码率 150 kbps」的说法，CRF 模式没有目标码率。

Windows 主路径的参考命令（X/Y/W/H 为相对该输出的偶数物理像素）：

```text
ffmpeg -hide_banner -nostats -loglevel warning -progress pipe:1
  -f lavfi -i "ddagrab=output_idx=N:framerate=2:offset_x=X:offset_y=Y:video_size=WxH:draw_mouse=1"
  -vf "hwdownload,format=bgra,format=yuv420p"
  -c:v libx264 -preset slow -crf 30 -g 20 -bf 2 -threads 2 -x264-params rc-lookahead=4
  -an -t 180 -f matroska clip.part.mkv
```

**验收标准要改**：「10 秒 < 300 KB」必须指定测试内容。滚动代码在 2 fps 下每帧几乎全新，20 帧可达 1 MB 量级，这时只能在体积和可读性里选一个。文档应明确「可读性优先于体积」。

### P0-5 停录可靠性与编码器延迟

Windows 下向管道写 `q` 本身可行，FFmpeg 会用 `PeekNamedPipe` 轮询 stdin。真正的问题是下面这些：

1. **stderr 不排空会假死**。管道缓冲写满后 FFmpeg 阻塞，表现为「q 不生效」，3 秒后被强杀，产出坏片。
   处方：`-nostats -loglevel warning`，用独立线程持续读 stderr 和 `-progress pipe:1`。后者同时提供实时体积和时长。
2. **x264 的输出延迟约为 lookahead 帧数加线程数**。默认配置在多核机器上是 20 多帧，2 fps 下相当于 10 秒以上。后果是 10 秒的片段在停止前文件基本是 0 字节，UI 的实时体积无从读取，强杀时整段丢失。
   处方：`-threads 2`，`rc-lookahead` 约为 2×fps，`-g` 约为 10×fps。2–5 fps 下编码速度不是瓶颈，把 `veryfast` 换成 `slow`，同画质能省两到三成体积。
3. **MP4 加 faststart 只在正常退出时有效**。
   处方：录制时写 `.part.mkv`（强杀后仍可读），停止后用 `-c copy -movflags +faststart` 重封装为 MP4，再原子重命名进入环形缓存。300 KB 的重封装耗时很短，而且强杀兜底路径也能得到好文件。
4. **缺少最长时长和孤儿进程防护**。守护进程崩溃后 FFmpeg 会继续静默录屏，这是隐私事故。
   处方：Windows 用 Job Object 加 `KILL_ON_JOB_CLOSE`，Linux 用 `PR_SET_PDEATHSIG`，三平台统一加 `-t 180` 硬上限。
5. **极短录制**。2 fps 下 0.5 秒内停止会得到零帧文件。
   处方：设最短时长，或零帧时判定为取消，不进入缓存和剪贴板。
6. **采集中断**。UAC 安全桌面、锁屏、分辨率切换会触发采集中断。需要监控退出码并在 UI 明确报错。
7. Windows 上用 `CREATE_NO_WINDOW` 启动 FFmpeg，避免控制台闪现。

### P0-6 环形缓存 GC 与延迟读取的竞态

`CF_HDROP`、`file-url`、MCP 返回的路径都只是引用，文件在粘贴或读取的那一刻才被打开。按文档的规则，以下场景必然失效：

- 「守护进程退出时立即清理」：用户复制后退出守护进程，再粘贴就是空的。
- 「最多 5 条」：连录几条后，剪贴板里那条已被淘汰。
- 「30 分钟 TTL」：模型在后续轮次重读路径，或挂载胶囊后隔一会儿再发送，文件已不存在。
- 浏览器流式上传途中文件被删。Windows 上还可能因句柄占用导致删除失败，使索引与磁盘不一致。

**处方**：

1. 加租约。`get_latest_clip`、复制、挂载都把该条的保留期续到当前时间加 30 分钟。TTL 从最后访问算起，不从创建算起。
2. GC 永不删除三类文件：最新一条、租约未过期的、仍在剪贴板上的。后者用 Windows 的 `GetClipboardSequenceNumber` 和 macOS 的 `changeCount` 判断。
3. 条数上限只淘汰无租约的条目，另设一个 2 倍的硬顶。
4. 退出时不清理，启动时按 TTL 清理。
5. 删除失败时先把条目从可见列表摘除，下一轮再重试删文件。目录里的孤儿文件靠扫描回收。
6. 工具返回值里带 `expires_at`，Skill 里写明「文件不存在时提示用户重录」。

### P0-7 控制面安全

- **127.0.0.1 端口可被本机网页攻击**。浏览器里的任意页面都能向本地端口发简单请求，DNS 重绑定还能绕过来源限制。暴露的操作包括唤醒框选、读切片列表、改 `save_target_path`，以及 `app_save_clip_as(target_path)`，后者等于一个任意路径文件写入口。
- **`app_control_recording(action="start")` 允许无人值守地开始录屏**。「仅前端可见」是宿主的展示约定，不是安全边界。被提示注入的模型加上 `get_latest_clip` 和 `read_file`，就构成一条屏幕内容外泄链。

**处方**：

1. 弃用 TCP。Windows 用命名管道：DACL 限当前用户，开启 `FILE_FLAG_FIRST_PIPE_INSTANCE` 和 `PIPE_REJECT_REMOTE_CLIENTS`。macOS/Linux 用权限 0600 的 Unix Domain Socket。浏览器无法访问这两种通道，网页攻击面直接消失。
2. 如果坚持用 TCP，以下几条都要有：
   - 随机端口，每次启动生成 256 位 Token，写入仅本用户可读的 `runtime.json`。
   - 校验 `Authorization: Bearer`，常数时间比较。
   - 校验 `Host` 头严格等于 `127.0.0.1:端口`。
   - 拒绝任何带 `Origin` 头的请求。
   - 只接受 `application/json`，不返回任何 CORS 头。
3. 立一条不可破的规则：**开始录制只能由原生叠加层里的用户物理操作触发**。MCP 侧只保留唤醒、停止、取消，删掉 `start`。
4. 另存路径只能通过守护进程弹出的原生保存对话框选择。MCP 侧不接受自由文本路径，不允许覆盖已有文件，扩展名限定 `.mp4`。

---

## P1 重要工程改进

### P1-1 去掉 Python，MCP Server 并入 Rust 工作区

Python 是用户机器上的运行时依赖，涉及解释器版本、虚拟环境、`mcp` 包安装，在 Windows 上分发成本很高。而且插件脚本与守护进程分属两套版本，协议容易错位。文档里「Python/Node」也还没定。

**处方**：同一个 Cargo 工作区里放三个 crate。

- `core`：切片元数据、设置、环形缓存逻辑，是唯一的实现。
- `llm-clipper`：Tauri 守护进程。
- `llm-clipper-mcp`：控制台子系统的小二进制，用官方 Rust MCP SDK（rmcp）跑 stdio，通过 P0-7 的管道与守护进程通信。

`mcp_config.json` 直接指向这个二进制。`mcp_server.py` 和 `clipboard_helper.py` 删除。需在 M0 确认 rmcp 能给工具和资源附加 MCP Apps 所需的 `_meta` 字段。

### P1-2 两套前端合并为一个 Vite 工程

一个工具条加一个面板，不值得配一个 `packages/ui-shared` 工作区包和两条构建链。

**处方**：单个 `package.json`，两个入口 `overlay.html` 和 `app.html`，共享 `src/components`。只有 `app.html` 走单文件打包。

### P1-3 自带固定版本的 FFmpeg，不探测系统版本

系统 FFmpeg 的版本和编译选项差异太大：ddagrab 需要 5.1 以上，Ubuntu 22.04 自带的是 4.4，Fedora 的 `ffmpeg-free` 没有 libx264。

**处方**：把固定版本作为 Tauri sidecar 打包，系统版本只做降级。附带三件事：

- 嵌入 P0-3 提到的 DPI manifest。
- libx264 是 GPL，以独立可执行文件分发并附许可声明和源码获取方式。
- 修正体积预算。裁剪构建约 10–15 MB，「安装包 5–10 MB」不成立。

### P1-4 性能预算自相矛盾

「待机 < 15 MB」和「热键后 150 ms 内弹出」不能同时成立。WebView 预创建后，进程组常驻内存在 100 MB 量级。按需创建的话，WebView2 冷启动要几百毫秒。

**处方**：改成诚实的口径。Rust 主进程待机 < 20 MB。首次唤醒 ≤ 600 ms。之后 WebView 保温 5 分钟，保温期内 ≤ 150 ms，超时销毁。窗口以 `visible: false` 创建，首帧绘制后再显示，避免白闪。

### P1-5 `ring_index.json` 的并发读写

文档里守护进程和 `clipboard_helper.py` 都会写索引，两个写者必然出问题。Windows 上读者打开文件时，写者的原子重命名还会偶发失败。

**处方**：取消共享的可变索引文件。每条切片配一个不可变的 `<id>.json`。先写 JSON，再把 MP4 原子重命名为可见状态。列表就是读目录。守护进程是唯一的写者和 GC 执行者。MCP 侧优先通过管道查询，守护进程不在线时只读目录。

### P1-6 缓存目录的位置与权限

`/tmp` 是多用户共享的，默认权限下其他本机用户能读到录屏，固定路径还有符号链接攻击风险。Windows 的 `%TEMP%` 可能被存储感知清理。

**处方**：

- Windows：`%LOCALAPPDATA%\llm-clipper\ring`
- macOS：`~/Library/Caches/llm-clipper/ring`，权限 0700
- Linux：`$XDG_RUNTIME_DIR/llm-clipper`，权限 0700。这是内存文件系统，真正不落盘。

### P1-7 麦克风移出 MVP，同步目标务实化

2 fps 下帧间隔是 500 ms，追求更细的音画同步没有意义。真正要保证的是：不漂移、不丢音、停止时不截断。

**处方**：麦克风延后到 M4。届时的配置要点：

- 两路输入都加 `-thread_queue_size 512`。
- dshow 加 `-audio_buffer_size 50`。
- 音频滤镜用 `aresample=async=1:first_pts=0` 补齐起始空隙。`-async` 已废弃。
- 视频用 `-fps_mode cfr`。
- FFmpeg 默认对每路输入各自减去起始时间，设备打开的时间差会变成固定偏移。用拍手测试量出偏移，不超过一个帧间隔就接受。只有超标时才尝试两路 `-use_wallclock_as_timestamps 1` 加 `-copyts` 加 `-avoid_negative_ts make_zero`（待实测）。

### P1-8 macOS 专项

- 透明窗需要 `macOSPrivateApi: true`，因此不能上 App Store。
- 要覆盖全屏应用且不激活自身，需要非激活的 NSPanel，并设置 `canJoinAllSpaces` 和 `fullScreenAuxiliary`。Tauri 默认窗口不满足，需要 `tauri-nspanel` 或直接调 objc。同时把激活策略设为 Accessory 以隐藏 Dock 图标。
- TCC 权限归属于「责任进程」。由 Antigravity 的 MCP 进程直接拉起守护进程，录屏权限会记到 Antigravity 名下。必须通过 `open -a` 或登录项启动。
- TCC 权限绑定代码签名。需要稳定的 Developer ID 签名和公证，否则每次构建都会丢权限。
- 麦克风需要 `NSMicrophoneUsageDescription` 和 audio-input entitlement。
- avfoundation 的屏幕设备序号排在摄像头之后，插入 iPhone 等设备会变化，每次录制前都要重新枚举解析。
- macOS 15 起会周期性重新确认录屏授权，要在文档里告知用户。

### P1-9 Linux 范围收缩

- `tauri-plugin-global-shortcut` 在 Linux 上只支持 X11。
- Wayland 下客户端不能自行定位窗口或置顶。
- Portal 的 ScreenCast 每次都要用户确认，只能给整屏或整窗，区域要自己裁剪。
- 据我所知 FFmpeg 主线没有可用的 PipeWire 输入。
- `wf-recorder` 只支持 wlroots 系合成器，GNOME 和 KDE 用不了。
- Wayland 会话下 x11grab 只能拍到 XWayland 窗口或黑屏。

**处方**：V1 只承诺 X11，且标为尽力支持。检测到 Wayland 时明确提示「暂不支持」，不要静默产出黑屏。Wayland 需要独立的采集后端，另行立项。

### P1-10 焦点与热键

- 录制期不要把 Esc 注册成全局取消键。它会抢走被录应用的 Esc，用户按 Esc 关对话框就会取消录制。录制期只保留主热键停止，取消操作放在工具条按钮和托盘。
- 热键注册失败时要显式提示并引导改键。
- 加 `tauri-plugin-single-instance` 保证单实例。

### P1-11 剪贴板实现细节

- 官方 `clipboard-manager` 插件不支持文件列表。需要 `clipboard-rs` 或直接调用 Win32 / objc。
- Windows 上 `OpenClipboard` 会被剪贴板管理器或远程桌面占用，要带退避重试 5–10 次。同时写入 `Preferred DropEffect = COPY`。
- Linux 上只写 `text/uri-list` 不够，文件管理器还需要 `x-special/gnome-copied-files`。由守护进程自己持有选区，不要依赖外部的 `xclip` 或 `wl-copy`。

---

## P2 体验与精简建议

1. **「默认 0 持久化落盘」表述不实**。临时目录也是磁盘。建议改为「不写入用户目录，自动过期清理」，并在首次运行时告知缓存位置。
2. **预设精简**。如果 M0 证实模型侧只按 1 fps 抽帧，15 fps 预设没有实际价值，V1 只留「极省 2f」和「交互 5f」。自定义参数折叠到设置里，工具条只保留预设、开始/停止、取消。
3. **设置单一来源**。参数只在原生侧（托盘和工具条）编辑，MCP 面板只读展示。
4. **`-tune stillimage` 不要直接定论**。它的效果是提高 psy-rd、降低去块强度，面向照片幻灯片，对干净的 UI 画面可能白费码率。用同一份素材对比无 tune、stillimage、animation，以 OCR 准确率或模型复述准确率为准。
5. **色彩与缩放**。显式标注 BT.709，避免播放器按 BT.601 解读产生色偏。缩小文字画面时 lanczos 有振铃，优先用 bicubic 或 area。4:2:0 会糊掉彩色小字（如语法高亮），这是兼容性代价，文档应写明。
6. **字体**。界面全是简体中文，而 Cal Sans 和 Geist 没有中文字形，绝大多数可见文字会回退到系统字体。只内嵌 Geist Mono 的数字子集即可，把 1 MiB 的额度留给代码。
7. **自动覆盖剪贴板**。这会冲掉用户原有的剪贴板内容，建议做成可关闭的选项，并在录完的提示里说明。
8. **通用性表述**。「网页版 Gemini/ChatGPT/Claude 可直接粘贴」需要逐一核实。据我所知 Claude 不接受视频附件。可以在 Backlog 里加「导出关键帧拼图或 PNG 序列」，覆盖不支持视频的模型。
9. **默认热键**。`Alt+Shift` 是 Windows 切换输入语言的传统组合，中文用户常驻多个输入法，需要实测 `Alt+Shift+V` 是否误触发切换。
10. **MCP 面板缩略图**。确认宿主的 CSP 允许 `data:` 图片。缩略图在重封装时顺带生成一张小图，不要每次调用都现抽帧。

---

## 里程碑调整建议

原计划的问题是风险后置：最不确定的两件事（Antigravity 能否读视频、叠加窗行为）排在 M2/M3，而 M1 就要求三平台的采集和剪贴板全部完成。建议改为风险前置，先在 Windows 上打通一条完整链路。

| 里程碑 | 内容 | 验收标准 |
| :--- | :--- | :--- |
| **M0 验证**（1–2 天，不写产品代码） | 手工 FFmpeg 样片，验证 P0-1 的四个前提和文字可读性；验证 rmcp 对 MCP Apps 的支持；测一次 WebView 冷启动耗时 | 产出一页结论。任一地基假设不成立就先改 V2 设计 |
| **M1 Windows 纵向打通** | Rust 工作区（core、守护进程、MCP 二进制）；单显示器；热键 → 两阶段叠加窗 → ddagrab → mkv 重封装 → 环形缓存 → `CF_HDROP` → `get_latest_clip` + Skill。无麦克风、无面板、无另存 | 说「看我刚录的视频」能跑通；校准靶图逐像素无边框渗入；停止到可用的 p95 < 800 ms |
| **M2 Windows 加固** | 混合 DPI 多屏矩阵；gdigrab 降级；租约式 GC；命名管道和权限；Job Object 与时长上限；异常路径（锁屏、UAC、极短录制、磁盘满） | P0-3 的 DPI 矩阵全部通过；强杀 FFmpeg 后仍得到可播放文件；连续 100 次起停无坏片、无孤儿进程 |
| **M3 macOS 移植** | NSPanel 叠加层；avfoundation 设备枚举；TCC 归属与引导；签名和公证；NSPasteboard | 全屏应用上方可框选；首次授权流程走通；升级后权限不丢失 |
| **M4 面板、麦克风、另存** | MCP App 面板（只读展示加挂载、复制）；麦克风；原生另存对话框 | `app.html` < 1 MiB；拍手测试偏移不超过一个帧间隔 |
| **M5 Linux X11** | x11grab、X11 热键、选区持有；检测到 Wayland 时明确提示 | X11 下主链路跑通 |
| **Backlog** | Wayland 采集后端、跨屏框选、窗口跟随、点击涟漪、关键帧导出 | — |

**两条贯穿全程的工程纪律**：

- 把「校准靶图像素断言」和「体积与可读性回归」做成自动化测试，从 M1 起每次改动都跑。
- 文档里所有预算数字都注明测量条件（内容类型、分辨率、缩放比例、冷启动或热启动）。
