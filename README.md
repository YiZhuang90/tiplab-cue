<p align="center">
  <img src="assets/logo.svg" width="84" height="84" alt="Cue logo" />
</p>

<h1 align="center">Cue</h1>

<p align="center">
  <strong>Show it. Don't spell it.</strong><br/>
  <code>Zero Jargon</code> · <code>Precise Capture</code> · <code>Rich Context</code>
</p>

<p align="center">
  The multimodal input layer for AI agents — talk to your agent like a boss over any app on your screen.<br/>
  Hotkey-triggered region capture turns <strong>vision (video), voice (audio), pointing (live <code>Alt</code> laser), and physical events (keyboard &amp; mouse)</strong> into tiny MP4s and structured JSON cues delivered straight to Antigravity.
</p>

> **Platform & Privacy**: **Windows 10/11 (x64)** supported today (macOS planned). 100% local capture and encoding in a private `0700` auto-expiring ring cache (`%LOCALAPPDATA%\llm-clipper\ring`) — **zero telemetry or cloud uploads**. Optional keyboard/mouse capture runs only while recording is active and pauses automatically when stopped.

<p align="center">
  <a href="https://cue.tiplab.org"><img src="https://img.shields.io/badge/Designed%20for-Antigravity-34d399?style=flat" alt="Designed for Antigravity" /></a>
  <a href="https://cue.tiplab.org"><img src="https://img.shields.io/badge/Website-cue.tiplab.org-10b981?style=flat" alt="Website" /></a>
  <a href="https://github.com/YiZhuang90/tiplab-cue/releases"><img src="https://img.shields.io/github/v/release/YiZhuang90/tiplab-cue?style=flat&amp;color=34d399" alt="Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="License: MIT" /></a>
</p>

<p align="center">
  <a href="https://cue.tiplab.org/#showcase">Demos</a> ·
  <a href="https://cue.tiplab.org/#case">Real Bug Fix Case</a> ·
  <a href="https://agentic.tiplab.org">TIPLab Agentic Suite</a> ·
  <a href="#why">Why</a> ·
  <a href="#how">How</a> ·
  <a href="#what">What</a> ·
  <a href="#installation">Install</a>
</p>

### Live Demo Gallery

