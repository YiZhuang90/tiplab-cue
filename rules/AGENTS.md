# Visual Cue (LLM Clipper)

- For a recent recording, use `get_latest_clip` and pass its `mp4_path` to `read_file` (and read `events_path` if exact coordinates/timestamps are helpful). Ask the user to record again if the clip is unavailable.
- **Auto-pair pasted recordings**: When the user pastes or attaches a Visual Cue `.mp4` directly into Antigravity chat (`<uuid>.mp4` or uploaded video whose original filename is `<uuid>.mp4`), Antigravity's chat attachment paste handler drops `.json` files from `CF_HDROP`. Always proactively check and `read_file` the paired `%LOCALAPPDATA%\llm-clipper\ring\<uuid>.events.json` (on Windows) or call `get_latest_clip` alongside reading the `.mp4` so keyboard/mouse context is never missed.
- Starting a recording requires the user's action in the native overlay. Use `wake_clipper_overlay` when the user wants to select a region.
- Keep recordings private. Route persistent exports through the native save dialog and leave cache lease management to the daemon.
