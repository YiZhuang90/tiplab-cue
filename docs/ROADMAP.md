# `llm-clipper` 待开发演进路线（Roadmap · V2 同步版）

本文档记录 V2 定稿主线（M0–M5）之外已确认的二期演进方向。

## 1. 一键吸附 / 跟踪特定应用窗口（Window Pin & Follow）
- **需求来源**：用户明确归档为待开发方向。
- **演进路径**：
  1. **悬停窗口智能吸附**：唤醒框选层后鼠标悬停自动识别顶层应用窗口客户区边界（Win `EnumWindows` + `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` / macOS `CGWindowListCopyWindowInfo` / Linux X11 `_NET_CLIENT_LIST`），单击直接将选区吸附为偶数物理像素矩形。
  2. **原生单窗口句柄捕获（抗遮挡跟随）**：接入 Windows `Windows.Graphics.Capture` (`HWND`) 与 macOS `ScreenCaptureKit` (`SCWindow`)，即使目标窗口移动或被其他悬浮窗遮挡，也只纯净录制该目标窗口。

## 2. Linux Wayland 原生采集后端
- 针对 GNOME / KDE / Sway 等 Wayland 会话，基于 `xdg-desktop-portal` (`ScreenCast` + `GlobalShortcuts` Portal) 与 GStreamer / PipeWire 流裁剪实现独立后端（V1 在检测到 Wayland 时给出明确提示，不静默产出黑屏）。

## 3. 跨显示器拼接框选
- 支持单次框选横跨两块不同缩放率（Mixed-DPI）显示器的虚拟桌面区域合成采集。

## 4. 关键帧拼图网格 / PNG 序列导出（兼容不支持视频的大模型）
- 针对暂不支持直接上传 `.mp4` 附件的大模型（如部分网页端/API 模型），支持在重封装阶段顺带导出一张带时间戳角标的 `2×3` / `3×3` 关键帧拼图（Contact Sheet PNG），一键粘贴图片即可传达连续操作上下文。

## 5. 低帧率点击波纹与静止帧自适应抽稀（VFR）
- 在 `2 fps` 档位下合成轻量点击视觉高亮或伴随交互事件时间轴，解决毫秒级点击落在两帧间隙的问题；在用户长时间停顿思考时动态跳过完全重复帧以进一步压缩长录屏体积。
