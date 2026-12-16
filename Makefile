# ==============================================================================
# Makefile — Quark (Hybrid Docker Core + macOS Native UI)
# ==============================================================================
.DEFAULT_GOAL := help
.PHONY: help build-docker fmt fmt-write lint audit test-core coverage-core check-core clean dev dev-repo build-mac check-mac test-ui test-e2e coverage-ui

COMPOSE     := docker compose -f docker-compose.yml
COMPOSE_DEV := docker compose -f docker-compose.yml -f docker-compose.dev.yml
DOCKER_RUN  := $(COMPOSE_DEV) run --rm --no-deps quark-core
CORE_PKGS   := -p quark-core -p quark-git -p quark-github -p quark-terminal
MAC_PATH    := /opt/homebrew/opt/rustup/bin:$(HOME)/.cargo/bin:$(PATH)

BLUE  := \033[0;34m
GREEN := \033[0;32m
YELLOW := \033[0;33m
NC    := \033[0m

help: ## Displays this help menu
	@echo "\n$(BLUE)Quark — Available commands:$(NC)\n"
	@grep -E '^[a-zA-Z_-]+:.*?## .*$$' $(MAKEFILE_LIST) | sort | awk 'BEGIN {FS = ":.*?## "}; {printf "  $(GREEN)%-16s$(NC) %s\n", $$1, $$2}'
	@echo ""

build-docker: ## Builds the Docker image for core crates
	@echo "$(BLUE)==> [Docker] Building quark-core image...$(NC)"
	$(COMPOSE_DEV) build quark-core

fmt: ## Checks Rust formatting inside Docker
	$(DOCKER_RUN) cargo fmt --all -- --check

fmt-write: ## Formats all Rust code inside Docker
	$(DOCKER_RUN) cargo fmt --all

lint: ## Runs Clippy lints on core crates inside Docker
	$(DOCKER_RUN) cargo clippy $(CORE_PKGS) --all-targets -- -D warnings

audit: ## Runs cargo-deny security and license audit inside Docker
	$(DOCKER_RUN) cargo deny check advisories licenses bans sources

test-core: ## Runs unit and integration tests for core crates inside Docker
	$(DOCKER_RUN) cargo test $(CORE_PKGS)

coverage-core: ## Runs LLVM line/region coverage report for core crates inside Docker
	$(DOCKER_RUN) cargo llvm-cov $(CORE_PKGS) --summary-only

check-core: ## Runs full core verification pipeline (fmt + lint + audit + test-core)
	$(MAKE) fmt
	$(MAKE) lint
	$(MAKE) audit
	$(MAKE) test-core

clean: ## Stops containers and removes orphaned resources and build caches
	$(COMPOSE_DEV) down --remove-orphans -v

dev: ## Launches Quark Welcome Window on macOS (requires host Rust toolchain)
	@PATH="$(MAC_PATH)" command -v cargo >/dev/null 2>&1 || { echo "$(YELLOW)macOS Rust toolchain not found.$(NC)"; exit 1; }
	PATH="$(MAC_PATH)" cargo run -p quark

dev-repo: ## Launches Quark directly on the current repository (macOS)
	@PATH="$(MAC_PATH)" command -v cargo >/dev/null 2>&1 || { echo "$(YELLOW)macOS Rust toolchain not found.$(NC)"; exit 1; }
	PATH="$(MAC_PATH)" cargo run -p quark -- .

build-mac: ## Builds release binary on macOS
	@PATH="$(MAC_PATH)" command -v cargo >/dev/null 2>&1 || { echo "$(YELLOW)macOS Rust toolchain not found.$(NC)"; exit 1; }
	PATH="$(MAC_PATH)" cargo build --release -p quark

check-mac: ## Runs Clippy lints on macOS UI crates
	@PATH="$(MAC_PATH)" command -v cargo >/dev/null 2>&1 || { echo "$(YELLOW)macOS Rust toolchain not found.$(NC)"; exit 1; }
	PATH="$(MAC_PATH)" cargo clippy -p quark-ui -p quark --all-targets -- -D warnings

test-ui: ## Runs UI and CLI unit + E2E tests on macOS host
	@PATH="$(MAC_PATH)" command -v cargo >/dev/null 2>&1 || { echo "$(YELLOW)macOS Rust toolchain not found.$(NC)"; exit 1; }
	PATH="$(MAC_PATH)" cargo test -p quark-ui -p quark

test-e2e: ## Runs headless black-box UI E2E regression tests on macOS host
	@PATH="$(MAC_PATH)" command -v cargo >/dev/null 2>&1 || { echo "$(YELLOW)macOS Rust toolchain not found.$(NC)"; exit 1; }
	PATH="$(MAC_PATH)" cargo test -p quark-ui --test 'e2e_*'

coverage-ui: ## Runs LLVM coverage report for UI and CLI crates on macOS host (requires cargo-llvm-cov)
	@PATH="$(MAC_PATH)" command -v cargo >/dev/null 2>&1 || { echo "$(YELLOW)macOS Rust toolchain not found.$(NC)"; exit 1; }
	@PATH="$(MAC_PATH)" cargo llvm-cov --version >/dev/null 2>&1 || { echo "$(YELLOW)cargo-llvm-cov not found. Install with: rustup component add llvm-tools-preview && cargo install cargo-llvm-cov --locked$(NC)"; exit 1; }
	PATH="$(MAC_PATH)" cargo llvm-cov -p quark-ui -p quark --summary-only
