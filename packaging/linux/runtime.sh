#!/usr/bin/env bash
set -euo pipefail

# The upstream continuous tag moves. Only accept the reviewed runtime bytes.
commit=fedfad51acc2860b2916a1eef32ba4a500ff31ef
case "$RV_ARCH" in
    x64) cpu=x86_64; sha=617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46 ;;
    arm64) cpu=aarch64; sha=9a72a744d221576c9347ec074243acc5c3c7568896b12714e0e82e9f0bf47900 ;;
    *) exit 2 ;;
esac
if [[ -f /run/secrets/extra_ca ]]; then
    cat /etc/ssl/certs/ca-certificates.crt /run/secrets/extra_ca > /tmp/ca-bundle
    export CURL_CA_BUNDLE=/tmp/ca-bundle
    trap 'rm -f /tmp/ca-bundle' EXIT
fi
mkdir /appimage
cd /appimage
curl -fsSL --retry 3 "https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-$cpu" -o runtime
echo "$sha  runtime" | sha256sum -c -
curl -fsSL --retry 3 "https://raw.githubusercontent.com/AppImage/type2-runtime/$commit/LICENSE" -o LICENSE-AppImage
echo "aa154fc9070614bbe7921f89db11efd1dba7a1f3a41685958110e2230f9c0ca1  LICENSE-AppImage" | sha256sum -c -
echo "https://github.com/AppImage/type2-runtime/tree/$commit" > SOURCE-AppImage
