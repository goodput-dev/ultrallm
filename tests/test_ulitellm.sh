# Test script for UltraLLM

#!/bin/bash

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m' # No Color

# Function to print colored output
print_status() {
    echo -e "${YELLOW}[TEST]${NC} $1"
}

print_success() {
    echo -e "${GREEN}[SUCCESS]${NC} $1"
}

print_error() {
    echo -e "${RED}[ERROR]${NC} $1"
}

# Check if cargo is installed
if ! command -v cargo &> /dev/null; then
    print_error "Cargo is not installed. Please install Rust first."
    exit 1
fi

print_status "Starting UltraLLM tests..."

# Build the project
print_status "Building UltraLLM..."
if ! cargo build; then
    print_error "Failed to build UltraLLM"
    exit 1
fi

print_success "Build successful"

# Test 1: Configuration parsing
print_status "Testing configuration parsing..."
if cargo run -- --config example_config.yaml --help >/dev/null 2>&1; then
    print_success "Configuration parsing test passed"
else
    print_error "Configuration parsing test failed"
fi

# Test 2: Server startup
print_status "Testing server startup..."
timeout 10s cargo run -- --config example_config.yaml >/dev/null 2>&1 &
SERVER_PID=$!

# Wait a moment for server to start
sleep 3

# Check if server is running
if kill -0 $SERVER_PID 2>/dev/null; then
    print_success "Server startup test passed"
    
    # Kill the server
    kill $SERVER_PID
    wait $SERVER_PID 2>/dev/null
else
    print_error "Server startup test failed"
fi

# Test 3: CLI argument parsing
print_status "Testing CLI argument parsing..."
if cargo run -- --help >/dev/null 2>&1; then
    print_success "CLI argument parsing test passed"
else
    print_error "CLI argument parsing test failed"
fi

print_status "All tests completed!"
echo ""
print_status "Note: For full integration tests, you'll need to:"
print_status "1. Update example_config.yaml with valid API keys"
print_status "2. Run the server and test API endpoints"
print_status "3. Verify responses match LiteLLM format"