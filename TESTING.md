# RocketViewer V8 (`v1.0.0`) — Verification Guide

## Fixes in V8 (`crates/rv-codecs/src/lib.rs`)

* **RAW (`.dng`/`.cr2`/`.nef`/`.arw`) routing:** Camera RAW files start with TIFF magic bytes (`II*\0`), so `StandardImageDecoder::can_decode` previously matched them via `image::guess_format` before `EmbeddedRawPreviewDecoder` could run. `CodecRegistry::with_defaults()` now registers specialized decoders (`EmbeddedRawPreviewDecoder`, `SimpleSvgDecoder`) first, and `StandardImageDecoder::can_decode` explicitly excludes `Raw`, `Svg`, and `Video` extensions.
* **Headerless TGA decoding:** TGA files lack leading magic bytes, so `ImageReader::with_guessed_format()` leaves `reader.format()` unset. `StandardImageDecoder::decode` now falls back to `reader.set_format(...)` using the extension-detected `ImageFormat` when header sniffing returns `None`.

## Automated Verification

```powershell
cd RocketViewerV8
./scripts/test-all.ps1
```
