FROM rust:1.99.1-bookworm AS tools
WORKDIR /src
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    rpm desktop-file-utils gcc-aarch64-linux-gnu libc6-dev-arm64-cross \
    python3 squashfs-tools patchelf qemu-user \
    libxkbcommon-dev libwayland-dev && rm -rf /var/lib/apt/lists/*

FROM tools AS builder
ARG RV_ARCH
# Keep private trust configuration confined to the build step.
RUN --mount=type=secret,id=extra_ca \
    if [ "$RV_ARCH" = arm64 ]; then \
        set -eu; \
        if [ -f /run/secrets/extra_ca ]; then \
            cp /etc/ssl/certs/ca-certificates.crt /tmp/original-ca; \
            cat /run/secrets/extra_ca >> /etc/ssl/certs/ca-certificates.crt; \
        fi; \
        rustup target add aarch64-unknown-linux-gnu; \
        dpkg --add-architecture arm64; \
        apt-get update; \
        DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends libwayland-dev:arm64 libxkbcommon-dev:arm64; \
        rm -rf /var/lib/apt/lists/*; \
        if [ -f /tmp/original-ca ]; then mv /tmp/original-ca /etc/ssl/certs/ca-certificates.crt; fi; \
    fi
COPY Cargo.toml Cargo.lock LICENSE-MIT ./
COPY crates/ crates/
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
    CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc \
    AR_aarch64_unknown_linux_gnu=aarch64-linux-gnu-ar \
    PKG_CONFIG_ALLOW_CROSS_aarch64_unknown_linux_gnu=1 \
    PKG_CONFIG_LIBDIR_aarch64_unknown_linux_gnu=/usr/lib/aarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig \
    CARGO_NET_GIT_FETCH_WITH_CLI=true
RUN --mount=type=secret,id=extra_ca \
    --mount=type=cache,id=rv-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=rv-git,target=/usr/local/cargo/git \
    --mount=type=cache,id=rv-bookworm-target,target=/src/target,sharing=locked \
    set -eu; \
    if [ -f /run/secrets/extra_ca ]; then \
        cat /etc/ssl/certs/ca-certificates.crt /run/secrets/extra_ca > /tmp/ca-bundle; \
        export CARGO_HTTP_CAINFO=/tmp/ca-bundle GIT_SSL_CAINFO=/tmp/ca-bundle; \
    fi; \
    case "$RV_ARCH" in x64) cpu=x86_64;; arm64) cpu=aarch64;; *) exit 2;; esac; \
    triple="$cpu-unknown-linux-gnu"; \
    cargo build --locked --release --target "$triple" -p rv-ui-rune --bin rocketviewer --features rune-ui; \
    install -m755 "target/$triple/release/rocketviewer" /usr/local/bin/rocketviewer; \
    rm -f /tmp/ca-bundle

FROM tools AS playback
ARG RV_ARCH
RUN set -eu; \
    case "$RV_ARCH" in x64) arch=amd64;; arm64) arch=arm64; dpkg --add-architecture arm64;; *) exit 2;; esac; \
    apt-get update; \
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends "libmpv2:$arch"; \
    rm -rf /var/lib/apt/lists/*
COPY packaging/linux/bundle.py /src/
RUN python3 bundle.py

FROM tools AS appimage
ARG RV_ARCH
COPY packaging/linux/runtime.sh /src/
RUN --mount=type=secret,id=extra_ca bash runtime.sh

FROM builder AS packages
ARG RV_VERSION
COPY --from=playback /bundle/ /tmp/portable/RocketViewer/
COPY --from=appimage /appimage/ /tmp/appimage/
COPY packaging/linux/ packaging/linux/
COPY packaging/RocketViewer.portable packaging/
RUN bash packaging/linux/package.sh
FROM scratch
COPY --from=packages /artifacts/ /
