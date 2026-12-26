#!/bin/bash
# Bump the project version consistently across all files.
# Usage: scripts/bump-version.sh 0.6.5

set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "Usage: scripts/bump-version.sh <new-version>"
  echo "Example: scripts/bump-version.sh 0.6.5"
  exit 1
fi

NEW_VERSION="$1"

# Validate semver-like format
if ! [[ "$NEW_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Error: version must be in semver format (e.g., 0.6.5)"
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$SCRIPT_DIR"

echo "Bumping version to $NEW_VERSION..."

# Update Cargo.toml
echo "  → Cargo.toml"
sed -i.bak "s/^version = \"[^\"]*\"/version = \"$NEW_VERSION\"/" Cargo.toml
rm -f Cargo.toml.bak

# Update package.json
echo "  → package.json"
sed -i.bak "s/\"version\": \"[^\"]*\"/\"version\": \"$NEW_VERSION\"/" package.json
rm -f package.json.bak

# Update tauri.conf.json
echo "  → tauri.conf.json"
sed -i.bak "s/\"version\": \"[^\"]*\"/\"version\": \"$NEW_VERSION\"/" tauri.conf.json
rm -f tauri.conf.json.bak

# Update README.md download URLs and version compatibility table
echo "  → README.md"
sed -i.bak -E "s/gui-v[0-9]+\.[0-9]+\.[0-9]+/gui-v$NEW_VERSION/g" README.md docs/gui/INSTALL.md
sed -i.bak -E "s/toMarkdown\.Viewer_[0-9]+\.[0-9]+\.[0-9]+/toMarkdown.Viewer_$NEW_VERSION/g" README.md
# Add the new version above the newest one in the compatibility table
if ! grep -q "^| $NEW_VERSION " README.md; then
  awk -v row="| $NEW_VERSION  | ≥0.1.0        |" '!done && /^\| [0-9.]+ +\| ≥/ { print row; done = 1 } { print }' README.md > README.md.new
  cat README.md.new > README.md
  rm -f README.md.new
fi
rm -f README.md.bak docs/gui/INSTALL.md.bak

# Sync package-lock.json with the new version
echo "  → package-lock.json (via npm install --package-lock-only)"
npm install --package-lock-only >/dev/null 2>&1

echo ""
echo "✓ Version bumped to $NEW_VERSION"
echo ""
echo "Next steps:"
echo "  1. Review the changes: git diff"
echo "  2. Run tests: cargo test -p to_markdown_gui"
echo "  3. Build to update Cargo.lock: cargo build"
echo "  4. Commit: git add -A && git commit -m 'chore: bump version to $NEW_VERSION'"
echo "  5. Tag: git tag gui-v$NEW_VERSION && git push origin main && git push origin gui-v$NEW_VERSION"
