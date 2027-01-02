# RocketViewer desktop performance

## Release measurements

Windows x64, Ryzen 7 5700X3D, Rust 1.101.0, optimized release profile. The baseline was captured on the implementation starting point `017be28` with the measurement harness added. The final column groups use the same local 285,058-byte Alpine Dusk JPEG and machine. Each case measures 100 iterations after opening the file once. Times are in microseconds, lower is better.

| CPU operation | Before p50 | Before p95 | Before p99 | After p50 | After p95 | After p99 |
|---|---:|---:|---:|---:|---:|---:|
| Read and decode JPEG | 8,753 | 10,382 | 10,653 | 8,872 | 10,455 | 10,596 |
| Reopen cached image synchronously | 2,551 | 3,194 | 3,552 | 153 | 249 | 479 |
| Open and close inspector with histogram | 34,277 | 35,076 | 35,337 | 3,237 | 3,682 | 3,877 |
| Cached request through worker completion | — | — | — | 64 | 101 | 127 |
| Dispatch 1,000 alternating zoom steps | — | — | — | 92 | 93 | 111 |
| Refilter 10,000 synthetic Library entries | — | — | — | 839 | 1,029 | 1,708 |

The cached reopen and inspector cases improved substantially. Full JPEG decode was slightly slower in this sample. The demo file is too small to exercise the large-file preview threshold. The asynchronous case ends when the controller has loaded the image. Favorites and directory discovery can still be outstanding. The zoom case measures state updates only. Filtering excludes directory enumeration, SQLite and thumbnail processing.

Run the measurement from the repository root with the desktop closed and the same power settings for both revisions.

```sh
cargo run --offline --locked --release -p rv-ui-rune --example measure -- docs/demo/alpine-dusk.jpg
```

## Validation and limits

The Rune-enabled suite covers rapid navigation, clean reload, edit conflicts, copy-only exports, scaled JPEG dimensions, the 12-stage self-test and a headless scroll through 320 Library entries. The large-folder test uses placeholder paths and checks which thumbnails are requested. The native integration test uses a 20-second 320×240 MPEG-4 fixture with AAC audio and a null audio output. It verifies a colored poster, frame delivery, pause, seek, progress after a speed change, repeat and the end of a video. It also checks that playback starts at the saved position, that the position is saved on exit, and that the same file played as a GIF starts at the beginning.

```sh
cargo test --locked --workspace --all-targets --features rv-ui-rune/rune-ui
cargo clippy --locked --workspace --all-targets --features rv-ui-rune/rune-ui -- -D warnings
```

To repeat the opt-in playback test, set `RV_TEST_VIDEO` to an absolute path for the fixture. Provide libmpv 2 next to the test executable on Windows or via the system loader on Linux. FFmpeg is used here to create the fixture.

```sh
ffmpeg -nostdin -f lavfi -i testsrc2=size=320x240:rate=30 -f lavfi -i sine=frequency=440 -t 20 -c:v mpeg4 -c:a aac -n rv-av.mp4
cargo test --locked -p rv-ui-rune --features rune-ui native_playback -- --ignored
```

For desktop qualification, record process start to first visible preview and full image, key press to presented image while browsing in both directions, and frame intervals during zoom, pan and Library scrolling. Compare cold and warm runs with the same monitor, scaling, GPU, dataset and storage. Include a large rotated JPEG, transparent PNG, multi-page TIFF, animation and mixed folder. Capture peak working set and GPU memory as well as p50, p95 and p99 latency. Tile and cache limits are independent. Full source images are decoded in memory and software video rendering can be CPU intensive. No display latency, process-wide memory bound or real-time playback rate is established by the CPU measurements.
