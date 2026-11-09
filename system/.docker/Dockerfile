# syntax=docker/dockerfile:1

# Release image: static musl binary + prebuilt frontend on a minimal Alpine base.

# Build context is the repo root: the frontend is a pnpm workspace member that uses ui-kit/.
FROM node:24-alpine AS frontend
ARG PNPM_VERSION=10.30.3
RUN npm install -g pnpm@${PNPM_VERSION}
WORKDIR /src
# Fetch from the lockfile alone, so the download layer survives source changes.
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
RUN --mount=type=cache,target=/pnpm-store pnpm fetch --store-dir /pnpm-store
COPY ui-kit/ ui-kit/
COPY system/frontend/ system/frontend/
RUN --mount=type=cache,target=/pnpm-store \
    pnpm install --offline --frozen-lockfile --store-dir /pnpm-store --filter brxsys-system-frontend... \
 && pnpm --filter brxsys-system-frontend build

FROM rust:1-alpine AS backend
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY system/backend/ ./
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked \
 && cp target/release/brxsys-system /brxsys-system

FROM alpine:3
# UID/GID match the host user so the bind-mounted ./data stays writable and host-owned.
ARG UID=1000
ARG GID=1000
RUN apk add --no-cache setpriv \
 && addgroup -g "${GID}" app \
 && adduser -D -H -u "${UID}" -G app app \
 && mkdir /data \
 && chown app:app /data
COPY --from=backend /brxsys-system /usr/local/bin/brxsys-system
COPY --chmod=755 system/.docker/entrypoint.sh /usr/local/bin/entrypoint.sh
COPY --from=frontend /src/system/frontend/dist /srv/www
ENV LISTEN_ADDR=0.0.0.0:8080 \
    STATIC_DIR=/srv/www
# No USER: the entrypoint starts as root to join the Docker socket's group, then drops to app.
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
