# Contributing to UltraLLM

Welcome! We're excited that you're interested in contributing to UltraLLM. This document outlines the process for contributing to the project.

## Code of Conduct

By participating in this project, you agree to abide by our [Code of Conduct](CODE_OF_CONDUCT.md). We strive to create a welcoming and inclusive environment for everyone.

## Getting Started

1. Fork the repository on GitHub
2. Clone your fork locally
3. Create a new branch for your feature or bug fix
4. Make your changes
5. Test your changes
6. Submit a pull request

## Development Setup

### Prerequisites

- A recent stable Rust toolchain (CI uses `stable`; the Dockerfiles use Rust 1.95)
- Git
- System packages for the default build: `libxmlsec1-dev pkg-config clang libclang-dev` (Debian/Ubuntu names; see `.github/workflows/ci.yml`)

### Setting Up

```bash
# Clone your fork
git clone https://github.com/<your-github-user>/ultrallm.git
cd ultrallm

# Build the project
cargo build

# Run tests
cargo test

# Run the server
cargo run -- server --config examples/simple_config.yaml
```

## Pull Request Process

1. Make sure `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test --all-features --workspace` pass; CI runs the same checks.
2. Update the README or the relevant file under `docs/` when you change user-facing behaviour, configuration or environment variables.
3. Add an entry under `[Unreleased]` in `CHANGELOG.md` for user-visible changes.
4. A maintainer reviews and merges the PR.

## Releasing

1. Move the `[Unreleased]` entries in `CHANGELOG.md` under a new `## [X.Y.Z] - YYYY-MM-DD` heading and bump the crate version.
2. Tag `vX.Y.Z` on main and push the tag (`git tag vX.Y.Z && git push origin vX.Y.Z`).
3. The release workflow builds, signs and publishes; the GitHub Release notes are that `CHANGELOG.md` section. If the section is missing, the release job fails and the crates.io publish after it does not run.

## Coding Standards

### Rust Style Guide

We follow the official Rust style guide. Key points:

- Use `rustfmt` to format your code
- Follow Rust naming conventions
- Write documentation for public APIs
- Use meaningful variable and function names
- Keep functions small and focused

### Code Organization

- Keep modules focused on single responsibilities
- Use clear, descriptive names for modules, structs, and functions
- Document complex logic with comments
- Write unit tests for new functionality

### Testing

- Write unit tests for new code
- Ensure all tests pass before submitting a PR
- Add integration tests for new features when appropriate
- Test edge cases and error conditions

## Reporting Issues

### Bug Reports

When reporting a bug, please include:

1. A clear and descriptive title
2. Steps to reproduce the issue
3. Expected behavior
4. Actual behavior
5. Environment information (OS, Rust version, etc.)
6. Any relevant logs or error messages

### Feature Requests

When requesting a feature, please include:

1. A clear and descriptive title
2. Detailed description of the proposed feature
3. Use cases for the feature
4. Potential implementation approaches (if known)
5. Benefits of the feature

## Areas for Contribution

### Provider Support
- Add support for new AI providers
- Improve existing provider integrations
- Add provider-specific features

### Performance Improvements
- Optimize request handling
- Improve caching strategies
- Enhance memory usage
- Reduce latency

### Features
- Advanced routing strategies
- Enhanced monitoring and metrics
- Improved configuration options
- Better error handling and recovery

### Documentation
- Improve existing documentation
- Add examples and tutorials
- Create API documentation
- Write migration guides

### Testing
- Add unit tests
- Create integration tests
- Improve test coverage
- Add performance benchmarks

## Questions?

If you have any questions about contributing, feel free to:

1. Open an issue on [GitHub](https://github.com/goodput-dev/ultrallm/issues)
2. See [ROADMAP.md](ROADMAP.md) for planned work you can pick up

Thank you for your interest in contributing to UltraLLM!