<img src="logo1024.png" width="128" alt="Rusty Mirror logo">

# Rusty Mirror

See and control your Android phone, or see your iPhone, on a Windows PC. Fully local, no account, no cloud.

- **Android:** full control over USB or Wi-Fi (same network), one-click "Connect again", recording, audio. Powered by [scrcpy](https://github.com/Genymobile/scrcpy).
- **iPhone / iPad:** view only, over AirPlay. Powered by [UxPlay](https://github.com/FDH2/UxPlay) with a GPU-only video path.
- **Small:** the installer is about 2 MB. On first launch the app downloads its engine (about 11 MB) from this repo's release and checks it against a SHA-256 fingerprint built into the app. iPhone support is a separate download on the iPhone page.
- **Find and pair over Wi-Fi:** the Wireless page lists phones on your network with Wi-Fi debugging on, and shows a QR code for Android 11+'s "Pair device with QR code".
- **Always up to date:** the app checks the latest release when it opens. An older version asks you to update and does it in one click (closes, installs, reopens).
- **Clean exit:** closing the window ends every process it started (mirror windows, adb, the AirPlay receiver). The app puts itself in a Windows job object, so nothing is left running even after a crash.

## Install

Download `Rusty-Mirror-Setup-*.exe` from [Releases](../../releases/latest) and run it. It installs for your user (no admin prompt) to `%LOCALAPPDATA%\Programs\Rusty Mirror`, adds a Start menu entry so Windows search finds it, and registers an uninstaller in Settings > Apps.

Windows SmartScreen may warn because the installer isn't code-signed. Click **More info > Run anyway**.

## Build

```sh
# Linux cross-build
sudo apt install gcc-mingw-w64-x86-64 nsis
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
cd installer && makensis rusty-mirror.nsi
```

The engine archives (`engine-win64.zip`, `iphone-win64.zip`) live in the `components-1` release. Their fingerprints are pinned in `components.rs`. The iPhone receiver is built on Windows with MSYS2 UCRT64 using `iphone-build/build.sh` and the patches next to it.

## Credits

scrcpy (Apache 2.0), UxPlay (GPL v3), GStreamer (LGPL), FDK AAC, OpenSSL, Inter (SIL OFL), Phosphor icons (MIT). The interface follows the [unslop](https://github.com/heydamir/unslop) guidelines by Damir Sokolovsky (CC BY 4.0).

Rusty Mirror's own code is MIT licensed.
