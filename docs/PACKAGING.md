# Building release packages

Run this at the repository root in PowerShell 7.2 or newer, on a Windows x64 host with Docker Desktop in Linux container mode.

```powershell
pwsh -File .\release.ps1
```

The script builds and checks twelve packages and writes `SHA256SUMS`. It never uploads, signs or installs anything.

| Platform | Architectures | Installers | Portable |
|---|---|---|---|
| Windows | x64, arm64 | MSI with libmpv | ZIP with libmpv |
| Linux | x64, arm64 | DEB, RPM with system libmpv | tar.gz and AppImage with bundled libmpv |

Output goes to `D:\RocketViewer\Releases` when drive D is available, otherwise to `dist`. Each run creates a new folder and keeps older builds. Incomplete runs stay in a folder with a `.building-` prefix.

## Options

| Option | Purpose |
|---|---|
| `-List` | Show the package names without building |
| `-Platform`, `-Architecture` | Build only `Windows` or `Linux`, `x64` or `arm64` |
| `-OutputDirectory` | Use another output folder |
| `-Cache` | Move the Windows playback download cache |
| `-Wix` | Path to WiX if it isn't on PATH |
| `-Arm64Toolchain` | Isolated Microsoft toolset and Rust standard library for ARM64 |
| `-LinuxCaFile` | Trusted PEM certificate for networks with TLS inspection |

`LinuxCaFile` and `Arm64Toolchain` can also be set in the ignored file `release.local.psd1`.

## Windows

- Requires WiX 4, the MSVC C++ tools and Windows SDK for both targets, and `rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc`.
- To build only the x64 MSI, run `./packaging/windows/build.ps1`.
- Downloads of libmpv and the WiX UI extension are pinned and verified by hash.
- Windows Installer can refuse an MSI whose path contains a directory junction. Open the direct path that the build prints, or show it again with `./packaging/windows/build.ps1 -ShowInstallerPath`.
- Packages of version 0.1.0 can replace each other. Later releases need a higher version to upgrade.
- Run `./packaging/icons.ps1` only to regenerate the icons and setup artwork from `RocketViewer-Q.png`.

## Linux

- Builds run in Docker on Debian Bookworm, with a cross-compiler for ARM64. They fail if a binary needs glibc newer than 2.36.
- DEB and RPM use the distribution's libmpv. The portable formats bundle it with its codec libraries, so they must be rebuilt to deliver library updates.
- Each package is extracted, its playback library is initialized and the self-test runs. ARM64 uses QEMU.
- The AppImage runtime is pinned in `packaging/linux/runtime.sh`. Update the source revision and both hashes together.

## Before publishing

- Review third-party notices and provide the corresponding source for bundled libraries. Portable Linux packages list the exact Debian source packages in `notices`.
- `packaging/winget/srad.RocketViewer.yaml` is a template. Fill in the hashes of the released MSIs.
