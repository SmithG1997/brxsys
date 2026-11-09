# syntax=docker/dockerfile:1

# Release image: static musl binary + prebuilt frontend on a minimal Alpine base.

FROM node:24-alpine AS frontend
WORKDIR /src
COPY frontend/package.json frontend/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci
COPY frontend/ ./
RUN npm run build

FROM rust:1-alpine AS backend
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY backend/ ./
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked \
 && cp target/release/brxsys-system /brxsys-system

FROM alpine:3
# UID/GID match the host user so the bind-mounted ./data stays writable and host-owned.
ARG UID=1000
ARG GID=1000
RUN addgroup -g "${GID}" app \
 && adduser -D -H -u "${UID}" -G app app \
 && mkdir /data \
 && chown app:app /data
COPY --from=backend /brxsys-system /usr/local/bin/brxsys-system
COPY --from=frontend /src/dist /srv/www
ENV LISTEN_ADDR=0.0.0.0:8080 \
    STATIC_DIR=/srv/www
USER app
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/brxsys-system"]
