# ==============================================================================
# Quark — Core Crates Build & Test Container (Zero Host Dependencies)
# ==============================================================================

# Stage 1: Base toolchain & native build dependencies (for vendored libgit2)
FROM rust:1-slim AS base

RUN apt-get update && apt-get install -y --no-install-recommends \
    cmake \
    build-essential \
    pkg-config \
    git \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add rustfmt clippy llvm-tools-preview && \
    cargo install --locked cargo-deny cargo-llvm-cov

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
