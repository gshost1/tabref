#!/usr/bin/env bash
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$repo"
target=${CARGO_TARGET_DIR:-target}
cargo build --locked -p tabref --target-dir "$target"

actual=$(mktemp -d)
trap 'rm -rf -- "$actual"' EXIT
bash scripts/golden-run.sh "$target/debug/tabref" "$actual"
diff -ru crates/tabref/tests/golden/0.2.1/ "$actual"
