#!/bin/bash
# Script to verify database migrations
set -e

echo "=== UltraLLM Database Migration Verification ==="
echo ""

# Check if ultrallm binary exists
if [ ! -f "./target/release/ultrallm" ]; then
    echo "❌ ultrallm binary not found. Run 'cargo build --release' first."
    exit 1
fi

# Clean up any existing test database
echo "🧹 Cleaning up existing test database..."
rm -f ./test_migrations.db

# Create a test configuration
echo "📝 Creating test configuration..."
cat > ./test_migration_config.yaml <<EOF
database:
  db_type: sqlite
  url: "sqlite:./test_migrations.db"
  pool:
    max_connections: 5
    min_connections: 1

server:
  host: "127.0.0.1"
  port: 4001

auth:
  jwt_secret: "test-secret"
  token_expiry: 3600

model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "test-key"
EOF

# Start server briefly to run migrations
echo "🚀 Starting server to run migrations..."
timeout 3s RUST_LOG=info ./target/release/ultrallm server --config ./test_migration_config.yaml 2>&1 | grep -i migration || true
echo ""

# Check if database was created
if [ -f "./test_migrations.db" ]; then
    echo "✅ Database file created successfully"
    DB_SIZE=$(stat -f%z "./test_migrations.db" 2>/dev/null || stat -c%s "./test_migrations.db" 2>/dev/null)
    echo "   Size: $DB_SIZE bytes"
else
    echo "❌ Database file not created"
    exit 1
fi

# Check database schema using SQLx CLI if available
if command -v sqlx &> /dev/null; then
    echo ""
    echo "📊 Checking database schema..."
    sqlite3 ./test_migrations.db ".schema" || echo "   (sqlite3 command not available)"
else
    echo ""
    echo "ℹ️  Install 'sqlite3' or 'sqlx-cli' to inspect database schema"
fi

# Clean up
echo ""
echo "🧹 Cleaning up test files..."
rm -f ./test_migrations.db ./test_migration_config.yaml

echo ""
echo "✅ Migration verification complete!"
echo ""
echo "Expected tables:"
echo "  - users"
echo "  - api_keys"
echo "  - request_logs"
echo "  - metrics_aggregates"
echo "  - budget_limits (new)"
echo "  - spend_records (new)"
echo "  - _migrations (tracking)"
