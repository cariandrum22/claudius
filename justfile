# Claudius Build and Development Commands
# https://github.com/casey/just

set shell := ["bash", "-euo", "pipefail", "-c"]
set positional-arguments
set export

# =========================================================================
# Mandatory Recipes
# =========================================================================

# Default recipe - show help
default:
    @"{{ just_executable() }}" --list --unsorted

help: default

# Fetch Rust dependencies without changing Cargo.lock
install-deps:
    cargo fetch --locked

# Build the development tools pinned by the flake
install-tools:
    nix develop --command true

# Build the project in release mode
build:
    cargo build --release --locked

# Run all tests with limited parallelism to avoid race conditions
test:
    CLAUDIUS_TEST_MOCK_OP=1 RUST_TEST_THREADS=4 cargo test --locked --workspace --all-features

# Run tests with statistics
test-stats:
    ./scripts/test-stats.sh

# Clean build artifacts and coverage files
clean:
    cargo clean
    rm -f lcov.info coverage.json cobertura.xml
    rm -rf target/llvm-cov

# Apply the repository formatters
fmt:
    ./scripts/fmt.sh

# Alias for fmt
format: fmt

# Run all linting checks (clippy, format check, etc.)
lint:
    ./scripts/lint.sh

# Install Git hooks
install-hooks:
    ./scripts/install-hooks.sh

# Check formatting, lint and test without rewriting sources
check: lint test

# Install claudius locally
install: build
    cargo install --locked --path .

# Run full coverage analysis with all formats (requires Rust 1.81+)
coverage:
    ./scripts/coverage.sh

# Generate HTML coverage report only
coverage-html:
    CLAUDIUS_TEST_MOCK_OP=1 cargo llvm-cov --all-features --workspace --html
    @echo "HTML report available at: target/llvm-cov/html/index.html"

# Generate LCOV coverage report only
coverage-lcov:
    CLAUDIUS_TEST_MOCK_OP=1 cargo llvm-cov --all-features --workspace --lcov --output-path lcov.info
    @echo "LCOV report available at: lcov.info"

# Run detailed coverage with options
coverage-detailed *ARGS:
    ./scripts/coverage-detailed.sh "$@"

# Run the development version
run *ARGS:
    cargo run -- "$@"

# Watch for changes and run tests
watch:
    CLAUDIUS_TEST_MOCK_OP=1 cargo watch -x test

# Run clippy with automatic fixes
fix:
    cargo clippy --fix --allow-dirty --allow-staged
    cargo fmt

# Update dependencies
update:
    cargo update

# Check for outdated dependencies
outdated:
    cargo outdated

# Run security audit
audit:
    cargo audit

# Run coverage with cargo-tarpaulin
coverage-tarpaulin:
    CLAUDIUS_TEST_MOCK_OP=1 cargo tarpaulin --out Html --out Lcov --out Json

# Run mutation testing with cargo-mutants
mutation-test:
    cargo mutants --timeout 30

# Check for unused dependencies
check-deps:
    cargo machete

# Build documentation
doc:
    cargo doc --no-deps --open

# Initialize Claudius configuration
init:
    cargo run -- config init

# Sync configurations
sync *ARGS:
    cargo run -- config sync "$@"

# Quick development test
dev-test:
    #!/usr/bin/env bash
    set -e
    echo "Running quick development test..."
    cargo check
    cargo lint
    CLAUDIUS_TEST_MOCK_OP=1 cargo test --lib

# Run benchmarks (if any)
bench:
    cargo bench

# Show project statistics
stats:
    @echo "Project Statistics"
    @echo "=================="
    @echo "Source files: $(find src -name '*.rs' | wc -l)"
    @echo "Test files:   $(find tests -name '*.rs' | wc -l)"
    @echo "Total LoC:    $(find src tests -name '*.rs' -exec cat {} \; | wc -l)"
    @echo ""
    tokei

# Sign the reviewed release commit after CI passes (see docs/runbooks/release.md)
release version:
    #!/usr/bin/env bash
    set -euo pipefail
    test "$1" = "$(taplo get -f Cargo.toml package.version)"
    git diff --quiet HEAD
    git verify-commit HEAD
    git tag -s "v$1" -m "Release v$1"
    git verify-tag "v$1"

# Run with verbose logging
verbose *ARGS:
    RUST_LOG=debug cargo run -- "$@"

# Run with trace logging
trace *ARGS:
    RUST_LOG=trace cargo run -- "$@"

# Time a command or use --pprof -- secrets run -- <command> for a CPU report
profile *ARGS:
    ./scripts/profile.sh "$@"

# Profile with release build
profile-release *ARGS:
    ./scripts/profile.sh --release "$@"

# Build with profiling features
build-profiling:
    cargo build --profile=profiling --features=profiling

# Verify / apply Just formatting
meta-check:
    "{{ just_executable() }}" --fmt --check

meta-format:
    "{{ just_executable() }}" --fmt

# Check that Just can parse the recipes
meta-evaluate:
    @"{{ just_executable() }}" --summary >/dev/null
