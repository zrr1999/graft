# List all available commands
default:
    @just --list

# Build the embedded Svelte 5 web dashboard
web-build:
    cd web && npm run build

# Install local development hooks and the CLI into the active Python environment
install: web-build
    uvx prek install --prepare-hooks
    uvx maturin develop

# Build a platform wheel for the packaged CLI into dist/
package-cli: web-build
    uvx maturin build --release --locked --out dist

# Build a source distribution for the packaged CLI into dist/
package-cli-sdist: web-build
    uvx maturin sdist --out dist

# Format all code
format:
    just --fmt --unstable
    spore format formal/kernel.sp
    cargo fmt --all

# Check the formal Spore decision kernel
formal:
    spore format --check formal/kernel.sp
    spore check --deny-warnings formal/kernel.sp
    spore test formal/kernel.sp

# Run static checks
check: formal
    cargo fmt --all -- --check
    cargo clippy --locked --workspace --all-targets -- -D warnings

# Run locked workspace tests and doc tests
test *ARGS:
    cargo test --locked --workspace --all-targets {{ ARGS }}
    cargo test --locked --doc --workspace

# Run end-to-end CLI smoke tests
smoke:
    cargo build --locked -p graft-cli
    bash tests/cli_smoke.sh

# Run locked tests with coverage (requires cargo-llvm-cov)
cov:
    cargo llvm-cov test --locked --workspace --all-targets --lcov --output-path lcov.info -- --no-capture

# Check the declared MSRV where rustup is available; otherwise check with the active 1.95-compatible cargo
msrv:
    @if command -v rustup >/dev/null 2>&1; then \
      cargo +1.95 check --all-targets; \
    else \
      cargo check --all-targets; \
    fi

# Clean build artifacts
clean:
    cargo clean
    rm -rf dist web/dist web/node_modules
    rm -f lcov.info

# Run prek on all files
prek:
    uvx prek run --all-files

# Alias for the prek all-files gate
pre-commit: prek

# Display project information
info:
    @echo "=== Graft ==="
    @echo "Rust: $(rustc --version)"
    @echo "Cargo: $(cargo --version)"
    @echo ""
    @echo "Workspace members:"
    @cargo metadata --no-deps --format-version 1 2>/dev/null | jq -r '.packages[].name' 2>/dev/null || echo "  (install jq for detailed info)"
