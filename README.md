<p align="center">
  <img src="assets/logo.svg" width="84" height="84" alt="Visual Cue logo" />
</p>

<h1 align="center">Visual Cue</h1>

<p align="center">
  <strong>Show &amp; Tell context capture for AI coding agents.</strong><br/>
  Hotkey-triggered native screen region capture combining <strong>video + voice + real-time physical keyboard + mouse clicks/scrolls + live/post-record laser annotations</strong> into tiny token-friendly MP4s and structured JSON timelines delivered straight to Antigravity via clipboard and MCP.
</p>

<p align="center">
  <a href="https://github.com/YiZhuang90/visual-cue/releases"><img src="https://img.shields.io/github/v/release/YiZhuang90/visual-cue?style=flat&amp;color=34d399" alt="Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="License: MIT" /></a>
</p>

---

## Why Visual Cue Exists

Describing an interactive UI bug, layout glitch, focus race, or awkward workflow in plain text is slow and ambiguous—especially when the real story spans hover states, modifier keys, scroll deltas, and spoken intent ("when I hold Shift and click here, it doesn't activate").

Traditional screen recorders are built for *human entertainment* (30–60 fps, multi-megabyte files cluttering `Videos/`, zero structured input metadata, zero AI agent integration). **Visual Cue** is built from the ground up to maximize **Human → Agent interaction bandwidth** while keeping disk, CPU, and token overhead tiny.

---

## Feature Matrix: What Problem Each Feature Solves

