#!/usr/bin/env bash
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$repo"
worktree="$repo/target/golden-v0.2.1"
output="$repo/crates/tabref/tests/golden/0.2.1"
expected_commit=3cb74a64fa9fcbd494cec3ce940738938fa08634
if ! tag_commit=$(git rev-parse --verify 'v0.2.1^{commit}') || [[ "$tag_commit" != "$expected_commit" ]]; then
  echo "v0.2.1 must point to $expected_commit (found ${tag_commit:-no commit})" >&2
  exit 1
fi

if [[ ! -e "$worktree/.git" ]]; then
  git worktree add --detach "$worktree" "$tag_commit"
fi
if [[ $(git -C "$worktree" rev-parse HEAD) != "$tag_commit" ]] ||
   [[ -n $(git -C "$worktree" status --porcelain --untracked-files=all) ]]; then
  echo "$worktree must be an unmodified v0.2.1 worktree" >&2
  exit 1
fi

target="$worktree/target"
cargo build --locked -p tabref --manifest-path "$worktree/Cargo.toml" --target-dir "$target"

captured=$(mktemp -d)
trap 'rm -rf -- "$captured"' EXIT
GOLDEN_EXTRA_ARGS='' bash scripts/golden-run.sh "$target/debug/tabref" "$captured"
mkdir -p -- "$output"
find "$output" -maxdepth 1 -type f -name '*.txt' -delete
cp -- "$captured"/*.txt "$output/"
