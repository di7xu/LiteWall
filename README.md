# Native Video Wallpaper

A small, native Windows wallpaper player built with Rust, Direct3D 11, and Media Foundation. No Electron, WebView, bundled codec pack, or background service.

> **Status:** early implementation. Explorer attachment varies by Windows build and third-party shell configuration. RAM, codec coverage, and CPU/GPU usage depend on the video, driver, and display setup; the project does not promise fixed resource numbers.

## Features

- Media Foundation Media Engine with a D3D11 DXGI device manager and a two-buffer flip-discard swap chain.
- MP4, MKV, WebM, MOV, and WMV file selection; decoding is provided by Windows-installed codecs.
- Muted by default; audio stream selection is disabled while muted when Media Foundation exposes stream metadata.
- Fill, Fit, and Stretch scaling, looping, and tray volume controls.
- Desktop host discovery for the `Progman` and `WorkerW` shell layouts; configurable fullscreen/maximized-window, battery, and lock pause hooks plus shell/display-change reattachment.
- Single-instance launch: a second invocation can request the running process to switch video.
- Per-user settings in `%APPDATA%\NativeVideoWallpaper\config.json`.

The app renders video frames from Media Foundation to a GPU-backed DXGI surface. That avoids routing frames through an application-managed CPU bitmap, but Windows codecs and the graphics driver still allocate their own buffers. Measure on the target hardware before relying on a particular RAM or CPU budget.

## Quick start

1. Download `NativeVideoWallpaper.exe` from the [latest release](https://github.com/di7xu/LiteWall/releases).
2. Run it; on first launch, select a video. A tray icon appears in the notification area.
3. Use the tray menu to switch video, pause, adjust audio/scaling, configure power behavior, or exit.

You can also pass a video path on the command line or drop a video onto the executable:

```powershell
.\NativeVideoWallpaper.exe "C:\Videos\wallpaper.mp4"
```

The Explorer `.mp4` context-menu verb and Windows startup entry are opt-in and can be removed from the same tray menu.

## Build from source

Requirements: Windows 10/11, Rust, and the `x86_64-pc-windows-msvc` Rust target. The workflow uses the native Windows Media Foundation and Direct3D libraries; no codec/runtime package is downloaded by the app.

```powershell
rustup target add x86_64-pc-windows-msvc
.\scripts\build.ps1
```

The standalone executable is written to `dist\NativeVideoWallpaper.exe`. The script uses Cargo release settings with static CRT linking. For a GitHub release, push a tag such as `v0.1.0`; the Windows Actions workflow builds and attaches the executable.

## Architecture

- `src\app.rs`: Win32 window, launch flow, messages, tray actions, and power/pause coordination.
- `src\media.rs`: Media Engine, DXGI device manager, flip-discard swap chain, frame transfer, mute/volume, and scaling.
- `src\desktop.rs`: Explorer desktop host discovery and virtual-desktop placement.
- `src\config.rs`: JSON preferences and local diagnostic log.
- `src\system.rs`: fullscreen detection, power state, and per-user integration.
- `src\tray.rs`: notification-area icon and native context menu.

## Notes and troubleshooting

- **A video does not open:** Media Foundation support depends on installed Windows codecs. MKV/WebM are containers; the contained audio/video codec must also be supported. Install codecs only from a source you trust. This app does not download FFmpeg or codecs.
- **Black screen or wallpaper behind icons:** restart Explorer or sign out/in, then relaunch. Shell behavior differs between Windows 10 and Windows 11 updates; consult `%APPDATA%\NativeVideoWallpaper\app.log`.
- **Second display is blank or clipped:** the current renderer uses one virtual-desktop-sized child surface. Multi-monitor shell layouts and mixed-DPI setups need validation on the specific Windows build.
- **Startup and context-menu settings:** they are stored under the current user's registry hive; no administrator access is requested.
- **Resource use:** use Task Manager and GPUView/Windows Performance Recorder with your own video and display setup. A 4K surface consumes materially more GPU memory than a 1080p surface.
- **No sound:** playback starts muted. Toggle **Audio: Muted** in the tray menu; volume can be adjusted there.

## Comparison

This project focuses on one wallpaper video and a native tray menu. It intentionally does not include multi-scene playlists, online content, effects, or a full wallpaper marketplace, which keeps the application surface smaller than feature-rich wallpaper suites.

## License

MIT; see [LICENSE](LICENSE).