| Feature | The Problem It Solves | How Visual Cue Solves It |
| :--- | :--- | :--- |
| **Global Hotkey (`Ctrl+Shift+Y`) + 2-Stage Capture UI** | Opening a separate recorder app steals window focus, breaks hover/dropdown bugs, or records the selection border itself into the video. | Phase 1 draws a crisp selection overlay; on `Enter` / **Record**, the overlay hides, **restores focus to your previous window**, flushes DWM frames, and switches to four click-through outer border strips excluded from capture (`WDA_EXCLUDEFROMCAPTURE` on Windows). |
| **Mixed-DPI Physical Even-Pixel Region Math** | Multi-monitor setups with 125%/150%/200% scaling and negative coordinates misalign capture crops or fail H.264 (`yuv420p`) odd-dimension checks. | Computes exact physical coordinates via DXGI adapter/output matching, snaps regions inward to **even pixels**, and embeds a `PerMonitorV2` DPI manifest into bundled `ffmpeg.exe`. |
| **Agent-Tuned Presets (`Lite 2f`, `Smooth 5f`, `Custom`)** | Standard 30–60 fps videos waste bandwidth and tokens (multimodal LLMs typically sample video around 1 fps anyway), while forced scaling blurs 12px IDE/UI text. | **Lite 2f** (`2 fps`, CRF 30, max edge `1280px`) keeps a 10s UI recording around **14–100 KB** with crisp readable code/UI text. **Smooth 5f** (`5 fps`, CRF 27) and **Custom** (`1–30 fps`, scale, bitrate cap, CRF) handle fast animations cleanly. |
| **Microphone Capture + Live 10-Segment VU Meter** | Recording silent video still forces you to type out intent; meanwhile, muted/wrong mic devices are only discovered *after* finishing a take. | Toggles DShow mic capture (`16 kHz` mono AAC) with a real-time 10-segment LED volume bar (`astats` RMS dB) right in the recording HUD. |
| **Independent Keyboard Keycap Visualizer + Pure-Black `76px` Banner** | Multimodal LLMs cannot see off-screen modifier holds (`Shift`, `Ctrl`, `Alt`, `Win`) or fast shortcuts, and concatenating characters ("abc") turns shortcuts/holds into noisy subtitle text. | Optional `WH_KEYBOARD_LL` hook tracks real-time `Down`/`Up` states—including **standalone modifiers**—and renders them live in the HUD plus a **pure-black `76px` bottom bar** (`keycaps` centered cleanly, zero idle clutter, transient chord lift-off anti-flicker). |
| **Independent Mouse Capture + Click Ripples + Wheel Keycaps** | Mouse-only interactions (left/right/middle click, drag, zoom scroll, `Ctrl + Wheel ↑`) disappear between `1 fps` video frames. | Optional `WH_MOUSE_LL` hook adds expanding 3-stage hollow click ripples inside the video frame (emerald `LMB`, amber `RMB`, sky `MMB`), merges `LMB`/`RMB`/`MMB`/`Wheel ↑`/`Wheel ↓` into the live HUD and pure-black keybar alongside held modifiers, and **ignores `WM_MOUSEMOVE` noise**. |
| **Self-Describing `.events.json` (`relative_to_recording_region`)** | Raw screen coordinates break when cropping/scaling and mislead agents about where a click landed relative to the recorded widget—especially when clicking outside the cropped box. | Generates `<clip_id>.events.json` only for enabled input channel(s) ("toggle on = captured & paired"), including an explicit `coordinate_system` block stating that `(x, y)` and `(x_norm, y_norm)` are **relative to the recording region's top-left `(0, 0)`** (signed negative values when above/left of region, `inside_region: false`). |
| **Crash-Resilient `.part.mkv` → Faststart `.mp4`** | Killing FFmpeg abruptly corrupts raw MP4 headers (`moov` atom missing). | Records to resilient Matroska (`.part.mkv`) first, then remuxes/burns overlays into `+faststart` `.mp4` + `320px` poster `.jpg` in milliseconds, guarded by Windows Job Objects / Unix `PR_SET_PDEATHSIG`. |
| **Private Lease-Based Ring Cache (`%LOCALAPPDATA%`)** | Frequent debugging recordings pile up garbage files on Desktop/Videos. | Clips default to a private `0700` ring cache (`%LOCALAPPDATA%\llm-clipper\ring` on Windows) with lease-based GC (30-min access lease, protecting newest clip & active clipboard clip). Persistent disk saves happen **only** via the explicit native Save As dialog or **Save copy** toggle. |
| **Dual-File Clipboard (`CF_HDROP`) + Chat Auto-Pairing Rule** | Manually hunting for recorded files breaks flow; additionally, chat UI paste handlers often strip `.json` attachments when pasting `[.mp4, .events.json]` together. | Places **both** `<id>.mp4` and `<id>.events.json` (when keyboard/mouse enabled) onto Windows `CF_HDROP` clipboard. Even when Antigravity's chat box accepts only `<uuid>.mp4` on `Ctrl+V`, the bundled `rules/AGENTS.md` + `SKILL.md` automatically instruct the agent to read the paired `ring\<uuid>.events.json` alongside the video. |
| **10s Auto-Fading Save Toast** | Finishing a clip shouldn't dump an aggressive modal over your work, yet you still want one-click export if a take is worth keeping. | Shows a compact corner toast for 5s, fades smoothly over the next 5s (hover pauses & resets), offering **Save As…**, **Annotate**, quick text timeline **Events/Keys** copy, and dismiss. |
| **Live `Alt`-Hold Laser Pen (During Recording)** | Calling out a specific region mid-demo shouldn't steal mouse clicks or focus from the app you're recording. | Hold **Alt** while recording on Windows to draw a 60fps glowing red fading laser trail over the region (click-through native `UpdateLayeredWindow` excluded from raw capture via `WDA_EXCLUDEFROMCAPTURE`, with menu-bar suppression) and burn crisp vector trails into `.mp4` + `.events.json`. |
| **Post-Record Variable-Speed Review & Laser/Shape Annotator** | Live telestration captures intent in real time, whereas rapid transient UI glitches benefit from slow-motion frame inspection and static `#id` callouts. | Clicking **Annotate** on the toast or MCP App opens a dedicated review window with `0.25x / 0.5x / 1x / 2x` speed, `Space` play/pause, `-1f / +1f` frame stepping, fading laser pen (`1250ms`), freeze-frame numbered `#id` **Box** / **Arrow** tools, undo/clear, and one-click FFmpeg ASS burn-in that updates `.mp4`, `.events.json`, and dual-file clipboard. |
| **Native MCP Server + Auto-Start Daemon + MCP App Sidecar** | Requires zero manual daemon startup after IDE restarts while preserving user physical consent. | `clipper-mcp` (pure Rust stdio MCP) non-blockingly starts `clipper-daemon` on `initialize`, exposes `get_latest_clip`, `wake_clipper_overlay`, and an interactive `< 1 MiB` single-file `shadcn/ui` side pane (`open_clipper`). MCP can wake the overlay, **never** silently record without user click/Enter. |
| **EN / ZH Language Switcher (Default English)** | Teams and workflows vary between English and Chinese UI preferences. | Persistent `EN` / `中` toggle across the selection overlay, annotator, and MCP App header, synced live with HUD and toast. |

