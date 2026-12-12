# UltraLLM Dockerfile

# Build stage
FROM rust:1.95 as builder

WORKDIR /usr/src/ultrallm

# Build deps: xmlsec1 (libxmlsec1-dev) is required by samael for the sso-saml feature.
RUN apt-get update && apt-get install -y libxmlsec1-dev pkg-config clang libclang-dev && rm -rf /var/lib/apt/lists/*

# Copy the source code
COPY . .

# Build the application
RUN cargo build --release

# Runtime stage
FROM debian:trixie-slim

# Install ca-certificates for HTTPS requests and curl for healthcheck
RUN apt-get update && apt-get install -y ca-certificates curl libxmlsec1-openssl && rm -rf /var/lib/apt/lists/*

# Create a non-root user
RUN useradd -ms /bin/bash ultrallm

# Copy the binary from the build stage
COPY --from=builder /usr/src/ultrallm/target/release/ultrallm /usr/local/bin/ultrallm

# Change ownership of the binary
RUN chown ultrallm:ultrallm /usr/local/bin/ultrallm

# Switch to the non-root user
USER ultrallm

# Set the working directory
WORKDIR /home/ultrallm

# Expose the default port
EXPOSE 4000

# Health check
HEALTHCHECK --interval=30s --timeout=10s --start-period=5s --retries=3 \
  CMD curl -f http://localhost:4000/health || exit 1

# Run the application
ENTRYPOINT ["ultrallm"]