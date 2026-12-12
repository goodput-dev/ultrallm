#!/bin/bash
# Test script for UltraLLM streaming support
#
# This script demonstrates how to test the streaming functionality
# with a real OpenAI API key.

set -e

echo "=== UltraLLM Streaming Test ==="
echo

# Check if OPENAI_API_KEY is set
if [ -z "$OPENAI_API_KEY" ]; then
    echo "❌ ERROR: OPENAI_API_KEY environment variable not set"
    echo "Please set it with: export OPENAI_API_KEY='sk-...'"
    exit 1
fi

# Start the server in background
echo "Starting UltraLLM server..."
./target/release/ultrallm server --dev &
SERVER_PID=$!

# Wait for server to start
echo "Waiting for server to start..."
sleep 3

# Test streaming chat completion
echo
echo "Testing streaming chat completion..."
echo
curl -s -X POST http://localhost:4000/v1/chat/completions \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer sk-master-key-for-admin" \
  -d '{
    "model": "gpt-3.5-turbo",
    "messages": [
      {"role": "user", "content": "Count from 1 to 5, slowly"}
    ],
    "stream": true
  }'

echo
echo
echo "=== Test Complete ==="

# Cleanup
kill $SERVER_PID 2>/dev/null || true
wait $SERVER_PID 2>/dev/null || true
echo "Server stopped"
