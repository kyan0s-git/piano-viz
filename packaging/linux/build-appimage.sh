#!/usr/bin/env bash
# Build piano-viz-x86_64.AppImage from a release build.
# usage: packaging/linux/build-appimage.sh [OUTDIR]   (run from the repo root)
set -euo pipefail
out="${1:-dist}"
mkdir -p "$out"
cargo build --release --bins
app="$(mktemp -d)/AppDir"
install -Dm755 target/release/piano-viz "$app/usr/bin/piano-viz"
install -Dm755 target/release/pv "$app/usr/bin/pv"
install -Dm644 assets/grand.pvgrand "$app/usr/share/piano-viz/grand.pvgrand"
install -Dm644 packaging/linux/io.github.kyan0s_git.PianoViz.desktop "$app/usr/share/applications/io.github.kyan0s_git.PianoViz.desktop"
install -Dm644 packaging/linux/io.github.kyan0s_git.PianoViz.metainfo.xml "$app/usr/share/metainfo/io.github.kyan0s_git.PianoViz.appdata.xml"
for n in 16 24 32 48 64 128 256 512; do
  install -Dm644 "packaging/icons/piano-viz-$n.png" "$app/usr/share/icons/hicolor/${n}x${n}/apps/io.github.kyan0s_git.PianoViz.png"
done
tool="${LINUXDEPLOY:-$(dirname "$app")/linuxdeploy-x86_64.AppImage}"
if [ ! -x "$tool" ]; then
  curl -fsSL -o "$tool" https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage
  chmod +x "$tool"
fi
# APPIMAGE_EXTRACT_AND_RUN: works where FUSE isn't available (CI, containers).
APPIMAGE_EXTRACT_AND_RUN=1 OUTPUT="$out/piano-viz-x86_64.AppImage" \
  "$tool" --appdir "$app" \
  --desktop-file "$app/usr/share/applications/io.github.kyan0s_git.PianoViz.desktop" \
  --icon-file packaging/icons/piano-viz-256.png --icon-filename io.github.kyan0s_git.PianoViz \
  --output appimage
echo "wrote $out/piano-viz-x86_64.AppImage"
