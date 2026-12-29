# Makefile for mux-session-manager

.PHONY: build build-release clean install uninstall test doctor info watch dev check format run plugin-template build-plugins release help

# Default target
build: build-release

# Build in release mode (optimized)
build-release:
	@echo "Building mux-session-manager in release mode..."
	cargo build --release --bins
	@mkdir -p bin
	cp target/release/mux-session-manager bin/mux-session-manager.new
	mv -f bin/mux-session-manager.new bin/mux-session-manager
	ln -sf mux-session-manager bin/tmux-session-manager
	ln -sf mux-session-manager bin/mux
	@echo "✓ Built: bin/mux-session-manager (mux and tmux-session-manager links)"

# Build in debug mode (faster compilation)
build-debug:
	@echo "Building mux-session-manager in debug mode..."
	cargo build --bins
	@mkdir -p bin
	cp target/debug/mux-session-manager bin/mux-session-manager.new
	mv -f bin/mux-session-manager.new bin/mux-session-manager
	ln -sf mux-session-manager bin/tmux-session-manager
	ln -sf mux-session-manager bin/mux
	@echo "✓ Built: bin/mux-session-manager (debug)"

# Clean build artifacts
clean:
	cargo clean
	rm -rf bin/

# Install to ~/.local/bin (PREFIX override). Uses the same atomic swap as the
# release installer: keep <name>.prev, temp file, chmod, mv.
install:
	PREFIX="$${PREFIX:-$$HOME/.local/bin}" ./install.sh

# Uninstall from PREFIX
uninstall:
	@echo "Removing mux from $${PREFIX:-$$HOME/.local/bin}..."
	rm -f "$${PREFIX:-$$HOME/.local/bin}/mux-session-manager" \
	      "$${PREFIX:-$$HOME/.local/bin}/mux" \
	      "$${PREFIX:-$$HOME/.local/bin}/tmux-session-manager"
	@echo "✓ Uninstalled"

# Run tests
test:
	cargo test

# Run doctor command
doctor: build-release
	./bin/mux-session-manager --doctor

# Run info command
info: build-release
	./bin/mux-session-manager --info

# Development: watch for changes and rebuild
watch:
	@command -v cargo-watch >/dev/null 2>&1 || (echo "Installing cargo-watch..." && cargo install cargo-watch)
	cargo watch -x 'build --release' -s 'mkdir -p bin && cp target/release/mux-session-manager bin/ && ln -sf mux-session-manager bin/tmux-session-manager && ln -sf mux-session-manager bin/mux'

# Watch and run
dev:
	@command -v cargo-watch >/dev/null 2>&1 || (echo "Installing cargo-watch..." && cargo install cargo-watch)
	cargo watch -x 'run --'

# Check code formatting and linting
check:
	cargo fmt --check
	cargo clippy --all-targets -- -D warnings
	cargo clippy --manifest-path ../../lib/update/Cargo.toml --all-targets -- -D warnings

# Format code
format:
	cargo fmt

# Run the built binary
run: build-release
	./bin/mux-session-manager