---

## Structured Interaction JSON (`.events.json`)

When keyboard and/or mouse recording is enabled, Visual Cue writes `<clip_id>.events.json` next to `<clip_id>.mp4` and places both onto the clipboard:

```json
{
  "clip_id": "168f1801-dbca-4566-b44e-762883b732ea",
  "started_at_ms": 1796491863058,
  "capture_keyboard": true,
  "capture_mouse": true,
  "video_width": 1634,
  "video_height": 350,
  "coordinate_system": {
    "kind": "relative_to_recording_region",
    "origin": "top_left_of_recording_region",
    "units": "encoded_video_pixels_and_normalized_ratio",
    "outside_region_allowed": true,
    "description": "Mouse x and y are signed coordinates relative to the top-left (0, 0) of the recorded video region (NOT absolute screen coordinates). Negative x/y or values >= video_width/video_height indicate clicks outside the recorded region (inside_region: false). x_norm and y_norm are signed ratios (x / video_width, y / video_height)."
  },
  "events": [
    {
      "t_ms": 1224,
      "kind": "key",
      "label": "Win",
      "modifiers": ["Win"],
      "action": "down",
      "pressed_keys": ["Win"]
    },
    {
      "t_ms": 5356,
      "kind": "mouse_click",
      "label": "Shift+LMB",
      "modifiers": ["Shift"],
      "action": "down",
      "pressed_keys": ["Shift", "LMB"],
      "x": 496,
      "y": 135,
      "x_norm": 0.3035,
      "y_norm": 0.3857,
      "inside_region": true
    },
    {
      "t_ms": 8799,
      "kind": "mouse_click",
      "label": "RMB",
      "modifiers": [],
      "action": "down",
      "pressed_keys": ["RMB"],
      "x": -42,
      "y": -18,
      "x_norm": -0.0257,
      "y_norm": -0.0514,
      "inside_region": false
    }
  ],
  "summary_lines": [
    "[00:01.2] 按键: Win",
    "[00:05.3] 鼠标: Shift+LMB @ (496, 135)",
    "[00:08.7] 鼠标: RMB @ (-42, -18) [框外]"
  ]
}
```

---

## Bundled Skills & Always-On Rules

Everything the agent needs ships **inside the plugin bundle**:

- **`plugin.json`** — Antigravity plugin manifest (`displayName: "Visual Cue"`).
- **`mcp_config.json`** — Registers the local `clipper-mcp` stdio MCP server.
- **`rules/AGENTS.md`** — Always-on rule ensuring that whenever you paste `<uuid>.mp4` into chat, Antigravity automatically pairs and reads `%LOCALAPPDATA%\llm-clipper\ring\<uuid>.events.json` (working around chat paste boxes that strip `.json` from multi-file `CF_HDROP`).
- **`skills/llm-clipper/SKILL.md`** — Teaches the agent when and how to invoke `get_latest_clip`, `wake_clipper_overlay`, `open_clipper`, and combine video + `.events.json` timelines.
- **`skills/llm-clipper-deploy/SKILL.md`** — Automates post-build installation, MCP hot-refresh, and daemon readiness checks during plugin development.

---

## Architecture & Repository Layout

