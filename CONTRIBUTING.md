# Contributing to UltraLLM

Welcome! We're excited that you're interested in contributing to UltraLLM. This document outlines the process for contributing to the project.

## Code of Conduct

By participating in this project, you agree to abide by our Code of Conduct. We strive to create a welcoming and inclusive environment for everyone.

## Getting Started

1. Fork the repository on GitHub
2. Clone your fork locally
3. Create a new branch for your feature or bug fix
4. Make your changes
5. Test your changes
6. Submit a pull request

## Development Setup

### Prerequisites

- Rust 1.75 or later
- Cargo (comes with Rust)
- Git

### Setting Up

```bash
# Clone your fork
git clone https://github.com/yourusername/ultrallm.git
cd ultrallm

# Build the project
cargo build

# Run tests
cargo test

# Run the application
cargo run -- --config example_config.yaml
```

## Pull Request Process

1. Ensure any install or build dependencies are removed before the end of the layer when doing a build
2. Update the README.md with details of changes to the interface, this includes new environment variables, exposed ports, useful file locations and container parameters
3. Increase the version numbers in any examples files and the README.md to the new version that this Pull Request would represent
4. You may merge the Pull Request in once you have the sign-off of two other developers, or if you do not have permission to do that, you may request the second reviewer to merge it for you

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
- Add support for new AI providers (Azure, Google AI, Cohere, etc.)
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

1. Open an issue on GitHub
2. Contact the maintainers
3. Join our community discussions (if applicable)

Thank you for your interest in contributing to UltraLLM!