#!/bin/sh
# Re-renders art/ from art/src with the installed Google Chrome (headless). Run from the repo root.
set -e
C="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
SRC="$(cd art/src && pwd)"; OUT="$(cd art && pwd)"
shot() { "$C" --headless=new --disable-gpu --hide-scrollbars --allow-file-access-from-files \
  --virtual-time-budget=3000 --force-device-scale-factor="$4" \
  --window-size="$2" --screenshot="$OUT/$3" "file://$SRC/$5?$1" 2>/dev/null; }
shot "view=hero&theme=light" 1280,480 banner-light.png   2 panel.html
shot "view=hero&theme=dark"  1280,480 banner-dark.png    2 panel.html
shot "view=card&theme=light" 1280,640 social-preview.png 1 panel.html
python3 "$HOME/.claude/skills/logo-design/scripts/render_png.py" "$SRC/icon.svg" --out-dir "$OUT" --size 512 >/dev/null || true
