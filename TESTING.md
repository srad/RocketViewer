# Testing

## Automated checks

```powershell
./scripts/test-all.ps1    # Windows
./scripts/test-all.sh     # Linux
```

This runs formatting, Clippy, all tests and the 12-stage self-test. `release.ps1` also checks the contents of every package. See [performance](docs/PERFORMANCE.md) for benchmarks and the optional playback test.

## Manual Windows checks

Use disposable Windows 11 profiles on x64 and ARM64.

1. **Setup:** install in each language and check the finish page, launch option and shortcuts. Check repair, removal, cancellation, rollback, silent setup and replacement. Upgrades must leave the launch option unchecked, and Setup must never open Windows Settings.
2. **Default app:** open a photo and a video whose formats belong to other apps. Choose **Set as default…** and dismiss the Windows dialog. The offer must stay. Repeat and choose RocketViewer, then **Always**. The offer must disappear without a second window, and a double-click in File Explorer must open RocketViewer.
3. **Offers:** an ignored offer must return after a restart. **No thanks** must end offers for every format. No offer may appear for pasted images, in the Library, in fullscreen or in portable builds.
4. **Interface:** check keyboard navigation, screen reader labels, scaling and both themes. The button under **Settings → File Associations** must open RocketViewer's page in Windows Settings.
5. **One window:** install the build you are testing, because a double-click opens the installed version and development builds keep their own window. Double-click a second file in File Explorer while RocketViewer is open, also minimized. It must open in the same window and come to the front. With **Open files in the existing window** off, each file must get its own window.
6. **Videos:** a small video must fill the window, and the whole screen in fullscreen. Close a video midway and open it again. It must continue there. With **Repeat** on, it must start over at the end.
7. **GIFs:** a normal GIF and one over 256 MB (more than 72 frames at 1280×720) must play and repeat.
8. **Zoom:** zoom with the wheel, `+`, `-`, `0`, `1` and a double-click, on a small picture and on one over 4096 px. The picture must glide without jumps or empty edges, and at once with **Animate zoom** off. A small picture must not be enlarged at Fit.
9. **Log:** the log folder must contain `rocketviewer.<date>.log`.

## Status of 0.1.0

- All automated checks pass, and all 12 packages were built and verified.
- Silent installation, repair, removal and replacement passed on Windows x64. Settings and default apps stayed unchanged.
- On a Windows 11 22H2 desktop, **Set as default…** worked for .jpeg and .mkv, and a dismissed dialog kept the offer. For .mp4, Windows discarded an invalid earlier choice and then used RocketViewer.
- An earlier 0.1.0 build passed the self-test on Linux x64 and emulated ARM64. Its portable formats read an MP4 file.
- The features behind checks 5 to 9 came after these packages. They pass the automated checks, and the playback test with libmpv passes on Windows x64. Check 9 passed on a Windows 11 desktop.
- **Still open:** checks 5 to 8, **No thanks** and the Settings button on a live desktop, interactive upgrade and rollback, newer Windows 11 versions, native ARM64, desktop responsiveness and audio/video synchronization.
