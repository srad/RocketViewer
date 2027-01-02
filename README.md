<div align="center">

# RocketViewer

**A fast, offline image and video viewer with non-destructive editing, written in Rust.**

[![Version](https://img.shields.io/badge/Version-0.1.0-brightgreen?style=flat-square)](#install)
[![Rust](https://img.shields.io/badge/Rust-1.99%2B-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows%2011%20%7C%20Linux-0078D4?style=flat-square&logo=windows11)](#install)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue?style=flat-square)](LICENSE-MIT)

</div>

[![RocketViewer showing Alpine Dusk with editing tools on the left and the Media Inspector histogram and file details on the right](docs/screenshots/studio-viewer.png)](docs/screenshots/studio-viewer.png)

## Features

- Browse a folder in the Viewer or as thumbnails in the Library, and mark favorites.
- Rotate, flip, crop and resize images without touching the original until you save.
- Check the histogram and file details in the Media Inspector.
- Play videos with sound, speed control, frame stepping and repeat. They continue where you stopped.
- Use it in English, German, French or Spanish, in a light or dark theme.

| Type | Formats |
|---|---|
| Images | PNG, APNG, JPEG, WebP, GIF, BMP, TIFF, TGA, QOI, ICO, CUR, HDR, PNM, SVG |
| Camera RAW (embedded preview) | DNG, CR2, CR3, NEF, ARW, RAF, ORF, RW2 |
| Videos | MP4, MKV, WebM, MOV, AVI |

## Install

Packages are available for x64 and ARM64.

| Platform | Installer | Portable |
|---|---|---|
| Windows 11 | MSI | ZIP |
| Linux (glibc 2.36+) | DEB, RPM | AppImage, tar.gz |

**Windows:** the MSI installs for the current user. Open it again to change shortcuts, repair or remove the installation. Your library and settings are kept.

**Portable:** extract the archive into a writable folder and keep `RocketViewer.portable` beside the program. Settings and favorites stay in the `data` folder next to it. Make the AppImage executable before starting it, and add `--appimage-extract-and-run` if FUSE is unavailable.

### Make it your default viewer

On Windows, open a photo or video in RocketViewer. If its format belongs to another app, choose **Set as default…**, then RocketViewer and **Always**. Windows may also ask by itself the next time you open a file. **No thanks** turns these offers off for all formats.

You can change formats at any time under **Settings → File Associations**. On Linux, this assigns all supported image formats at once. Portable editions don't register file types.

## Good to know

- Saving over a JPEG recompresses it and can discard metadata. Use **Save a Copy** to keep the original.
- Animations, multi-page files and images with more than 8 bits per channel can only be saved as a copy.
- If another program changes the open file, RocketViewer reloads it unless you have unsaved edits.
- Files open in the window you already have. For a new window each time, turn off **Open files in the existing window** under **Settings → Behavior & Export**.

## Build from source

```sh
cargo run --release -p rv-ui-rune --features rune-ui -- docs/demo/alpine-dusk.jpg
```

Video playback needs libmpv 2: `libmpv-2.dll` beside the executable on Windows, or your distribution's `libmpv.so.2` package on Linux. Images work without it, but videos fail with "Could not decode media". For `cargo run`, put the DLL into `target/release`, or into `target/debug` without `--release`. `cargo clean` removes it again.

Run all checks with `./scripts/test-all.ps1` on Windows or `./scripts/test-all.sh` on Linux.

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Building release packages](docs/PACKAGING.md)
- [Testing](TESTING.md)
- [Performance](docs/PERFORMANCE.md)

## License

[MIT](LICENSE-MIT)
