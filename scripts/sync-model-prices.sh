#!/bin/sh
# Refresh data/model_prices_and_context_window.json from LiteLLM's MIT-licensed
# model cost map and record the pinned commit in data/README.md.
#
# Usage: scripts/sync-model-prices.sh [REF]
#   REF is a branch, tag or commit SHA of github.com/BerriAI/litellm (default: main).
#   The script resolves REF to a commit SHA so the import is always pinned.
#
# Needs: curl, python3 (JSON validation only). Set GITHUB_TOKEN to avoid API rate limits.
set -eu

REPO="BerriAI/litellm"
FILE="model_prices_and_context_window.json"
REF="${1:-main}"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="$ROOT/data/$FILE"
README="$ROOT/data/README.md"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT INT TERM

auth_header=""
if [ -n "${GITHUB_TOKEN:-}" ]; then
    auth_header="Authorization: Bearer $GITHUB_TOKEN"
fi

api() {
    if [ -n "$auth_header" ]; then
        curl -fsSL -H "Accept: application/vnd.github+json" -H "$auth_header" "$1"
    else
        curl -fsSL -H "Accept: application/vnd.github+json" "$1"
    fi
}

# Resolve REF to a commit SHA and its commit date.
api "https://api.github.com/repos/$REPO/commits/$REF" > "$TMP/commit.json"
SHA="$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["sha"])' "$TMP/commit.json")"
DATE="$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["commit"]["committer"]["date"])' "$TMP/commit.json")"

case "$SHA" in
    *[!0-9a-f]*|"") echo "error: could not resolve $REF to a commit SHA" >&2; exit 1 ;;
esac

# The file must sit outside LiteLLM's non-MIT enterprise/ directory: it is at the repo root.
curl -fsSL -o "$TMP/$FILE" "https://raw.githubusercontent.com/$REPO/$SHA/$FILE"

# Validate: parses as a JSON object and has the entries the tests rely on.
python3 -I - "$TMP/$FILE" <<'EOF'
import json, sys
with open(sys.argv[1]) as f:
    data = json.load(f)
if not isinstance(data, dict):
    sys.exit("error: map is not a JSON object")
for key in ("gpt-4o", "text-embedding-3-small", "whisper-1"):
    entry = data.get(key)
    if not isinstance(entry, dict) or "litellm_provider" not in entry:
        sys.exit(f"error: map has no usable entry for {key}")
if not isinstance(data["gpt-4o"].get("input_cost_per_token"), (int, float)):
    sys.exit("error: gpt-4o has no numeric input_cost_per_token")
print(f"ok: {len(data)} entries")
EOF

mv "$TMP/$FILE" "$DEST"

# Update the pinned SHA and date in data/README.md (lines "- Commit: `...`" and "- Commit date: ...").
sed -e "s|^- Commit: \`[0-9a-f]*\`|- Commit: \`$SHA\`|" \
    -e "s|^- Commit date: .*|- Commit date: $DATE|" \
    -e "s|/blob/[0-9a-f]\{40\}/$FILE|/blob/$SHA/$FILE|" \
    "$README" > "$TMP/README.md"
mv "$TMP/README.md" "$README"

echo "Pinned $REPO@$SHA ($DATE) -> data/$FILE"
