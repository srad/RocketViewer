"""Collect the target libmpv dependency tree without executing target code."""
import os
from pathlib import Path
import re
import shutil
import subprocess

arch, triple = {"x64": ("amd64", "x86_64-linux-gnu"),
                "arm64": ("arm64", "aarch64-linux-gnu")}[os.environ["RV_ARCH"]]
lib = Path("/bundle/lib")
notices = Path("/bundle/notices")
lib.mkdir(parents=True)
notices.mkdir()
shutil.copytree("/usr/share/common-licenses", notices / "common-licenses")

# Use dpkg's target-specific file lists, including private PulseAudio and BLAS
# subdirectories. Resolve Debian alternatives and merged-/usr symlinks.
owners = {}
for listing in Path("/var/lib/dpkg/info").glob(f"*:{arch}.list"):
    for entry in listing.read_text().splitlines():
        if ".so" in entry and f"/{triple}/" in entry:
            owners[Path(entry).resolve()] = listing.name.split(":")[0]

dirs = [Path(base) / triple / sub for base in ("/usr/lib", "/lib")
        for sub in ("", "pulseaudio", "blas", "lapack")]
pending = ["libmpv.so.2"]
seen = set()
packages = {}
while pending:
    name = pending.pop()
    if name in seen:
        continue
    seen.add(name)
    src = next((d / name for d in dirs if (d / name).is_file()), None)
    if not src:
        raise RuntimeError(f"Unresolved {arch} playback library: {name}")
    package = owners[src.resolve()]
    # Keep the loader and libc together on the host. The Rust executable
    # already requires the host's GCC unwinder.
    if package in ("libc6", "libgcc-s1"):
        continue
    packages.setdefault(package, []).append(name)
    shutil.copyfile(src, lib / name)
    elf = subprocess.check_output(["readelf", "-dV", src], text=True)
    # A library's own RUNPATH takes precedence over inherited search paths.
    # PulseAudio in particular points at a private system subdirectory.
    if "(RUNPATH)" in elf or "(RPATH)" in elf:
        subprocess.run(["patchelf", "--set-rpath", "$ORIGIN", lib / name], check=True)
    pending.extend(re.findall(r"\(NEEDED\).*?\[(.*?)\]", elf))
    for version in re.findall(r"GLIBC_(\d+)\.(\d+)", elf):
        if tuple(map(int, version)) > (2, 36):
            raise RuntimeError(f"{name} requires newer glibc: {version}")

with (notices / "packages.tsv").open("w") as manifest:
    print("Package", "Version", "Source", "Source version", "Libraries", sep="\t", file=manifest)
    for package, files in sorted(packages.items()):
        metadata = subprocess.check_output([
            "dpkg-query", "-W", "-f=${Version}\t${source:Package}\t${source:Version}",
            f"{package}:{arch}"], text=True)
        print(package, metadata, ", ".join(sorted(files)), sep="\t", file=manifest)
        shutil.copyfile(Path("/usr/share/doc") / package / "copyright", notices / f"{package}.copyright")
print(f"Bundled {len(list(lib.iterdir()))} libraries from {len(packages)} {arch} packages")
