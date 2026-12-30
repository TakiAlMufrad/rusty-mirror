#!/usr/bin/env bash
# Verifies the bundle works on its own (no MSYS2 on PATH).
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"; B="$HERE/out/iphone"
export PATH="$B:/c/Windows/System32:/c/Windows"
export GST_PLUGIN_SYSTEM_PATH="$(cygpath -w "$B/plugins")" GST_PLUGIN_PATH="" GST_REGISTRY="$(cygpath -w "$HERE/out/test-registry.bin")"
cp "$HERE/out/gst-inspect-1.0.exe" "$B/" 2>/dev/null
for e in appsrc queue h264parse decodebin d3d11h264dec d3d11videosink videoconvert videoscale videoflip fdkaacdec avdec_aac audioconvert audioresample volume level wasapisink autoaudiosink; do
  if "$B/gst-inspect-1.0.exe" "$e" >/dev/null 2>&1; then echo "OK   $e"; else echo "MISS $e"; fi
done
rm -f "$B/gst-inspect-1.0.exe"
timeout 8 "$B/uxplay.exe" -n "PM-Test" -nh -vs d3d11videosink -as wasapisink 2>&1 | head -40
