#!/bin/bash

# Start the server in the background
cargo run -- --config example_config.yaml &
SERVER_PID=$!

# Wait a moment for the server to start
sleep 2

# Test the root endpoint
echo "Testing root endpoint:"
curl -s http://localhost:4000/
echo -e "\n"

# Test the health endpoint
echo "Testing health endpoint:"
curl -s http://localhost:4000/health
echo -e "\n"

# Test the metrics endpoint (should be empty initially)
echo "Testing metrics endpoint (initial):"
curl -s http://localhost:4000/metrics | jq '.'
echo -e "\n"

# Test the chat completions endpoint with OpenAI model (without auth - should fail)
echo "Testing chat completions endpoint with OpenAI model (without auth - should fail):"
curl -s -X POST http://localhost:4000/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{
    "model": "gpt-4o",
    "messages": [
      {
        "role": "user",
        "content": "Hello!"
      }
    ]
  }'
echo -e "\n"

# Test the chat completions endpoint with OpenAI model (with auth)
echo "Testing chat completions endpoint with OpenAI model (with auth):"
curl -s -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer sk-1234" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "gpt-4o",
    "messages": [
      {
        "role": "user",
        "content": "Hello!"
      }
    ]
  }' | jq '.'
echo -e "\n"

# Test the chat completions endpoint with Anthropic model (with auth)
echo "Testing chat completions endpoint with Anthropic model (with auth):"
curl -s -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer sk-1234" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "claude-3-sonnet",
    "messages": [
      {
        "role": "user",
        "content": "Hello!"
      }
    ]
  }' | jq '.'
echo -e "\n"

# Test the chat completions endpoint with invalid parameters (should fail validation)
echo "Testing chat completions endpoint with invalid parameters (should fail validation):"
curl -s -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer sk-1234" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "gpt-4o",
    "messages": [],
    "temperature": 3.0
  }' | jq '.'
echo -e "\n"

# Test the metrics endpoint (should show some data now)
echo "Testing metrics endpoint (after requests):"
curl -s http://localhost:4000/metrics | jq '.'
echo -e "\n"

# Kill the server
kill $SERVER_PID