```text
visual-cue/
├── Cargo.toml                  # Rust workspace
├── crates/
│   ├── clipper-core/           # Settings/i18n, DPI region math, FFmpeg commands, key/mouse timeline & ASS generator, lease ring, NamedPipe/UDS IPC
│   ├── clipper-daemon/         # Tauri v2 tray daemon: global hotkey, selection overlay, live HUD, toast, WH_KEYBOARD_LL/WH_MOUSE_LL, CF_HDROP
│   └── clipper-mcp/            # Pure Rust stdio MCP server serving 10 tools + single-file MCP App UI
├── ui/                         # Single Vite + React 19 + Tailwind v4 + shadcn/ui project (overlay.html + single-file dist/app.html)
├── plugin.json                 # Antigravity plugin manifest
├── mcp_config.json             # MCP server definition
├── rules/AGENTS.md             # Always-on Antigravity rules (auto-pairing pasted MP4s with .events.json)
├── skills/                     # Bundled Antigravity skills (llm-clipper, llm-clipper-deploy)
├── scripts/
│   ├── install.ps1             # One-line zero-toolchain Windows installer (GitHub Releases + SHA-256 verification)
│   ├── mcp-launcher.ps1        # Lazy release binary fetcher & stdio bridge for `agy plugin install`
│   ├── install_plugin.ps1      # Windows source installer (hot-replaces locked executables, embeds FFmpeg PerMonitorV2 manifest)
│   ├── install_plugin.sh       # macOS / Linux installer skeleton
│   └── deploy_and_refresh.ps1  # Windows build-check + install + Antigravity RefreshMcpServers + daemon check
├── .github/workflows/          # GitHub Actions CI release builder (`visual-cue-windows-x64.zip` + plugin bundle)
├── tests/                      # Workspace integration tests, live FFmpeg calibration tests, MCP stdio tests
└── docs/                       # M0 probe results, architecture specs (V1/V2), Fable audit, Phase 2+ roadmap
```

---

## Installation (Zero-Toolchain or From Source)

### Option 1: Direct Antigravity CLI Install (Recommended, Zero Toolchain)

```bash
agy plugin install https://github.com/YiZhuang90/visual-cue
```

Validates cleanly with `agy plugin validate --strict`. On first MCP startup, [`scripts/mcp-launcher.ps1`](scripts/mcp-launcher.ps1) downloads and SHA-256-verifies the prebuilt Windows release binaries (`clipper-mcp`, `clipper-daemon`, DPI-aware `ffmpeg`) into `$PLUGIN_DATA` automatically—no Rust, Node.js, or manual FFmpeg setup required.

### Option 2: One-Line PowerShell Installer (Windows, Zero Toolchain)

```powershell
irm https://raw.githubusercontent.com/YiZhuang90/visual-cue/main/scripts/install.ps1 | iex
```

Downloads the full prebuilt plugin bundle from GitHub Releases, verifies SHA-256 checksums, and installs to `%USERPROFILE%\.gemini\config\plugins\llm-clipper`.

### Option 3: Build & Install from Source on Windows

Prerequisites:
- **Rust toolchain** (`cargo`, `rustc`)
- **Node.js & npm**
- **FFmpeg** on `PATH` (or pass `-FfmpegPath`)
- Windows 10/11 (Edge WebView2 runtime; Windows SDK `mt.exe` optional for embedding `PerMonitorV2` manifest into `ffmpeg.exe`)

```powershell
# 1. Build UI single-file bundle & release binaries and install to %USERPROFILE%\.gemini\config\plugins\llm-clipper
powershell -ExecutionPolicy Bypass -File .\scripts\install_plugin.ps1

# Or if already built, deploy + hot-refresh inside an active Antigravity session:
powershell -ExecutionPolicy Bypass -File .\scripts\deploy_and_refresh.ps1
```

---

## Development & Verification

```powershell
# Frontend typecheck & bundle (outputs dist/app.html < 1 MiB, zero external URLs)
cd ui
npx tsc --noEmit
npm run build

# Full Rust unit & live FFmpeg calibration tests
cd ..
cargo test --workspace

# MCP stdio JSON-RPC compliance test (offline read-only, expiry, override, 10 tools)
node tests/mcp_stdio.mjs
```

---

## Roadmap

- **Full macOS Parity**: `CGEventTap` keyboard/mouse capture + ScreenCaptureKit / `avfoundation` validation (Windows currently leads).
- **Antigravity Marketplace Publishing**: Submit partner bundle for one-click **+** installation inside Antigravity Customizations.

---

## License

[MIT](LICENSE) © 2026 YiZhuang90