# Create a dynamic plugin template
plugin-template:
	@mkdir -p plugins/example
	@echo '[package]' > plugins/example/Cargo.toml
	@echo 'name = "example-plugin"' >> plugins/example/Cargo.toml
	@echo 'version = "0.1.0"' >> plugins/example/Cargo.toml
	@echo 'edition = "2021"' >> plugins/example/Cargo.toml
	@echo '' >> plugins/example/Cargo.toml
	@echo '[lib]' >> plugins/example/Cargo.toml
	@echo 'crate-type = ["cdylib"]' >> plugins/example/Cargo.toml
	@echo '' >> plugins/example/Cargo.toml
	@echo '[dependencies]' >> plugins/example/Cargo.toml
	@echo 'tmux-session-manager = { path = "../.." }' >> plugins/example/Cargo.toml
	@echo 'anyhow = "1.0"' >> plugins/example/Cargo.toml
	@echo 'async-trait = "0.1"' >> plugins/example/Cargo.toml
	@mkdir -p plugins/example/src
	@printf '%s\n' \
		'use anyhow::Result;' \
		'use async_trait::async_trait;' \
		'use tmux_session_manager::core::session::{SessionContext, SessionItem, SessionMetadata};' \
		'use tmux_session_manager::plugins::{DynamicPlugin, PluginMetadata, SessionPlugin};' \
		'use tmux_session_manager::register_plugin;' \
		'' \
		'pub struct ExamplePlugin;' \
		'' \
		'impl ExamplePlugin {' \
		'    pub fn new() -> Self {' \
		'        Self' \
		'    }' \
		'}' \
		'' \
		'#[async_trait]' \
		'impl SessionPlugin for ExamplePlugin {' \
		'    fn name(&self) -> &str { "example" }' \
		'    fn description(&self) -> &str { "Example dynamic plugin" }' \
		'    fn priority(&self) -> u32 { 100 }' \
		'' \
		'    async fn discover(&self, _context: &SessionContext) -> Result<Vec<SessionItem>> {' \
		'        Ok(Vec::new())' \
		'    }' \
		'' \
		'    async fn resolve(&self, _session_name: &str, _context: &SessionContext) -> Result<SessionMetadata> {' \
		'        Ok(SessionMetadata::new("example".to_string()))' \
		'    }' \
		'' \
		'    async fn switch(&self, _session_name: &str, _metadata: &SessionMetadata) -> Result<()> {' \
		'        Ok(())' \
		'    }' \
		'}' \
		'' \
		'impl DynamicPlugin for ExamplePlugin {' \
		'    fn metadata(&self) -> PluginMetadata {' \
		'        PluginMetadata {' \
		'            name: "example".to_string(),' \
		'            description: "Example dynamic plugin".to_string(),' \
		'            version: "0.1.0".to_string(),' \
		'            priority: 100,' \
		'            dependencies: vec![],' \
		'            author: Some("Your Name".to_string()),' \
		'            homepage: None,' \
		'        }' \
		'    }' \
		'}' \
		'' \
		'register_plugin!(ExamplePlugin);' \
		> plugins/example/src/lib.rs
	@echo "✓ Created plugin template in plugins/example/"
	@echo "  Edit plugins/example/src/lib.rs and run 'make build-plugins' to build"

# Build dynamic plugins
build-plugins:
	@echo "Building dynamic plugins..."
	@for plugin_dir in plugins/*/; do \
		if [ -f "$$plugin_dir/Cargo.toml" ]; then \
			echo "Building plugin: $$plugin_dir"; \
			cd "$$plugin_dir" && cargo build --release; \
			cd ../..; \
		fi; \
	done
	@echo "✓ Plugins built in plugins/*/target/release/"

# Manual release fallback. Prefer merging the release-please PR.
#   make release VERSION=0.2.0
#   make release BUMP=minor
#   make release                 # tag only when Cargo.toml is already bumped
release:
	VERSION="$(VERSION)" BUMP="$(BUMP)" ALLOW_MAJOR="$(ALLOW_MAJOR)" DRY_RUN="$(DRY_RUN)" NO_PUSH="$(NO_PUSH)" ALLOW_NON_MAIN="$(ALLOW_NON_MAIN)" SKIP_CHECKS="$(SKIP_CHECKS)" ./scripts/release.sh

# Help message
help:
	@echo "mux-session-manager Rust Build System"
	@echo "======================================"
	@echo ""
	@echo "Targets:"
	@echo "  build          - Build optimized release version (default)"
	@echo "  build-debug    - Build debug version (faster compilation)"
	@echo "  clean          - Clean all build artifacts"
	@echo "  install        - Install to ~/.local/bin (PREFIX override)"
	@echo "  uninstall      - Remove from ~/.local/bin (PREFIX override)"
	@echo "  test           - Run test suite"
	@echo "  doctor         - Run built-in health check"
	@echo "  info           - Show session manager info"
	@echo "  watch          - Watch for changes and rebuild"
	@echo "  check          - Check code formatting and linting"
	@echo "  format         - Format code with rustfmt"
	@echo "  run            - Build and run the session manager"
	@echo "  plugin-template - Create example dynamic plugin template"
	@echo "  build-plugins  - Build all dynamic plugins"
	@echo "  release        - Manual mux release (VERSION= or BUMP=; see README)"
	@echo "  help           - Show this help message"
	@echo ""
	@echo "Quick start:"
	@echo "  make           # Build the session manager"
	@echo "  make run       # Build and run interactively"
	@echo "  make doctor    # Check system health"
