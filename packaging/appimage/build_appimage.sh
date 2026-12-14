#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BUNDLE_DIR="$ROOT_DIR/build/linux/x64/release/bundle"
APPDIR="$ROOT_DIR/packaging/appimage/AppDir"

if [[ ! -d "$BUNDLE_DIR" ]]; then
  echo "Bundle directory not found: $BUNDLE_DIR"
  echo "Run 'flutter build linux --release' first."
  exit 1
fi

rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/lib" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/icons/hicolor/scalable/apps"

cp -a "$BUNDLE_DIR"/* "$APPDIR/usr/bin/"
cp "$ROOT_DIR/packaging/arch/betterytm.desktop" "$APPDIR/betterytm.desktop"
cp "$ROOT_DIR/packaging/arch/betterytm.desktop" "$APPDIR/usr/share/applications/betterytm.desktop"

cat > "$APPDIR/betterytm.svg" <<'EOF'
<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#FA243C"/>
      <stop offset="100%" stop-color="#5E2BFF"/>
    </linearGradient>
  </defs>
  <rect width="256" height="256" rx="56" fill="url(#g)"/>
  <path d="M104 176V84l80-16v92" fill="none" stroke="#fff" stroke-width="16" stroke-linecap="round" stroke-linejoin="round"/>
  <circle cx="88" cy="176" r="20" fill="#fff"/>
  <circle cx="168" cy="160" r="20" fill="#fff"/>
</svg>
EOF
cp "$APPDIR/betterytm.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/betterytm.svg"
cp "$APPDIR/betterytm.svg" "$APPDIR/.DirIcon"

cat > "$APPDIR/AppRun" <<'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "${0}")")"
export LD_LIBRARY_PATH="${HERE}/usr/bin/lib:${HERE}/usr/lib:${LD_LIBRARY_PATH:-}"
exec "${HERE}/usr/bin/betterytm" "$@"
EOF
chmod +x "$APPDIR/AppRun"

TMP_DL_DIR=""
cleanup() {
  if [[ -n "$TMP_DL_DIR" && -d "$TMP_DL_DIR" ]]; then
    rm -rf "$TMP_DL_DIR"
  fi
}
trap cleanup EXIT

TOOL_BIN="${APPIMAGETOOL:-appimagetool}"
if ! command -v "$TOOL_BIN" >/dev/null 2>&1; then
  TMP_DL_DIR="$(mktemp -d)"
  TOOL_BIN="$TMP_DL_DIR/appimagetool-x86_64.AppImage"
  wget -q -O "$TOOL_BIN" "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
  chmod +x "$TOOL_BIN"
fi

if ! ARCH=x86_64 "$TOOL_BIN" --appimage-extract-and-run "$APPDIR" "$ROOT_DIR/BetterYTM-x86_64.AppImage"; then
  ARCH=x86_64 "$TOOL_BIN" "$APPDIR" "$ROOT_DIR/BetterYTM-x86_64.AppImage"
fi
echo "Built $ROOT_DIR/BetterYTM-x86_64.AppImage"
