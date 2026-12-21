# syntax=docker/dockerfile:1
# removarr demo image: the removarr binary plus `removarr-demo` (synthetic tree + fake qBittorrent,
# Radarr, Sonarr, Jellyfin). For trying the UI only; the release image is the root Dockerfile.
# Built by examples/demo/compose.yaml (context: the repository root).

ARG RUST_VERSION=1.91.1
ARG ALPINE_VERSION=3.22

FROM rust:${RUST_VERSION}-alpine${ALPINE_VERSION} AS build
RUN apk add --no-cache build-base musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY locales ./locales
# Dev profile for fast rebuilds after a change; dependencies are optimised once and cached.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked \
      --config 'profile.dev.package."*".opt-level=3' --config 'profile.dev.debug=0' \
      -p removarr -p removarr-integration-tests --bin removarr --bin removarr-demo \
    && install -D target/debug/removarr /out/removarr \
    && install -D target/debug/removarr-demo /out/removarr-demo

FROM alpine:${ALPINE_VERSION}
RUN apk add --no-cache ffmpeg \
    && mkdir -p /config /demo \
    && chmod 1777 /config /demo
COPY --from=build /out/ /usr/local/bin/
USER 65532:65532
ENV REMOVARR_BIND=0.0.0.0:8080 \
    REMOVARR_DATA_DIR=/config \
    HOME=/tmp
