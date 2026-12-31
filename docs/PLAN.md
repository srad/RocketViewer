# RocketViewer — Software Architecture & Feature Plan (`v1.0.0`)

## 1. Vision & Scope
**RocketViewer** is a fast, GPU-accelerated, offline-first media viewer and non-destructive editor written in Rust for **Windows 11** and **Linux**, built on **Rune** (`anomalyco/rune`, pinned `#df5f7f73`) and `wgpu`.

## 2. Architecture
Hexagonal (Ports & Adapters) + Unidirectional MVU (`AppCommand` -> pure `reduce` -> `AppEffect`) + Non-Destructive `EditStack` across 9 single-responsibility crates (`rv-domain`, `rv-logging`, `rv-i18n`, `rv-codecs`, `rv-store`, `rv-platform`, `rv-render-wgpu`, `rv-app`, `rv-ui-rune`).

## 3. Complete Feature Matrix (Delivered in v1.0.0)
* **Formats:** PNG, JPEG, WebP, GIF (static + animated), BMP, TIFF, TGA, QOI, ICO, HDR, PNM, SVG (lightweight rasterizer), RAW embedded JPEG preview, plus MP4/MKV/WebM via `VideoDecoder` port.
* **Editing:** Rotate Left/Right, Flip H/V, Crop with aspect presets, Resize with aspect lock (px/%), Undo/Redo, Reset, Unsaved Changes Guard (`Overwrite Original`, `Save a Copy`, `Discard`, `Cancel`), atomic disk writes, read-only & non-encodable guards.
* **Color & Analysis:** EXIF auto-orientation (`1..=8`), EXIF camera details, ICC profile color space conversion (`DisplayP3`, `AdobeRGB`, `LinearRGB` → `sRGB`), 256-bin RGB + Luma histogram.
* **Navigation & UX:** Natural Windows sorting, zero-lock file reads, live directory watcher, `rayon` prefetch ring buffer with generation cancellation & byte-budgeted LRU cache, cursor-centered zoom, >200% nearest-neighbor toggle, transparency backdrops, fullscreen auto-hide chrome, drag-and-drop, clipboard image copy/paste, copy path, inline rename.
* **OS Integration:** Open With, Reveal in File Manager, Recycle Bin Trash, Set Wallpaper/Lock Screen (auto-transcoding non-native/edited formats), Windows 11/Linux dark mode & reduced-motion detection, Windows 11 Default Apps + WiX MSI + Winget manifests.
* **Localization & Logging:** Embedded Fluent `.ftl` (`en-US`, `de-DE`, `fr-FR`, `es-ES`) + pseudo-localization; non-blocking daily rolling `tracing` logs with 7-day retention and runtime reload.
