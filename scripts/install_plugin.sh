#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
destination="${LLM_CLIPPER_PLUGIN_DIR:-$HOME/.gemini/config/plugins/llm-clipper}"
ffmpeg_path="${LLM_CLIPPER_FFMPEG:-$(command -v ffmpeg || true)}"
if [[ ! -f "$ffmpeg_path" || ! -x "$ffmpeg_path" ]]; then
  printf '%s\n' 'Install FFmpeg or set LLM_CLIPPER_FFMPEG to the executable path.' >&2
  exit 1
fi

case "$(uname -s)" in
  Darwin|Linux) ;;
  *) printf '%s\n' 'Use install_plugin.ps1 on Windows.' >&2; exit 1 ;;
esac

(cd -- "$root/ui" && npm ci && npm run build)
(cd -- "$root" && cargo build --release --locked -p clipper-mcp -p clipper-daemon)

mkdir -p -- "$destination/bin" "$destination/dist" "$destination/assets" "$destination/skills" "$destination/rules"
install -m 0755 "$root/target/release/clipper-mcp" "$destination/bin/clipper-mcp"
if [[ "$(uname -s)" == Darwin ]]; then
  bundle="$destination/bin/LLM Clipper.app/Contents"
  mkdir -p -- "$bundle/MacOS"
  install -m 0755 "$root/target/release/clipper-daemon" "$bundle/MacOS/clipper-daemon"
  install -m 0755 "$ffmpeg_path" "$bundle/MacOS/ffmpeg"
  install -m 0644 "$root/crates/clipper-daemon/Info.plist" "$bundle/Info.plist"
  codesign --force --sign "${LLM_CLIPPER_CODESIGN_IDENTITY:--}" "$bundle/MacOS/ffmpeg"
  codesign --force --sign "${LLM_CLIPPER_CODESIGN_IDENTITY:--}" "$bundle/.."
else
  install -m 0755 "$root/target/release/clipper-daemon" "$destination/bin/clipper-daemon"
  install -m 0755 "$ffmpeg_path" "$destination/bin/ffmpeg"
fi
install -m 0644 "$root/dist/app.html" "$destination/dist/app.html"
install -m 0644 "$root/plugin.json" "$destination"
cat > "$destination/mcp_config.json" <<'EOF'
{
  "mcpServers": {
    "llm_clipper": {
      "command": "env",
      "args": ["${PLUGIN_ROOT}/bin/clipper-mcp"],
      "env": {
        "LLM_CLIPPER_APP_HTML": "${PLUGIN_ROOT}/dist/app.html"
      }
    }
  }
}
EOF
for directory in assets skills rules; do
  cp -R -- "$root/$directory/." "$destination/$directory/"
done
printf 'Installed LLM Clipper to %s. Refresh llm-clipper_llm_clipper in Antigravity.\n' "$destination"
