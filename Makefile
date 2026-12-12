# Makefile for UltraLLM

# Variables
NAME = ultrallm
VERSION ?= 0.1.0

# Default target
.PHONY: all
all: build

# Build the project
.PHONY: build
build:
	cargo build --release

# Run the project
.PHONY: run
run:
	cargo run --release -- $(ARGS)

# Run tests
.PHONY: test
test:
	cargo test

# Run tests with coverage
.PHONY: test-cov
test-cov:
	cargo tarpaulin --out Html

# Format the code
.PHONY: fmt
fmt:
	cargo fmt

# Check code formatting
.PHONY: fmt-check
fmt-check:
	cargo fmt -- --check

# Run clippy for linting
.PHONY: lint
lint:
	cargo clippy -- -D warnings

# Check for security vulnerabilities
.PHONY: audit
audit:
	cargo audit

# Clean build artifacts
.PHONY: clean
clean:
	cargo clean

# Install dependencies
.PHONY: install
install:
	cargo install --path .

# Build Docker image
.PHONY: docker-build
docker-build:
	docker build -t $(NAME):$(VERSION) .

# Run Docker container
.PHONY: docker-run
docker-run:
	docker run -p 4000:4000 $(NAME):$(VERSION) $(ARGS)

# Publish to crates.io
.PHONY: publish
publish:
	cargo publish

# Generate documentation
.PHONY: doc
doc:
	cargo doc --open

# Check for outdated dependencies
.PHONY: outdated
outdated:
	cargo outdated

# Update dependencies
.PHONY: update
update:
	cargo update

# Run benchmarks
.PHONY: bench
bench:
	cargo bench

# Regenerate the README captures in docs/assets/ (needs a simllm build; see scripts/screenshots/)
.PHONY: screenshots
screenshots:
	bash scripts/screenshots/run.sh

# Help
.PHONY: help
help:
	@echo "UltraLLM Makefile"
	@echo ""
	@echo "Targets:"
	@echo "  all          Build the project (default)"
	@echo "  build        Build the project in release mode"
	@echo "  run          Run the project"
	@echo "  test         Run tests"
	@echo "  test-cov     Run tests with coverage"
	@echo "  fmt          Format the code"
	@echo "  fmt-check    Check code formatting"
	@echo "  lint         Run clippy for linting"
	@echo "  audit        Check for security vulnerabilities"
	@echo "  clean        Clean build artifacts"
	@echo "  install      Install the binary"
	@echo "  docker-build Build Docker image"
	@echo "  docker-run   Run Docker container"
	@echo "  publish      Publish to crates.io"
	@echo "  doc          Generate documentation"
	@echo "  outdated     Check for outdated dependencies"
	@echo "  update       Update dependencies"
	@echo "  bench        Run benchmarks"
	@echo "  screenshots  Regenerate README captures (docs/assets/)"
	@echo "  help         Show this help message"