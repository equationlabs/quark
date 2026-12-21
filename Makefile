# ==============================================================================
# Makefile — Quark (Hybrid Docker Core + macOS Native UI)
# ==============================================================================
.DEFAULT_GOAL := help
.PHONY: help build-docker build-audit-docker fmt fmt-write lint audit audit-unsafe audit-unsafe-mac audit-secrets audit-supply-chain security-check test-core coverage-core check-core clean dev dev-repo build-mac bundle-mac dmg-mac cask-mac check-mac test-ui test-e2e coverage-ui

COMPOSE     := docker compose -f docker-compose.yml
COMPOSE_DEV := docker compose -f docker-compose.yml -f docker-compose.dev.yml
DOCKER_RUN  := $(COMPOSE_DEV) run --rm --no-deps quark-core
CORE_PKGS   := -p quark-core -p quark-forge -p quark-git -p quark-github -p quark-gitlab -p quark-lsp -p quark-terminal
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

build-audit-docker: ## Builds the Docker images for security auditing (quark-core + audit-node)
	@echo "$(BLUE)==> [Docker] Building quark-core & audit-node images...$(NC)"
	$(COMPOSE_DEV) build quark-core
	$(COMPOSE) --profile audit build audit-node

fmt: ## Checks Rust formatting inside Docker
	$(DOCKER_RUN) cargo fmt --all -- --check

fmt-write: ## Formats all Rust code inside Docker
	$(DOCKER_RUN) cargo fmt --all

lint: ## Runs Clippy lints on core crates inside Docker
	$(DOCKER_RUN) cargo clippy $(CORE_PKGS) --all-targets -- -D warnings

audit: ## Runs cargo-deny security and license audit inside Docker
	$(DOCKER_RUN) cargo deny check advisories licenses bans sources

audit-unsafe: ## Audits unsafe Rust usage in core crates and dependencies via cargo-geiger (Docker)
	@for crate in quark-core quark-forge quark-git quark-github quark-gitlab quark-lsp quark-terminal; do \
		echo "$(BLUE)==> [cargo-geiger] $$crate$(NC)"; \
		$(DOCKER_RUN) cargo geiger --manifest-path "/workspace/crates/$$crate/Cargo.toml" --all-targets --output-format Ascii; \
	done

audit-unsafe-mac: ## Audits unsafe Rust usage in UI/CLI crates on macOS host (requires cargo-geiger)
	@PATH="$(MAC_PATH)" command -v cargo >/dev/null 2>&1 || { echo "$(YELLOW)macOS Rust toolchain not found.$(NC)"; exit 1; }
	@PATH="$(MAC_PATH)" cargo geiger --version >/dev/null 2>&1 || { echo "$(YELLOW)cargo-geiger not found. Install with: cargo install --locked cargo-geiger$(NC)"; exit 1; }
	@for crate in quark-ui quark; do \
		echo "$(BLUE)==> [cargo-geiger] $$crate$(NC)"; \
		PATH="$(MAC_PATH)" cargo geiger --manifest-path "$(CURDIR)/crates/$$crate/Cargo.toml" --all-targets --output-format Ascii; \
	done

# ghcr.io/betterleaks/betterleaks v2.0.3
BETTERLEAKS_IMAGE := ghcr.io/betterleaks/betterleaks@sha256:71cbc4c4a4e5778ee99f178c0ddd1cfd5c7df2619c95b159fe3514e0dab27cf3

audit-secrets: ## Scans repository and git history for leaked secrets via betterleaks (Docker)
	docker run --rm --network=none -v "$(CURDIR):/repo:ro" $(BETTERLEAKS_IMAGE) git /repo --redact -v

audit-supply-chain: ## Checks Cargo.lock supply-chain signals (advisories, sources, build scripts)
	$(MAKE) audit
	@echo "$(BLUE)==> Checking direct/workspace build scripts and proc-macro crates in Cargo.lock...$(NC)"
	@python3 -c 'import pathlib, re; text = pathlib.Path("Cargo.lock").read_text(); pkgs = re.findall(r"\[\[package\]\]\s+name = \"([^\"]+)\"\s+version = \"([^\"]+)\"", text); build_or_macro = sorted({n + " " + v for n, v in pkgs if any(k in n for k in ("-sys", "-macro", "macros", "proc-macro", "bindgen"))}); print("Total locked packages:", len(pkgs)); print("Sys/proc-macro/bindgen crates:", len(build_or_macro)); [print("  -", x) for x in build_or_macro]'

security-check: ## Runs deterministic security checks and saves reports under security/<timestamp>/tools/
	@TS=$$(date +"%Y-%m-%d_%H-%M-%S"); \
	OUT_DIR="security/$$TS/tools"; \
	mkdir -p "$$OUT_DIR"; \
	echo "$(BLUE)==> Saving automated security reports to $$OUT_DIR$(NC)"; \
	$(MAKE) audit 2>&1 | tee "$$OUT_DIR/cargo-deny.txt"; \
	$(MAKE) audit-unsafe 2>&1 | tee "$$OUT_DIR/cargo-geiger-core.txt"; \
	$(MAKE) audit-secrets 2>&1 | tee "$$OUT_DIR/betterleaks.txt"; \
	$(MAKE) audit-supply-chain 2>&1 | tee "$$OUT_DIR/supply-chain.txt"; \
	echo "$(GREEN)==> Automated security reports saved to $$OUT_DIR$(NC)"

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

bundle-mac: build-mac ## Packages Quark.app bundle with Quark.icns and ad-hoc signing (macOS)
	./packaging/macos/package_macos.sh --bundle-only

dmg-mac: build-mac ## Packages Quark.app, Quark-<version>-aarch64.dmg, and SHA256SUMS.txt (macOS)
	./packaging/macos/package_macos.sh

cask-mac: ## Renders and syntax-checks target/packaging/Casks/quark.rb from SHA256SUMS.txt
	./packaging/homebrew/render_cask.sh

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
