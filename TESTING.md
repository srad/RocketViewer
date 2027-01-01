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
3. **Offers:** an ignored offer must return in a new window. **No thanks** must end offers for every format. No offer may appear for pasted images, in the Library, in fullscreen or in portable builds.
4. **Interface:** check keyboard navigation, screen reader labels, scaling and both themes. The button under **Settings → File Associations** must open RocketViewer's page in Windows Settings.

## Status of 0.1.0

- All automated checks pass, and all 12 packages were built and verified.
- Silent installation, repair, removal and replacement passed on Windows x64. Settings and default apps stayed unchanged.
- On a Windows 11 22H2 desktop, **Set as default…** worked for .jpeg and .mkv, and a dismissed dialog kept the offer. For .mp4, Windows discarded an invalid earlier choice and then used RocketViewer.
- An earlier 0.1.0 build passed the self-test on Linux x64 and emulated ARM64. Its portable formats read an MP4 file.
- **Still open:** **No thanks** and the Settings button on a live desktop, interactive upgrade and rollback, newer Windows 11 versions, native ARM64, desktop responsiveness and audio/video synchronization.
