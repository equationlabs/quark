# ==============================================================================
# Quark — Core Crates Build & Test Container (Zero Host Dependencies)
# ==============================================================================

# Stage 1: Base toolchain & native build dependencies (for vendored libgit2)
# rust:1-slim (rustc 1.100.1)
FROM rust:1-slim@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578 AS base

RUN apt-get update && apt-get install -y --no-install-recommends \
    cmake \
    build-essential \
    pkg-config \
    libssl-dev \
    git \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add rustfmt clippy llvm-tools-preview && \
    cargo install --locked cargo-deny --version 0.22.3 && \
    cargo install --locked cargo-llvm-cov --version 0.9.4 && \
    cargo install --locked cargo-geiger --version 0.14.0

# Stage 2: Non-root development & ephemeral test runner
FROM base AS dev

ARG UID=1000
ARG GID=1000

RUN groupadd -g ${GID} quark && \
    useradd -m -u ${UID} -g ${GID} quark

ENV CARGO_HOME=/cargo \
    CARGO_TARGET_DIR=/target \
    RUST_BACKTRACE=1

RUN mkdir -p /cargo/registry /cargo/git /target /workspace && \
    chown -R ${UID}:${GID} /cargo /target /workspace

WORKDIR /workspace
USER ${UID}:${GID}

CMD ["cargo", "--version"]

# Stage 3: Minimal Node + Git runner for read-only security-audit scripts (no host Node required)
# node:lts-slim (Node v26.13.1)
FROM node:lts-slim@sha256:e6bedef217677b276c591795e169840edd9096dbf13f29df8ef8d1856b8820bc AS audit-node

RUN apt-get update && apt-get install -y --no-install-recommends \
    git \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && git config --system --add safe.directory /repo

WORKDIR /repo
CMD ["node", "--version"]
