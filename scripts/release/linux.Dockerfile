# Среда для сборки установщиков Linux. Ubuntu 22.04 — самая старая система, где
# есть WebKitGTK 4.1: собранное в ней не потребует более новой glibc.
FROM node:24-bookworm-slim AS node
FROM rust:1-bookworm AS rust

FROM ubuntu:22.04
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends \
      build-essential ca-certificates curl file perl pkg-config xdg-utils \
      libwebkit2gtk-4.1-dev libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev \
    && rm -rf /var/lib/apt/lists/*
COPY --from=node /usr/local/bin /usr/local/bin
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
COPY --from=rust /usr/local/cargo /usr/local/cargo
COPY --from=rust /usr/local/rustup /usr/local/rustup
ENV CARGO_HOME=/usr/local/cargo RUSTUP_HOME=/usr/local/rustup PATH=/usr/local/cargo/bin:$PATH
# AppImage внутри контейнера не смонтировать (нет FUSE): инструменты сборки распаковываются сами.
ENV APPIMAGE_EXTRACT_AND_RUN=1
