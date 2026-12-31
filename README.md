<div align="center">

# RocketViewer

**Blazing-fast, GPU-accelerated, offline-first image & video viewer with non-destructive editing in Rust.**

[![Version](https://img.shields.io/badge/Release-v1.0.0-brightgreen?style=flat-square)](docs/ROADMAP.md)
[![Rust](https://img.shields.io/badge/Rust-1.82%2B-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows%2011%20%7C%20Linux-0078D4?style=flat-square&logo=windows11)](#platforms)
[![UI](https://img.shields.io/badge/UI-Rune%20%2B%20wgpu-7B61FF?style=flat-square)](#architecture)
[![i18n](https://img.shields.io/badge/i18n-en--US%20%7C%20de--DE%20%7C%20fr--FR%20%7C%20es--ES-2EA043?style=flat-square)](#localization)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue?style=flat-square)](LICENSE-MIT)

</div>

---

## Overview

**RocketViewer** is a fast, offline-first media viewer and non-destructive editor built in Rust on a strict **Hexagonal (Ports & Adapters) + MVU + Non-Destructive Edit Stack** architecture. All roadmap milestones (Milestones 0–5) are implemented behind replaceable Rust traits across 9 focused crates.

## Quick Start

```powershell
# Windows 11 (PowerShell)
./scripts/test-all.ps1
cargo run -p rv-ui-rune --features rune-ui -- "C:\Path\To\Photo.jpg"
```

```bash
# Linux
./scripts/test-all.sh
cargo run -p rv-ui-rune --features rune-ui -- /path/to/photo.jpg
```

## Architecture

Nine focused workspace crates enforce an acyclic dependency graph (`rv-domain` → `rv-logging`, `rv-i18n`, `rv-codecs`, `rv-store`, `rv-platform`, `rv-render-wgpu` → `rv-app` → `rv-ui-rune`). Non-destructive edits (`EditStack`) compose identically across WGSL shaders, `SoftwareReferenceRenderer`, and CPU export (`bake_edits`), while all pinned `rune` UI calls stay isolated inside `rv-ui-rune/src/rune_compat.rs`. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for details.

## Platforms

- **Windows 11**: Native Rune GPU desktop shell, WiX v4 MSI installer (`packaging/windows/RocketViewer.wxs`), Default Apps HKCU file association registration (`packaging/windows/register-associations.ps1`), Explorer reveal, Recycle Bin trash, wallpaper/lock-screen integration, and dark-mode/reduced-motion detection.
- **Linux**: Native Rune desktop shell, XDG config/data directory resolution (`$XDG_CONFIG_HOME`, `$XDG_DATA_HOME`), `xdg-open`, FreeDesktop trash, and GNOME theme/wallpaper integration.

## Localization

Embedded Project Fluent (`.ftl`) bundles ship in `crates/rv-i18n/locales/` with full key/placeholder parity and live runtime switching across **English (`en-US`)**, **German (`de-DE`)**, **French (`fr-FR`)**, and **Spanish (`es-ES`)**, plus locale-aware file size, dimension, and zoom formatting and `--pseudo-l10n` testing mode.

## License

Licensed under the [MIT License](LICENSE-MIT).
