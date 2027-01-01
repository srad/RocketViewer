# RocketViewer (`v0.1.0`) — Verification Guide

## Decoder fixes (`crates/rv-codecs/src/lib.rs`)

* **RAW (`.dng`/`.cr2`/`.nef`/`.arw`) routing:** Camera RAW files start with TIFF magic bytes (`II*\0`), so `StandardImageDecoder::can_decode` previously matched them via `image::guess_format` before `EmbeddedRawPreviewDecoder` could run. `CodecRegistry::with_defaults()` now registers specialized decoders (`EmbeddedRawPreviewDecoder`, `SimpleSvgDecoder`) first, and `StandardImageDecoder::can_decode` explicitly excludes `Raw`, `Svg`, and `Video` extensions.
* **Headerless TGA decoding:** TGA files lack leading magic bytes, so `ImageReader::with_guessed_format()` leaves `reader.format()` unset. `StandardImageDecoder::decode` now falls back to `reader.set_format(...)` using the extension-detected `ImageFormat` when header sniffing returns `None`.

## Automated Verification

Run from the workspace root.

```powershell
./scripts/test-all.ps1
```

On Linux use `./scripts/test-all.sh`. See [performance measurements](docs/PERFORMANCE.md) for the benchmark methodology, Rune test commands and optional native playback fixture.

## 0.1.0 verification record

- The Rune workspace run passed 40 tests and skipped the opt-in playback test. Formatting and strict Clippy passed.
- All 12 Windows and Linux packages passed checksum validation. Both Windows executables contained the ten icon sizes. The MSI language transforms loaded for German, French and Spanish alongside the English base.
- Windows x64 silent installation, repair and removal succeeded. German shortcut targets and all 35 registered extensions were verified. Profile hashes and Windows file choices stayed unchanged.
- Linux x64 and emulated ARM64 passed the headless self-test and initialized bundled libmpv. Both portable formats read the MP4 fixture and wrote logs beside the portable app.

Interactive installation, upgrade and rollback, native ARM64 behavior, desktop responsiveness and real audio/video synchronization still require live testing.
