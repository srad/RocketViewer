# Architecture

## Crates

Nine workspace crates form an acyclic dependency graph.

| Crate | Role |
|---|---|
| `rv-domain` | Entities, edit stack, zoom and navigation rules, and the port traits. Free of UI, OS, GPU, SQLite and codec dependencies |
| `rv-logging`, `rv-i18n` | Rolling log files and embedded Fluent translations |
| `rv-codecs` | Decoding, encoding, color normalization, resizing and safe file writes |
| `rv-store` | SQLite favorites and thumbnail cache, TOML settings |
| `rv-platform` | Folder navigation, file watching, Windows and Linux integration |
| `rv-render-wgpu` | Shaders, tile planning and the software reference renderer |
| `rv-app` | State, reducer and session controller |
| `rv-ui-rune` | Desktop program, command line, Rune interface and video playback |

Concrete subsystems sit behind nine port traits: `MediaDecoder`, `ImageEncoder`, `VideoDecoder`, `DirectoryNavigator`, `PlatformShell`, `FavoritesRepository`, `ThumbnailCache`, `Localizer` and `ViewportRenderer`.

## Images

1. **Decode:** read the file without keeping it open, apply the EXIF orientation and convert Display P3, Adobe RGB or linear RGB to sRGB.
2. **Edit:** record rotate, flip, crop and resize steps in order. The shaders, the reference renderer and the export (`bake_edits`) use the same coordinate math.
3. **Histogram:** count exact 256-bin red, green, blue and Rec. 709 luma values.

## Video

The desktop program plays videos with libmpv 2. A dedicated thread renders RGBA frames in software and keeps only the newest one. Builds without the `rune-ui` feature decode frames with the FFmpeg command line.

## Default apps on Windows

Only Windows can change a default app. `rv-platform::defaults` reads the current default and opens the Windows dialog, and `offer.rs` in `rv-ui-rune` decides when to show the offer. Windows opens the chosen app with the file it was given, so RocketViewer passes a small sample from its data folder and exits at once when it is started with it.
