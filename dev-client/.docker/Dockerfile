# syntax=docker/dockerfile:1

# Release image: a static musl binary on a minimal Alpine base. Build context is dev-client/.
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked \
 && cp target/release/brxsys-dev-client /brxsys-dev-client

FROM alpine:3
RUN adduser -D -H app
COPY --from=build /brxsys-dev-client /usr/local/bin/brxsys-dev-client
USER app
ENTRYPOINT ["/usr/local/bin/brxsys-dev-client"]
