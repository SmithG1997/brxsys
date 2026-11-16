# syntax=docker/dockerfile:1

# The Rust toolchain, pinned: a new rustc invalidates the whole cached target dir (a cold build of
# every crate), so it changes only when bumped here, in every release Dockerfile at once.
ARG RUST_VERSION=1.100

# Release image of environment-incus: the Incus daemon on Debian, with the backend (a static musl
# binary) and the prebuilt frontend. This is the image in the .brx package (scripts/build-brx.sh).
#
# The frontend and backend are built on the build platform, the backend cross-compiled. Unlike the
# other packages, the runtime stage installs Debian packages for the target platform, so building
# for another architecture than the builder's needs emulation (QEMU binfmt).

# Build context is the repo root: the frontend is a pnpm workspace member that uses ui-kit/.
# The output is the same for every platform, so it's built once.
FROM --platform=$BUILDPLATFORM node:24-alpine AS frontend
ARG PNPM_VERSION=10.30.3
RUN npm install -g pnpm@${PNPM_VERSION}
WORKDIR /src
# Fetch from the lockfile alone, so the download layer survives source changes.
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
RUN --mount=type=cache,target=/pnpm-store pnpm fetch --store-dir /pnpm-store
COPY ui-kit/ ui-kit/
COPY client/ client/
COPY environment-incus/frontend/ environment-incus/frontend/
RUN --mount=type=cache,target=/pnpm-store \
    pnpm install --offline --frozen-lockfile --store-dir /pnpm-store --filter brxsys-environment-incus-frontend... \
 && pnpm --filter brxsys-environment-incus-frontend build

FROM --platform=$BUILDPLATFORM rust:${RUST_VERSION}-alpine AS backend
ARG TARGETARCH
RUN apk add --no-cache musl-dev zig cargo-zigbuild
RUN case "${TARGETARCH}" in \
        amd64) arch=x86_64 ;; \
        arm64) arch=aarch64 ;; \
        *) echo "unsupported platform: ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
 && echo "${arch}-unknown-linux-musl" > /rust-target \
 && rustup target add "$(cat /rust-target)"
# The backend implements the environment provider API, a crate it uses by path from the
# environment core's folder, so both keep their places in the repo.
COPY environment/provider-api/ /src/environment/provider-api/
COPY environment-incus/backend/ /src/environment-incus/backend/
WORKDIR /src/environment-incus/backend
# The caches are per arch, as both platforms may build at once. Cargo's own lock is outside the
# registry mount, so it's locked here, or parallel builds race unpacking the same crates.
RUN --mount=type=cache,id=cargo-registry-${TARGETARCH},target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=environment-incus-target-${TARGETARCH},target=/src/environment-incus/backend/target \
    --mount=type=cache,id=zig-${TARGETARCH},target=/root/.cache \
    cargo zigbuild --release --locked --target "$(cat /rust-target)" \
 && cp "target/$(cat /rust-target)/release/brxsys-environment-incus" /brxsys-environment-incus

FROM debian:trixie-slim
# incus is the daemon with virtual machines: it brings QEMU, the agent that runs inside the VMs,
# swtpm and virtiofsd. Incus also needs what QEMU only recommends: UEFI firmware (per architecture),
# qemu-img, and the SPICE module, as Incus always starts VMs with a SPICE display. dnsmasq-base gives
# the bridge its DHCP and DNS, nftables its NAT.
# dnsmasq is copied to where incusd finds it first (its PATH starts with /usr/libexec/incus): a
# host with AppArmor may have a profile that attaches to any /usr/sbin/dnsmasq, also in containers
# (Manjaro's does), and it keeps dnsmasq from reading its config under $INCUS_DIR.
RUN case "$(dpkg --print-architecture)" in \
        amd64) firmware=ovmf ;; \
        arm64) firmware=qemu-efi-aarch64 ;; \
        *) echo "unsupported architecture" >&2; exit 1 ;; \
    esac \
 && apt-get update \
 && apt-get install -y --no-install-recommends incus "${firmware}" qemu-utils \
    qemu-system-modules-spice dnsmasq-base nftables ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && cp /usr/sbin/dnsmasq /usr/libexec/incus/dnsmasq \
 && (getent group incus-admin || groupadd --system incus-admin)
COPY environment-incus/.docker/incus-preseed.yaml /etc/environment-incus/incus-preseed.yaml
COPY environment-incus/.docker/incus-start.sh /usr/local/lib/environment-incus/incus-start.sh
COPY --chmod=755 environment-incus/.docker/entrypoint.sh /usr/local/bin/entrypoint.sh
COPY --from=backend /brxsys-environment-incus /usr/local/bin/brxsys-environment-incus
COPY --from=frontend /src/environment-incus/frontend/dist /srv/www
ENV LISTEN_ADDR=0.0.0.0:8080 \
    STATIC_DIR=/srv/www \
    INCUS_DIR=/data/incus
# Root: incusd needs it (and a privileged container).
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
