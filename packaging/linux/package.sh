#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
case "$RV_ARCH" in
    x64) deb=amd64; rpm_arch=x86_64; machine='Advanced Micro Devices X86-64' ;;
    arm64) deb=arm64; rpm_arch=aarch64; machine=AArch64 ;;
    *) exit 2 ;;
esac
[[ "$RV_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
name="RocketViewer-$RV_VERSION-linux-$RV_ARCH"
exe=/usr/local/bin/rocketviewer
readelf -h "$exe" | grep -F 'Machine:' | grep -F "$machine"
readelf -d "$exe" | grep NEEDED
glibc=$(readelf -V "$exe" | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -1 | cut -d_ -f2)
[[ "$glibc" =~ ^[0-9]+\.[0-9]+(\.[0-9]+)?$ ]]
dpkg --compare-versions "$glibc" le 2.36
echo "RocketViewer $RV_ARCH requires glibc $glibc"
desktop-file-validate packaging/linux/rocketviewer.desktop
portable=/tmp/portable/RocketViewer
icons=crates/rv-ui-rune/assets
install -m644 "$icons/rocketviewer-512.png" "$portable/rocketviewer.png"
mkdir -p /artifacts
install -m755 "$exe" "$portable/"
install -m644 LICENSE-MIT packaging/RocketViewer.portable "$portable/"
# DT_RPATH applies to dlopen and its indirect dependencies. Do not export
# LD_LIBRARY_PATH to external desktop helpers or patch the system packages.
patchelf --force-rpath --set-rpath '$ORIGIN/lib' "$portable/rocketviewer"
test "$(patchelf --print-rpath "$portable/rocketviewer")" = '$ORIGIN/lib'
cc=gcc
runner=()
if [[ "$RV_ARCH" == arm64 ]]; then
    cc=aarch64-linux-gnu-gcc
    # Use the matching loader and libc from Debian multiarch. The cross
    # compiler sysroot can contain a different revision of the loader.
    runner=(qemu-aarch64)
fi
"$cc" packaging/linux/probe.c -ldl -Wl,--disable-new-dtags,-rpath,'$ORIGIN/lib' -o "$portable/probe"
timeout 60 "${runner[@]}" "$portable/probe"
rm "$portable/probe"
timeout 120 "${runner[@]}" "$portable/rocketviewer" --self-test
tar --sort=name --owner=0 --group=0 --numeric-owner -czf "/artifacts/$name-portable.tar.gz" -C /tmp/portable RocketViewer

app=/tmp/AppDir
image="/artifacts/$name-portable.AppImage"
mkdir "$app"
cp -a "$portable"/{rocketviewer,lib,notices,LICENSE-MIT} "$app/"
cp /tmp/appimage/{LICENSE,SOURCE}-AppImage "$app/notices/"
install -m755 packaging/linux/AppRun "$app/"
cp "$portable/rocketviewer.png" "$app/"
touch "$app/RocketViewer.AppImage"
ln -s rocketviewer.png "$app/.DirIcon"
# TryExec would hide the launcher if there is no system installation.
grep -v '^TryExec=' packaging/linux/rocketviewer.desktop > "$app/rocketviewer.desktop"
desktop-file-validate "$app/rocketviewer.desktop"
runtime=/tmp/appimage/runtime
readelf -h "$runtime" | grep -F 'Machine:' | grep -F "$machine"
mksquashfs "$app" /tmp/app.squashfs -noappend -root-owned -comp zstd -no-progress -processors 4
cat "$runtime" /tmp/app.squashfs > "$image"
chmod 755 "$image"
offset=$(stat -c %s "$runtime")
unsquashfs -no-progress -offset "$offset" -dest /tmp/extracted "$image"
diff -qr "$app" /tmp/extracted
test -x /tmp/extracted/AppRun
if [[ "$RV_ARCH" == x64 ]]; then
    timeout 120 "$image" --appimage-extract-and-run --self-test
fi

root=/tmp/package
install -Dm755 "$exe" "$root/usr/bin/rocketviewer"
install -Dm644 LICENSE-MIT "$root/usr/share/licenses/rocketviewer/LICENSE-MIT"
install -Dm644 packaging/linux/rocketviewer.desktop "$root/usr/share/applications/rocketviewer.desktop"
for size in 16 20 24 32 40 48 64 96 128 256 512 1024; do
    install -Dm644 "$icons/rocketviewer-$size.png" "$root/usr/share/icons/hicolor/${size}x$size/apps/rocketviewer.png"
done

mkdir -p "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<EOF
Package: rocketviewer
Version: $RV_VERSION
Architecture: $deb
Maintainer: RocketViewer maintainers <srad@users.noreply.github.com>
Section: graphics
Priority: optional
Depends: libc6 (>= $glibc), libgcc-s1, libmpv2, libwayland-client0, libxkbcommon0, libx11-6, libxcb1, libfontconfig1, libvulkan1, xdg-utils
Description: RocketViewer desktop image and video viewer
 Offline photo browser and non-destructive image editor.
EOF
dpkg-deb --root-owner-group -Zxz -z4 --build "$root" "/artifacts/$name.deb"
test "$(dpkg-deb -f "/artifacts/$name.deb" Architecture)" = "$deb"
test "$(dpkg-deb -f "/artifacts/$name.deb" Version)" = "$RV_VERSION"
test "$(dpkg-deb -f "/artifacts/$name.deb" Package)" = rocketviewer

cat > /tmp/rocketviewer.spec <<EOF
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none
Name: rocketviewer
Version: $RV_VERSION
Release: 1
Summary: RocketViewer desktop image and video viewer
License: MIT
URL: https://github.com/srad/RocketViewer
Requires: libmpv.so.2()(64bit), libxkbcommon, libX11, libxcb, fontconfig, vulkan-loader, xdg-utils
%description
Offline photo browser and non-destructive image editor.
%install
mkdir -p %{buildroot}
cp -a $root/usr %{buildroot}/
%files
/usr/bin/rocketviewer
/usr/share/applications/rocketviewer.desktop
/usr/share/icons/hicolor/*/apps/rocketviewer.png
%license /usr/share/licenses/rocketviewer/LICENSE-MIT
EOF
rpmbuild -bb --target "$rpm_arch" --define '_topdir /tmp/rpmbuild' /tmp/rocketviewer.spec
cp /tmp/rpmbuild/RPMS/"$rpm_arch"/rocketviewer-*.rpm "/artifacts/$name.rpm"
test "$(rpm -qp --qf '%{NAME}-%{VERSION}-%{ARCH}' "/artifacts/$name.rpm")" = "rocketviewer-$RV_VERSION-$rpm_arch"
rpm -K "/artifacts/$name.rpm"
tar -tzf "/artifacts/$name-portable.tar.gz" | grep -Fx RocketViewer/RocketViewer.portable
mkdir -p /tmp/check/{portable,rpm}
tar -xzf "/artifacts/$name-portable.tar.gz" -C /tmp/check/portable
dpkg-deb -x "/artifacts/$name.deb" /tmp/check/deb
rpm2archive - < "/artifacts/$name.rpm" | tar -xzf - -C /tmp/check/rpm
diff -qr "$portable" /tmp/check/portable/RocketViewer
test -x /tmp/check/portable/RocketViewer/rocketviewer
for binary in /tmp/check/{deb,rpm}/usr/bin/rocketviewer; do
    test -x "$binary"
    cmp "$exe" "$binary"
    cmp "$icons/rocketviewer-512.png" "$(dirname "$binary")/../share/icons/hicolor/512x512/apps/rocketviewer.png"
done
