# M0 地基实测验证报告（`llm-clipper`）

> **验证日期**：2026-12-05  
> **本机工具链**：`rustc 1.97.1` / `cargo 1.97.1` / `node v24.14.0` / `npm 11.9.0` / `ffmpeg 8.0.1-full_build` / Edge WebView2 已就绪。

---

## 1. 核心前提实测结论

| 验证项 | 实测方式 | 实测结论 | 对后续架构的直接影响 |
| :--- | :--- | :--- | :--- |
| **1. `read_file` 原生读 `.mp4`** | 调用 Antigravity `read_file` 读取 `10s @ 2fps` 与 `5s @ 5fps` MP4 | **通过**。模型原生接收 `video/mp4` 视频帧序列 | 通道 B「MCP 返回路径 + `read_file` 直读」地基完全成立 |
| **2. 读取工作区外 `%LOCALAPPDATA%` 路径** | 将样本写入 `%LOCALAPPDATA%\llm-clipper\ring\m0_ring_probe.mp4` 后从无关工作区调用 `read_file` | **通过**。无需额外弹窗或拷贝进工作区即可直接读取 | 私有环形缓存放在 `%LOCALAPPDATA%\llm-clipper\ring` 可直接被读取 |
| **3. 12px UI 小字可读性与体积** | `1280×720`, `10s @ 2fps`, `libx264 -preset slow -crf 30`, `yuv420p`, BT.709, 先录 `.part.mkv` 再 `-c copy -movflags +faststart` 重封装 | **通过**。`M0-ALPHA-9472`、`clip_lease_ms` 等 12px 彩色报错文字 100% 清晰可辨；编码 `144 ms`、重封装 `83 ms`、总体积仅 **`13.8 KB`** | 验证了 `.part.mkv → +faststart .mp4` 两段式流程耗时 `< 100 ms` 且画质/体积远超预期 |
| **4. 模型侧抽帧率与音轨解析** | `960×540`, `5s @ 5fps` + 16 kHz 单声道 24k AAC 双音调测试片（`18.9 KB`） | **抽帧为 1 fps**（每秒 1 帧）；**16 kHz AAC 音轨完整送达模型** | ① 默认极省档 `2 fps` 足够覆盖并高于模型 1fps 抽帧；保留 `5 fps` 与自定义 `1–30 fps` 供人类复查或剪贴板直传；② 16kHz 语音旁白方案完全可行 |
| **5. `ffmpeg` 8.0.1 细节发现** | 实测 `ddagrab` 帮助与单帧 JPG 抽图命令 | `ddagrab` 支持 `output_fmt=bgra:allow_fallback=1`；单图输出需追加 `-update 1`（否则报 `image2` 警告） | 在 `clipper-core` 缩略图抽帧命令中强制加入 `-frames:v 1 -update 1` |
| **6. 采集权限边界观察** | 在 Agent 非交互终端子进程运行 `ddagrab` / `gdigrab` | Agent 终端会话无桌面访问权（`Desktop duplication access denied` / `error 5`） | 印证了由**用户交互桌面会话内的 `clipper-daemon`（Tauri 托盘进程）**承担采集、而 `clipper-mcp` 仅作控制与索引桥梁的必要性 |
