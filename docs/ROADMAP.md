# RocketViewer — Implementation Roadmap (Completed in v1.0.0 / V8)

## Global Definition of Done
- [x] `cargo fmt --all -- --check` clean
- [x] `cargo clippy --workspace --all-targets -- -D warnings` clean
- [x] `cargo test --workspace --all-targets` 100% green across all 9 crates
- [x] `rv-i18n` 4-locale FTL key & placeholder parity verified
- [x] `rocketviewer --self-test` 12-stage end-to-end suite exits `0`
- [x] `cargo check -p rv-ui-rune --features rune-ui` clean against pinned `#df5f7f73`

## Milestones 0–5 — Complete
- [x] Milestone 0: Workspace, Port traits, Logging, Localization, Rune isolation layer
- [x] Milestone 1: Codecs, SQLite WAL store, Platform adapters, Tiled wgpu viewport core, MVU engine, Rune window
- [x] Milestone 2: Interactive Crop presets, Resize aspect-lock calculator, Unsaved Guard, Animation playback, ICC color transforms, SVG & RAW preview decoders
- [x] Milestone 3: Fullscreen auto-hide chrome, EXIF & 256-bin Histogram inspector, Drag-and-drop, Clipboard copy/paste, Inline rename, Windows 11 WiX/Winget/Default Apps packaging
- [x] Milestone 4: Linux XDG/GNOME support, Standalone Library Mode + SQLite WAL v2 ThumbnailCache, 4-locale Fluent localization (`en-US`, `de-DE`, `fr-FR`, `es-ES`)
- [x] Milestone 5: `VideoDecoder` port, BT.709 NV12/YUV420p converters + `video_yuv.wgsl`, Video Transport controller & FFmpeg/Synthetic adapters
