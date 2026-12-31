# RocketViewer — Technical Architecture Reference (`v1.0.0`)

## 1. Hexagonal Dependency Graph (Strict Acyclic DAG)
`rv-domain` has zero UI, OS, GPU, SQLite, or codec dependencies. All concrete subsystems sit behind Port traits (`MediaDecoder`, `ImageEncoder`, `VideoDecoder`, `DirectoryNavigator`, `PlatformShell`, `FavoritesRepository`, `ThumbnailCache`, `Localizer`, `ViewportRenderer`).

## 2. Canonical Edit, Color & Histogram Pipeline
1. **Decode:** Bytes read with zero lingering OS handles → EXIF parsed & orientation normalized (`1..=8`) → ICC color profile applied (`DisplayP3`/`AdobeRGB`/`LinearRGB` → `sRGB`).
2. **Non-Destructive Edit Stack:** Forward-ordered `RotateCw`, `RotateCcw`, `FlipHorizontal`, `FlipVertical`, `Crop(NormalizedRect)` (with aspect-ratio presets), and `Resize` (with aspect-lock calculator). Both `rv-render-wgpu` and `rv-codecs::bake_edits` execute identical coordinate math.
3. **Histogram:** `compute_histogram_rgba` computes exact 256-bin R, G, B, and Rec.709 Luma counts (matching `shaders/histogram_compute.wgsl`).
