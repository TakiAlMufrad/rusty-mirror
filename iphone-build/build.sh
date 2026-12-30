#!/usr/bin/env bash
# Builds UxPlay (AirPlay receiver) for Phone Mirror's iPhone mode and collects a minimal runtime.
# Run inside the MSYS2 UCRT64 shell:  bash "/g/claude workspace/iphone-build/build.sh"
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
WORK=/c/pm-iphone-work
OUT="$HERE/out/iphone"
UXPLAY_COMMIT=026f9ba0a59d41002958e32f594c50d4be12c687

pacman -S --needed --noconfirm git \
  mingw-w64-ucrt-x86_64-cmake mingw-w64-ucrt-x86_64-gcc mingw-w64-ucrt-x86_64-ninja \
  mingw-w64-ucrt-x86_64-pkgconf mingw-w64-ucrt-x86_64-libplist mingw-w64-ucrt-x86_64-openssl \
  mingw-w64-ucrt-x86_64-gstreamer mingw-w64-ucrt-x86_64-gst-plugins-base \
  mingw-w64-ucrt-x86_64-gst-plugins-good mingw-w64-ucrt-x86_64-gst-plugins-bad \
  mingw-w64-ucrt-x86_64-ntldd

mkdir -p "$WORK"; cd "$WORK"
if [ ! -d UxPlay ]; then git clone https://github.com/FDH2/UxPlay; fi
cd UxPlay
git reset --hard -q
git checkout -q "$UXPLAY_COMMIT"
git apply "$HERE/uxplay-fdkaac.patch"
git apply "$HERE/uxplay-lan-adapter.patch"  # advertise on the real LAN adapter, not a VPN one
git apply "$HERE/uxplay-d3d11-zerocopy.patch"  # no videoscale after d3d11convert: frames stay on the GPU
cmake -G Ninja -B build -DCMAKE_BUILD_TYPE=Release -DNO_MARCH_NATIVE=ON
ninja -C build

AAC_PLUGIN=libgstfdkaac.dll
if [ ! -f /ucrt64/lib/gstreamer-1.0/$AAC_PLUGIN ]; then
  echo "!!! fdkaac plugin not available, falling back to gst-libav"
  pacman -S --needed --noconfirm mingw-w64-ucrt-x86_64-gst-libav
  AAC_PLUGIN=libgstlibav.dll
fi

rm -rf "$OUT"; mkdir -p "$OUT/plugins"
cp build/uxplay.exe "$OUT/"
strip "$OUT/uxplay.exe" || true
PLUGINS="libgstcoreelements.dll libgstapp.dll libgstplayback.dll libgsttypefindfunctions.dll
 libgstvideoparsersbad.dll libgstd3d11.dll libgstvideoconvertscale.dll libgstvideofilter.dll
 libgstautodetect.dll libgstaudioconvert.dll libgstaudioresample.dll libgstvolume.dll
 libgstlevel.dll libgstwasapi.dll $AAC_PLUGIN"
for p in $PLUGINS; do cp "/ucrt64/lib/gstreamer-1.0/$p" "$OUT/plugins/"; done

# copy every DLL that the exe and the plugins need (only ones from /ucrt64/bin)
deps() { ntldd -R "$1" 2>/dev/null | grep -i 'ucrt64' | sed -E 's/.*=> (.*\.dll).*/\1/I' ; }
{ deps "$OUT/uxplay.exe"; for p in $PLUGINS; do deps "$OUT/plugins/$p"; done; } | sort -u | while read -r d; do
  u=$(cygpath -u "$d"); cp -n "$u" "$OUT/" ; done
cp /ucrt64/bin/gst-inspect-1.0.exe "$HERE/out/" || true
cp LICENSE "$OUT/UxPlay-LICENSE.txt"
echo "=== bundle ==="; ls -la "$OUT" "$OUT/plugins"; du -sh "$OUT"
