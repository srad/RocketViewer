# Architecture

## Crates

Nine workspace crates form an acyclic dependency graph.

| Crate | Role |
|---|---|
| `rv-domain` | Entities, edit stack, zoom and navigation rules, and the port traits. Free of UI, OS, GPU, SQLite and codec dependencies |
| `rv-logging`, `rv-i18n` | Rolling log files and embedded Fluent translations |
| `rv-codecs` | Decoding, encoding, color normalization, resizing and safe file writes |
| `rv-store` | SQLite favorites, thumbnail cache and video positions, TOML settings |
| `rv-platform` | Folder navigation, file watching, Windows and Linux integration |
| `rv-render-wgpu` | Shaders, tile planning and the software reference renderer |
| `rv-app` | State, reducer and session controller |
| `rv-ui-rune` | Desktop program, command line, Rune interface and video playback |

Concrete subsystems sit behind ten port traits: `MediaDecoder`, `ImageEncoder`, `VideoDecoder`, `DirectoryNavigator`, `PlatformShell`, `FavoritesRepository`, `ThumbnailCache`, `PlaybackPositions`, `Localizer` and `ViewportRenderer`.

## Images

1. **Decode:** read the file without keeping it open, apply the EXIF orientation and convert Display P3, Adobe RGB or linear RGB to sRGB.
2. **Edit:** record rotate, flip, crop and resize steps in order. The shaders, the reference renderer and the export (`bake_edits`) use the same coordinate math.
3. **Histogram:** count exact 256-bin red, green, blue and Rec. 709 luma values.

The app state holds only the zoom that was asked for. The interface moves the picture there within 150 ms. Pictures over 4096 px also have a smaller overview. Where it isn't sharp enough, tiles replace it as soon as all tiles in the window are loaded.

## Video

The desktop program plays videos with libmpv 2. A dedicated thread renders RGBA frames in software and keeps only the newest one. Builds without the `rune-ui` feature decode frames with the FFmpeg command line.

- **Resume:** the playback thread reads the saved position before it loads a video and saves it once when playback stops. Positions within 5 seconds of the start or the end aren't kept.
- **GIF:** animations decode into memory. A GIF over 256 MB or 10,000 frames goes to the video player instead. It keeps its GIF format, repeats and always starts at the beginning.
- **Offline:** the player reads only real video containers and GIFs. Playlists and references to other files or network addresses are refused, whatever the file is called.

## One window

A start hands its command line to the window that is already open and exits. The installed app, each portable copy and development builds have their own window, told apart by their data folder. Starts with `--info`, `--theme`, `--locale`, `--log-level` or `--pseudo-l10n` stay separate. A file that arrives while a question is open, or while RocketViewer saves, opens afterwards.

## Default apps on Windows

Only Windows can change a default app. `rv-platform::defaults` reads the current default and opens the Windows dialog, and `offer.rs` in `rv-ui-rune` decides when to show the offer. Windows opens the chosen app with the file it was given, so RocketViewer passes a small sample from its data folder and exits at once when it is started with it.