> Bug fixing. Engineering. Design &amp; motion. Any pixel on your screen — same bottleneck, same single hotkey. Click any preview to watch the full 1080p voiced clip at **[cue.tiplab.org](https://cue.tiplab.org/#showcase)** (plus a full 69s end-to-end real bug-fix case study at **[cue.tiplab.org/#case](https://cue.tiplab.org/#case)**).

<table>
  <tr>
    <td width="33.3%" align="center">
      <a href="https://cue.tiplab.org/#showcase">
        <img src="https://cue.tiplab.org/videos/cue-intro.gif" alt="Bug Fix Demo" />
      </a>
      <br />
      <strong>Bug Fix</strong><br />
      <sub>Live Alt laser + voice + Shift+Click cues</sub>
    </td>
    <td width="33.3%" align="center">
      <a href="https://cue.tiplab.org/#showcase">
        <img src="https://cue.tiplab.org/videos/cad-intro-720.gif" alt="Engineering Demo" />
      </a>
      <br />
      <strong>Engineering</strong><br />
      <sub>Point at geometry instead of guessing CAD jargon</sub>
    </td>
    <td width="33.3%" align="center">
      <a href="https://cue.tiplab.org/#showcase">
        <img src="https://cue.tiplab.org/videos/motion-intro.gif" alt="Design &amp; Motion Demo" />
      </a>
      <br />
      <strong>Design &amp; Motion</strong><br />
      <sub>Communicate keyframes, loop periods &amp; easing curves</sub>
    </td>
  </tr>
</table>

---

## Why

**Models went multimodal. Our input box stayed stuck in plain text.**  
Most of the time, we don't stall because our ideas are vague—we stall because we don't know the **exact domain jargon** for a specific UI artifact, 3D CAD feature, animation easing curve, focus race, or interaction state. Across software UI, 3D geometry, motion design, and every visual craft on a monitor, you can immediately *see* and *feel* what is wrong, yet describing it in prose forces you into guesswork.

Lauren ([@poteto](https://x.com/poteto)) famously put her finger on the first half of this problem:

> *"learn new words. you can only ask for what you can imagine."*

Our answer is the other half of the equation: **give AI agents a true multimodal human-input layer — so you can direct any agent like a boss talking over your shoulder.**

Think about how a great boss works with an expert sitting beside them. A boss rarely memorizes internal CSS flags, CAD command names, or shader math—and they don't need to. Instead, a boss uses **high-bandwidth, multimodal communication**:
- **Pointing right at the screen** (*"Look at this edge here—this transition jumps when I hover."*)
- **Speaking out loud while demonstrating** (*"When I hold Shift and scroll here, nothing triggers."*)
- **Freezing the moment & circling what matters** (*"Stop right on that frame—box this panel, draw an arrow there."*)
- **Handing over a concrete multimodal cue** instead of writing a 400-word ticket.

**Cue** turns any screen into your agent's native canvas: zero jargon translation required, zero workflow interruption, and maximum context per token.

---

## How

Cue sits cleanly between human perception and any multimodal AI agent as a **domain-agnostic OS-level input layer** combining four synchronized channels (**vision**, **voice**, **pointing**, and **keyboard/mouse events**):

```text
┌─────────────────────────────────────────────────────────────────────────┐
│  1. HUMAN INTENT (Any App on Screen)                                    │
│     UI · 3D CAD · Motion Shaders · Docs · Point / Laser / Voice / Keys  │
└────────────────────────────────────┬────────────────────────────────────┘
                                     │ Ctrl+Shift+Y · Zero Focus Loss
                                     ▼
┌─────────────────────────────────────────────────────────────────────────┐
│  2. CUE — OS-Level Multimodal Input Layer (Domain-Agnostic)             │
│     Vision (MP4) + Voice + Pointing (#id Marks) + Events (.events.json) │
└────────────────────────────────────┬────────────────────────────────────┘
                                     │ MCP Stdio (10 Tools) + CF_HDROP
                                     ▼
┌─────────────────────────────────────────────────────────────────────────┐
│  3. ANY AI AGENT                                                        │
│     Antigravity (Live · Windows) │ Claude Code · Codex · Cursor (Soon)  │
└─────────────────────────────────────────────────────────────────────────┘
```

Every natural boss gesture you already make at your monitor maps to an unambiguous visual and structured cue:

| How a Boss Communicates | Real-World Bottleneck with Plain Prompts / Normal Recorders | How Cue Simulates It for Your Agent |
| :--- | :--- | :--- |
| 👉 **"Look right here on the screen"** | Typing coordinates or saying *"the second icon near the top right"* is ambiguous; normal live drawing steals focus/clicks from the app. | **Live `Alt`-Hold Laser Pen (During Recording)** — Hold `Alt` while recording (Windows) to project a 60fps glowing red fading laser trail (`1250ms` decay) directly over your target without stealing focus or mouse clicks (`WS_EX_TRANSPARENT` + `WDA_EXCLUDEFROMCAPTURE` + safe menu-bar suppression), then burns crisp vector trails into the MP4 & JSON. |
| 🗣️ **"Watch what happens when I talk & trigger it"** | Switching to a recorder app collapses hover/dropdown states; silent video still forces you to type intent; wrong mic selection ruins takes. | **Focused Region + Voice + Live VU Meter** — `Ctrl+Shift+Y` restores focus back to your target window before recording starts (`WDA_EXCLUDEFROMCAPTURE` green borders), captures `16 kHz` mono AAC voice alongside a live 10-segment dB VU meter in the HUD. |
| ⌨️ **"I'm holding this modifier / scrolling like this"** | Agents cannot see off-screen keys (`Shift`, `Ctrl`, `Alt`, `Win`), fast shortcut chords, mouse clicks, or scroll wheel direction between 1 fps video samples. | **Physical Keyboard Keycaps + Mouse Ripples + Wheel Cues** — Optional `WH_KEYBOARD_LL` / `WH_MOUSE_LL` hooks show live keycaps (including standalone modifiers) in the HUD and in a clean pure-black `76px` bottom bar, render 3-stage hollow click ripples (`LMB` / `RMB` / `MMB`), and record Wheel `↑`/`↓`. |
| ⏸️ **"Freeze right there—circle this, point to that"** | Fast transient UI glitches vanish in real-time demos before you can call them out. | **Post-Record Variable-Speed Review & Laser/Shape Annotator** — Click **Annotate** on the post-record toast (or side panel) to scrub or replay at `0.25x / 0.5x / 1x / 2x`, step frame-by-frame (`←` / `→`), draw fading **Laser** strokes or freeze-frame numbered **`#1` / `#2` Boxes & Arrows**, and burn them straight into `.mp4` + `.events.json`. |
| 📐 **"Right inside this panel (not the whole desktop)"** | Raw absolute screen coordinates break on mixed-DPI displays (`125% / 150% / 200%`), negative offsets, and cropped regions. | **Self-Describing `.events.json` (`relative_to_recording_region`)** — Outputs signed `(x, y)` and `(x_norm, y_norm)` coordinates relative to the top-left `(0, 0)` of the captured video region (with `inside_region: false` when outside), plus exact timestamps and annotation summaries. |
| 📎 **"Here, go fix it"** | Standard 60fps recordings dump megabytes onto Desktop/Videos and waste tokens; chat boxes often drop `.json` attachments when pasting `[.mp4, .json]`. | **Zero-Friction Delivery** — Keeps a 10s UI clip tiny (~14–100 KB at `Lite 2f`), copies **both** `.mp4` + `.events.json` (`CF_HDROP`) to clipboard, stores clips in a private auto-expiring ring cache, and bundles `rules/AGENTS.md` + MCP so your agent reads video + events + annotations automatically. |

---

## What

**Cue** (`v0.2.3`) is an ultra-lightweight Antigravity plugin (Tauri v2 tray daemon + pure Rust stdio MCP server + single-file `shadcn/ui` MCP App sidecar) built for zero-friction Human → Agent context capture.

### Core Capabilities

- **Capture & Mixed-DPI Precision**
  - **2-Stage Non-Intrusive Capture (`Ctrl+Shift+Y`)**: Crisp selection overlay on Stage 1; hides, restores previous window focus, flushes DWM frames, and switches to click-through outer borders invisible to capture (`WDA_EXCLUDEFROMCAPTURE`) on Stage 2.
  - **Mixed-DPI Physical Coordinate Engine**: DXGI adapter/output matching with inward even-pixel snapping and an embedded `PerMonitorV2` manifest on `ffmpeg.exe`.
  - **Agent-Tuned Presets**:
    - `Lite 2f` (`2 fps`, CRF 30, max edge `1280px`) — crisp IDE/UI text at **~14–100 KB** per 10s clip.
    - `Smooth 5f` (`5 fps`, CRF 27) — fluid micro-interactions and hover transitions.
    - `Custom` (`1–30 fps`, scale `%`, bitrate cap, CRF).
  - **Crash-Resilient Recording**: Writes Matroska (`.part.mkv`) guarded by Job Objects / `PR_SET_PDEATHSIG`, then remuxes/burns overlays into `+faststart` `.mp4` + `320px` `.jpg` poster.

- **Multimodal Cues & Dual-Mode Laser Annotations**
  - **Independent Channels**: Toggle Microphone (`16 kHz` AAC + 10-segment VU bar), Keyboard (`WH_KEYBOARD_LL` + pure-black `76px` keycap banner), and Mouse (`WH_MOUSE_LL` click ripples + wheel keycaps) independently.
  - **Live `Alt`-Hold Laser Pen**: Always ready during Windows recordings—hold bare `Alt` to draw live fading laser trails without leaving or disturbing your app.
  - **Post-Record Review & Annotator**: Dedicated review canvas (`0.25x–2x` speed, `Space` play/pause, `-1f / +1f` step, `Laser`, `#id` **Box**, `#id` **Arrow**, 4 semantic colors, `Ctrl+Z` undo, one-click FFmpeg ASS burn-in that updates `.mp4`, `.events.json`, and clipboard).
  - **EN / ZH Language Switcher**: Default English (`EN` / `中` synced live across selection overlay, HUD, toast, annotator, and MCP App panel).

- **Private Ring Cache & Agent Delivery**
  - **Private Auto-Cleaning Ring Cache**: Clips stay in a `0700` ring cache (`%LOCALAPPDATA%\llm-clipper\ring`, 30-min access lease, protecting newest + clipboard clips) unless explicitly saved via **Save As…** or **Save copy**.
  - **10s Auto-Fading Save Toast**: Non-blocking corner toast offering **Events/Keys** text summary copy, **Annotate**, **Save As…**, and auto-dismiss (hover pauses).
  - **Dual-File Clipboard + Bundled Rules/Skills + MCP App**: Places `[.mp4, .events.json]` onto `CF_HDROP`; bundled `rules/AGENTS.md` + `skills/cue/SKILL.md` auto-pair pasted `<uuid>.mp4` files with `ring\<uuid>.events.json`; `clipper-mcp` exposes `10` tools (`get_latest_clip`, `wake_clipper_overlay`, `open_clipper`, etc.) and an embedded `< 1 MiB` `shadcn/ui` side pane.

---

## Installation

### Option 1: Direct Antigravity CLI Install (Recommended, Zero Toolchain)

```bash
agy plugin install https://github.com/YiZhuang90/tiplab-cue
```

Passes `agy plugin validate --strict` cleanly. On first MCP startup, [`scripts/mcp-launcher.mjs`](scripts/mcp-launcher.mjs) (run via Antigravity's built-in `node` runtime) downloads the exact version-pinned `v0.2.3` Windows release binaries (`clipper-mcp`, `clipper-daemon`, DPI-aware `ffmpeg`), verifies SHA-256 checksums against `SHA256SUMS.txt`, and caches them into `$PLUGIN_DATA` automatically—no Rust, external Node.js, or manual FFmpeg setup required.

### Option 2: One-Line PowerShell Installer (Windows, Zero Toolchain)

```powershell
irm https://raw.githubusercontent.com/YiZhuang90/tiplab-cue/main/scripts/install.ps1 | iex
```

Downloads the full prebuilt plugin bundle from GitHub Releases, verifies SHA-256 checksums, and installs into `%USERPROFILE%\.gemini\config\plugins\cue`.

### Option 3: Build & Install from Source on Windows

Prerequisites: **Rust** (`cargo`, `rustc`), **Node.js & npm**, **FFmpeg** on `PATH` (or `-FfmpegPath`), Windows 10/11 (WebView2; optional Windows SDK `mt.exe`).

```powershell
# Build UI + release binaries and install to %USERPROFILE%\.gemini\config\plugins\cue
powershell -ExecutionPolicy Bypass -File .\scripts\install_plugin.ps1

# Or inside an active Antigravity session after editing source:
powershell -ExecutionPolicy Bypass -File .\scripts\deploy_and_refresh.ps1
```

---

## What Your Agent Receives (`.events.json`)

When keyboard/mouse capture or laser annotations are present, Cue writes `<clip_id>.events.json` alongside `<clip_id>.mp4` and places both onto your clipboard:

```json
{
  "clip_id": "168f1801-dbca-4566-b44e-762883b732ea",
  "started_at_ms": 1796491863058,
  "capture_keyboard": true,
  "capture_mouse": true,
  "video_width": 1634,
  "video_height": 350,
  "encoded_width": 1634,
  "encoded_height": 426,
  "banner_height_px": 76,
  "banner_position": "bottom",
  "coordinate_system": {
    "kind": "relative_to_recording_region",
    "origin": "top_left_of_recording_region",
    "units": "recording_region_pixels_and_normalized_ratio",
    "outside_region_allowed": true,
    "description": "All (x, y) coordinates in events and annotations are signed pixels relative to the top-left (0, 0) of the recorded video region (NOT absolute screen coordinates). All normalized ratios (x_norm, y_norm, w_norm, h_norm) divide by the recording region dimensions (video_width, video_height). Negative values or x >= video_width / y >= video_height indicate events outside the recording region (inside_region: false). When a bottom keylog banner is attached (banner_height_px > 0, banner_position: \"bottom\"), encoded_height = video_height + banner_height_px; annotations placed inside the banner band intentionally have y >= video_height and y_norm >= 1.0."
  },
  "events": [
    { "t_ms": 1224, "kind": "key", "label": "Win", "modifiers": ["Win"], "action": "down", "pressed_keys": ["Win"] },
    { "t_ms": 5356, "kind": "mouse_click", "label": "Shift+LMB", "modifiers": ["Shift"], "action": "down", "pressed_keys": ["Shift", "LMB"], "x": 496, "y": 135, "x_norm": 0.3035, "y_norm": 0.3857, "inside_region": true },
    { "t_ms": 8799, "kind": "mouse_click", "label": "RMB", "modifiers": [], "action": "down", "pressed_keys": ["RMB"], "x": -42, "y": -18, "x_norm": -0.0257, "y_norm": -0.0514, "inside_region": false }
  ],
  "annotations": [
    { "id": 1, "tool": "rect", "color": "#f59e0b", "t_start_ms": 5400, "t_end_ms": 7400, "points": [], "bbox": { "x": 420, "y": 90, "width": 160, "height": 84, "x_norm": 0.257, "y_norm": 0.2571, "w_norm": 0.0979, "h_norm": 0.24 } }
  ],
  "summary_lines": [
    "[00:01.2] 按键: Win",
    "[00:05.3] 鼠标: Shift+LMB @ (496, 135)",
    "[00:08.7] 鼠标: RMB @ (-42, -18) [框外]",
    "[00:05.4–00:07.4] 标注 #1 (box): (420, 90) 160×84"
  ]
}
```

---

## Bundled Plugin Components

- **`plugin.json`** — Antigravity plugin manifest (`name: "cue"`, `displayName: "Cue"`).
- **`mcp_config.json`** — Launches [`scripts/mcp-launcher.mjs`](scripts/mcp-launcher.mjs) via Antigravity's built-in `node` runtime so `${PLUGIN_ROOT}` and `${PLUGIN_DATA}` expand cleanly.
- **`rules/AGENTS.md`** — Always-on rule instructing the agent to auto-pair pasted `<uuid>.mp4` attachments with `%LOCALAPPDATA%\llm-clipper\ring\<uuid>.events.json`.
- **`skills/cue/SKILL.md`** — Workflow instructions for `get_latest_clip`, `wake_clipper_overlay`, `open_clipper`, and multimodal video + events synthesis.

---

## Architecture & Repository Layout

```text
tiplab-cue/
├── Cargo.toml                  # Rust workspace
├── crates/
│   ├── clipper-core/           # Settings/i18n, DPI region math, FFmpeg args, key/mouse timeline & ASS generator, ring cache, IPC
│   ├── clipper-daemon/         # Tauri v2 daemon: hotkey, selection overlay, HUD, toast, review annotator, WH_*_LL + live Alt laser, CF_HDROP
│   └── clipper-mcp/            # Pure Rust stdio MCP server (10 tools + embedded single-file MCP App UI)
├── ui/                         # Vite + React 19 + Tailwind v4 + shadcn/ui (overlay/annotator + dist/app.html)
├── plugin.json                 # Antigravity plugin manifest
├── mcp_config.json             # Plugin MCP definition
├── rules/AGENTS.md             # Always-on MP4 + .events.json auto-pairing rule
├── skills/                     # Bundled Antigravity skills
├── scripts/
│   ├── install.ps1             # One-line zero-toolchain Windows installer
│   ├── mcp-launcher.mjs        # Built-in Node lazy Release fetcher (strict vX.Y.Z + SHA-256) & stdio bridge
│   ├── install_plugin.ps1      # Source build & deploy script
│   └── deploy_and_refresh.ps1  # Build-check + deploy + Antigravity MCP refresh
├── .github/workflows/          # GitHub Actions CI Release builder
└── tests/                      # Rust integration, live FFmpeg calibration, and MCP stdio tests
```

---

## Development & Verification

```powershell
# Frontend typecheck & bundle (outputs dist/app.html < 1 MiB)
cd ui
npx tsc --noEmit
npm run build

# Rust workspace & live FFmpeg calibration tests
cd ..
cargo test --workspace

# MCP stdio & launcher compliance tests
node tests/mcp_stdio.mjs
node tests/mcp_launcher.mjs

# Strict Antigravity plugin validation
agy plugin validate --strict .
```

---

## Development Status & Roadmap

<p>
  <img src="https://img.shields.io/badge/Designed%20for-Antigravity-34d399?style=flat" alt="Designed for Antigravity (Live)" />
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11-10b981?style=flat" alt="Windows 10/11 (Live)" />
  <img src="https://img.shields.io/badge/Claude%20Code-Soon-52525b?style=flat" alt="Claude Code (Soon)" />
  <img src="https://img.shields.io/badge/Codex-Soon-52525b?style=flat" alt="Codex (Soon)" />
  <img src="https://img.shields.io/badge/Cursor-Soon-52525b?style=flat" alt="Cursor (Soon)" />
  <img src="https://img.shields.io/badge/macOS-Planned-52525b?style=flat" alt="macOS (Planned)" />
</p>

Because **Antigravity** provides native omni-modal support (reading video + audio directly alongside structured tool/sidecar context), **Cue** ships first for **Antigravity on Windows**, and will next expand outward across agent harnesses and macOS:

- ✅ **Current (`v0.2.3` — Live)**: Full Antigravity plugin on **Windows** (video + voice + keyboard/mouse + live `Alt`-hold laser + post-record review annotator + dual-file clipboard + MCP App sidecar).
- 🔜 **Multi-Harness Expansion**: Package standalone binaries + generic MCP / `SKILL.md` adapters for other AI coding harnesses (Claude Code, Cursor, Codex, etc.).
- 🔜 **macOS Parity**: Full macOS support via `CGEventTap` keyboard/mouse/laser capture and ScreenCaptureKit / `avfoundation`.
- 🔜 **Antigravity Marketplace**: Submit partner bundle for one-click **+** installation inside Antigravity Customizations.

---

## License

[MIT](LICENSE) © 2026 YiZhuang90
