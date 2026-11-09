# syntax=docker/dockerfile:1

# Release image: a static musl binary on a minimal Alpine base. Build context is dev-client/.
#
# Multi-platform without emulation: the binary is cross-compiled on the build platform, and the
# target-platform stage only copies it in.
FROM --platform=$BUILDPLATFORM rust:1-alpine AS build
ARG TARGETARCH
RUN apk add --no-cache musl-dev zig cargo-zigbuild
RUN case "${TARGETARCH}" in \
        amd64) arch=x86_64 ;; \
        arm64) arch=aarch64 ;; \
        *) echo "unsupported platform: ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
 && echo "${arch}-unknown-linux-musl" > /rust-target \
 && rustup target add "$(cat /rust-target)"
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=dev-client-target-${TARGETARCH},target=/src/target \
    --mount=type=cache,target=/root/.cache \
    cargo zigbuild --release --locked --target "$(cat /rust-target)" \
 && cp "target/$(cat /rust-target)/release/brxsys-dev-client" /brxsys-dev-client

FROM alpine:3
COPY --from=build /brxsys-dev-client /usr/local/bin/brxsys-dev-client
USER nobody
ENTRYPOINT ["/usr/local/bin/brxsys-dev-client"]
