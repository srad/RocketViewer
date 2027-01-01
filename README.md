<div align="center">

# RocketViewer

**Blazing-fast, GPU-accelerated, offline-first image & video viewer with non-destructive editing in Rust.**

[![Version](https://img.shields.io/badge/Version-0.1.0-brightgreen?style=flat-square)](#quick-start)
[![Rust](https://img.shields.io/badge/Rust-1.99%2B-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows%2011%20%7C%20Linux-0078D4?style=flat-square&logo=windows11)](#platforms)
[![UI](https://img.shields.io/badge/UI-Rune%20%2B%20wgpu-7B61FF?style=flat-square)](#architecture)
[![i18n](https://img.shields.io/badge/i18n-en--US%20%7C%20de--DE%20%7C%20fr--FR%20%7C%20es--ES-2EA043?style=flat-square)](#localization)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue?style=flat-square)](LICENSE-MIT)

</div>

[![RocketViewer showing Alpine Dusk with editing tools on the left and the Media Inspector histogram and file details on the right](docs/screenshots/studio-viewer.png)](docs/screenshots/studio-viewer.png)

[Open the Alpine Dusk demo image](docs/demo/alpine-dusk.jpg)

---

## Overview

**RocketViewer** is an offline image and video viewer written in Rust. Browse a folder, inspect a photo or edit a copy while preserving the original.

Switch between Viewer and Library from the top toolbar. In Viewer, use the larger custom icons on the left to rotate, flip, crop or resize an image. Open the Media Inspector to check the histogram and file details. Selected controls use the system accent color, adjusted for contrast when needed.

## Quick Start

From the repository root, open the included demo image or substitute your own file path.

```powershell
# Windows 11 (PowerShell)
cargo run -p rv-ui-rune --features rune-ui -- docs/demo/alpine-dusk.jpg
```

```bash
# Linux
cargo run -p rv-ui-rune --features rune-ui -- docs/demo/alpine-dusk.jpg
```

To run the verification suite, use `./scripts/test-all.ps1` on Windows or `./scripts/test-all.sh` on Linux.

## Building GitHub release assets

Run the following command at the repository root in PowerShell 7.2 or newer. The full build uses a Windows x64 host and Docker Desktop in Linux container mode.

```powershell
pwsh -File .\release.ps1
```

The script reads the application version from Cargo. It produces twelve packages and a standard `SHA256SUMS` file. The script never uploads, signs or installs anything.

| Platform | Architectures | Installers | Portable |
|---|---|---|---|
| Windows | x64, arm64 | MSI with libmpv | ZIP with libmpv |
| Linux | x64, arm64 | DEB, RPM with system libmpv | tar.gz and AppImage with bundled libmpv |

For example, the Windows x64 portable archive is named `RocketViewer-0.1.0-windows-x64-portable.zip`. The output root defaults to `D:\RocketViewer\Releases` when D is available on Windows, otherwise `dist` under the checkout. Use `-OutputDirectory` for another direct path. Each run creates a fresh directory, preserving older builds. Incomplete runs stay in a hidden staging directory with a `.building-` prefix.

- Use `-List` to preview names, `-Platform Windows` or `-Platform Linux` to select one OS, and `-Architecture x64` or `-Architecture arm64` to select one CPU.
- Windows builds require WiX 4, the MSVC C++ tools and Windows SDK for both targets, and Rust with the targets installed via `rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc`. Supply `-Wix` if the executable is outside PATH. Supply `-Cache` to change the Windows playback download cache. The build verifies the pinned NuGet package and DLL for each architecture and statically links the Rust application's C runtime.
- Linux builds use Docker Buildx with a Debian Bookworm x64 Rust builder and a GNU cross-compiler for ARM64. Use a glibc 2.36 or newer desktop with libgcc, graphics drivers and desktop integration tools. The build rejects binaries or bundled libraries that need newer glibc symbols. The dynamic loader and glibc come from the host.
- DEB and RPM installations get playback libraries from the distribution. Both portable Linux formats include libmpv, its codec libraries and a `notices` directory with Debian package versions and copyright files. Rebuild portable releases to deliver library updates. The build checks architecture, extracts each package, initializes the bundled playback client and runs the viewer self-test. ARM64 tests use QEMU. The x64 build also tests AppImage extract-and-run.
- On hosts with TLS inspection, pass `-LinuxCaFile` with a trusted public PEM certificate. Docker receives it as a build secret. The optional ignored `release.local.psd1` file accepts `LinuxCaFile` and `Arm64Toolchain` paths for local overrides. The latter is for an isolated Microsoft toolset and matching Rust standard library, as an alternative to installed ARM64 tools.
- Extract the whole portable archive into a writable folder. Keep `RocketViewer.portable` beside the executable. Settings, favorites, thumbnails and logs stay under the adjoining `data` folder. Installed builds use normal per-user storage.
- For AppImage, save the download in a writable folder, mark it executable and launch it. For example, run `chmod +x RocketViewer-0.1.0-linux-x64-portable.AppImage`, then `./RocketViewer-0.1.0-linux-x64-portable.AppImage`. Add `--appimage-extract-and-run` if FUSE is unavailable. The AppImage stores its profile in `data/RocketViewer` beside the download. AppImages in the same folder share this profile across upgrades.

Before public distribution, review third-party notices and arrange corresponding source for the bundled runtimes and libraries. The portable Linux package manifest lists exact Debian source package names and versions. The AppImage runtime is checked against pinned SHA-256 values. If upstream replaces the continuous release, verify both architecture downloads and update the source revision and hashes in `packaging/linux/runtime.sh` together. The WinGet manifest is a template and needs the actual release MSI hashes if submitted separately.

## Playback and packaging

The desktop viewer uses libmpv 2 for video and audio. Videos start automatically, muted on a fresh profile. Mute and volume are saved between sessions. Playback speed applies to the current video. The Library requests a silent poster frame at thumbnail size.

On Windows x64, run `./packaging/windows/build.ps1` with WiX 4 on PATH or pass `-Wix` with the WiX executable. The script verifies the pinned NuGet package and DLL hashes, builds the Rune release and embeds libmpv in the per-user MSI. Its download cache defaults to drive D and can be changed with `-Cache`. For a Windows source build, place the same `libmpv-2.dll` next to the executable. For a Linux source build, install the distribution package providing `libmpv.so.2`. Image viewing works without the playback library.

The player renders RGBA frames on a dedicated thread and keeps the newest frame. Its software renderer can be CPU intensive at high resolutions. The standalone CLI build without Rune retains the FFmpeg adapter. See [performance measurements](docs/PERFORMANCE.md).

When Cargo builds through a directory junction, Windows Installer may block the redirected path before setup starts. Open the direct MSI path printed by the build. Run `./packaging/windows/build.ps1 -ShowInstallerPath` to find an existing installer without rebuilding it.

## Protecting originals

Large JPEGs can show a scaled preview before the full decode finishes. If another program changes a clean file, RocketViewer reloads it. When edits are pending, save a copy to keep both versions. Save a Copy requires an unused destination. Multi-frame, multi-page and high-bit-depth sources require a copy because export writes a single 8-bit image. Overwriting ordinary images can discard metadata and recompress JPEGs.

## Windows setup

The per-user MSI offers English, German, French and Spanish. It installs the viewer and playback runtime under the current user's Programs directory and keeps the existing profile separate. A fresh install creates a Start menu group with **RocketViewer** and **Uninstall RocketViewer**. The desktop shortcut is optional. Reopen the same package to change shortcut choices, repair the installation or remove it. Removal preserves the library, settings and logs.

The MSI registers image and video formats for **Open with**. On a fresh install, **Finish** opens Windows Default Apps unless you clear the option. Select your preferred extensions there. This option starts unchecked on upgrades. Maintenance and unattended installs never open Settings. You can return to Default Apps from the installed viewer under **Settings → File Associations**.

The 0.1.0 development packages allow same-version replacement. Later releases require a version increase for a major upgrade. Windows packaging fetches the pinned WiX UI extension and checks its SHA-256 digest. The project includes the generated icons and wizard artwork. Run `./packaging/icons.ps1` on Windows only when regenerating them from the Q master.

## Linux and portable editions

On installed Linux builds, **Settings → File Associations** assigns supported image MIME types using `xdg-mime`. The desktop entry also advertises supported video types. Portable editions on either platform disable system registration. Install the MSI, DEB or RPM to enable it.

## Architecture

Nine focused workspace crates enforce an acyclic dependency graph (`rv-domain` → `rv-logging`, `rv-i18n`, `rv-codecs`, `rv-store`, `rv-platform`, `rv-render-wgpu` → `rv-app` → `rv-ui-rune`). Non-destructive edits (`EditStack`) compose identically across WGSL shaders, `SoftwareReferenceRenderer`, and CPU export (`bake_edits`). The `rv-ui-rune` crate contains the Rune integration, theme and custom icons. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for details.

## Platforms

- **Windows 11** supports per-user MSI installation, Default Apps registration, Explorer integration, Recycle Bin trash, wallpaper and lock-screen settings, dark mode and reduced motion.
- **Linux**: Native Rune desktop shell, XDG config/data directory resolution (`$XDG_CONFIG_HOME`, `$XDG_DATA_HOME`), `xdg-open`, FreeDesktop trash, and GNOME theme/wallpaper integration.

## Localization

Embedded Project Fluent (`.ftl`) bundles ship in `crates/rv-i18n/locales/` with full key/placeholder parity and live runtime switching across **English (`en-US`)**, **German (`de-DE`)**, **French (`fr-FR`)**, and **Spanish (`es-ES`)**, plus locale-aware file size, dimension, and zoom formatting and `--pseudo-l10n` testing mode.

## License

Licensed under the [MIT License](LICENSE-MIT).
