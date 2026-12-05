---
name: llm-clipper
description: Read a recent Visual Cue (LLM Clipper) recording when the user says 刚录的视频, 最新录屏, 看下录屏, pastes a Visual Cue mp4, or requests the recorder panel or selection overlay.
---

# Visual Cue (LLM Clipper)

- When the user refers to a recent recording, call `get_latest_clip`, then call `read_file` on the returned `mp4_path`. If `events_path` / `keystrokes_summary` is present in the result, combine that keyboard/mouse timeline (and read `events_path` when exact coordinates or timestamps help) with the video frames. If the cache has no available clip or a file has disappeared, ask the user to record again.
- **Auto-pair pasted MP4s**: When the user directly pastes a `.mp4` into chat (`<uuid>.mp4`), Antigravity's chat paste box filters out `.json` files from multi-file `CF_HDROP` even though both `.mp4` and `.events.json` are on the clipboard. Whenever you see a Visual Cue `<uuid>.mp4` attached, automatically read `%LOCALAPPDATA%\llm-clipper\ring\<uuid>.events.json` (on Windows) or call `get_latest_clip` to ingest the paired interaction JSON as well.
- Use `open_clipper` to display the panel and `wake_clipper_overlay` to bring up the native selection window. The user selects a region and starts recording in that window.
- Keep recordings in their private cache unless the user chooses a destination through the native save dialog. Use clip paths only to answer the user's recording request.
