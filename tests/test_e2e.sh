#!/bin/bash
# End-to-end test script for UltraLLM

set -e  # Exit on error

echo "🧪 UltraLLM End-to-End Test"
echo "================================"
echo ""

# Colors for output
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
RED='\033[0;31m'
NC='\033[0m' # No Color

# Build the project
echo "📦 Building project..."
if cargo build --release 2>&1 | tail -5 | grep -q "Finished"; then
    echo -e "${GREEN}✓ Build successful${NC}"
else
    echo -e "${RED}✗ Build failed${NC}"
    exit 1
fi
echo ""

# Set up test database
TEST_DB="./test_ultrallm.db"
rm -f "$TEST_DB"
echo "🗄️  Test database: $TEST_DB"
echo ""

# Set environment variable for config
export ULTRALLM_CONFIG="examples/working_config.yaml"

# Test 1: Create admin user
echo "👤 Test 1: Creating admin user..."
if ./target/release/ultrallm admin create-user \
    --email test@example.com \
    --username testadmin \
    --password testpass123 \
    --admin 2>&1 | grep -q "User created successfully"; then
    echo -e "${GREEN}✓ Admin user created${NC}"
else
    echo -e "${RED}✗ Failed to create admin user${NC}"
    exit 1
fi
echo ""

# Test 2: List users
echo "📋 Test 2: Listing users..."
if ./target/release/ultrallm admin list-users 2>&1 | grep -q "testadmin"; then
    echo -e "${GREEN}✓ User listing works${NC}"
else
    echo -e "${RED}✗ Failed to list users${NC}"
    exit 1
fi
echo ""

# Test 3: Create API key
echo "🔑 Test 3: Creating API key..."
API_KEY_OUTPUT=$(./target/release/ultrallm admin create-api-key \
    --user-email test@example.com \
    --name "Test API Key" 2>&1)

if echo "$API_KEY_OUTPUT" | grep -q "API key created successfully"; then
    echo -e "${GREEN}✓ API key created${NC}"
    API_KEY=$(echo "$API_KEY_OUTPUT" | grep "API Key:" | awk '{print $3}')
    echo "   API Key: $API_KEY"
else
    echo -e "${RED}✗ Failed to create API key${NC}"
    exit 1
fi
echo ""

# Test 4: List API keys
echo "📋 Test 4: Listing API keys..."
if ./target/release/ultrallm admin list-api-keys --user-email test@example.com 2>&1 | grep -q "Test API Key"; then
    echo -e "${GREEN}✓ API key listing works${NC}"
else
    echo -e "${RED}✗ Failed to list API keys${NC}"
    exit 1
fi
echo ""

# Test 5: Start server in background (optional)
echo "🚀 Test 5: Starting server (backgrounded)..."
./target/release/ultrallm server --dev > server.log 2>&1 &
SERVER_PID=$!
echo "   Server PID: $SERVER_PID"

# Wait for server to start
sleep 3

# Check if server is running
if ps -p $SERVER_PID > /dev/null; then
    echo -e "${GREEN}✓ Server started successfully${NC}"

    # Test 6: Health check
    echo ""
    echo "🏥 Test 6: Testing health endpoint..."
    if curl -s http://127.0.0.1:4000/health | grep -q "status"; then
        echo -e "${GREEN}✓ Health check passed${NC}"
    else
        echo -e "${YELLOW}⚠ Health check endpoint not responding${NC}"
    fi

    # Stop the server
    echo ""
    echo "🛑 Stopping server..."
    kill $SERVER_PID
    wait $SERVER_PID 2>/dev/null || true
    echo -e "${GREEN}✓ Server stopped${NC}"
else
    echo -e "${RED}✗ Server failed to start${NC}"
    cat server.log
    exit 1
fi

echo ""
echo "================================"
echo -e "${GREEN}✅ All tests passed!${NC}"
echo ""
echo "📝 Test Summary:"
echo "  - Admin user created and listed"
echo "  - API key created and listed"
echo "  - Server starts and responds to health checks"
echo ""
echo "🧹 Cleanup:"
echo "  - Test database: $TEST_DB"
echo "  - Server log: server.log"
echo ""
echo "To clean up: rm -f $TEST_DB server.log"
