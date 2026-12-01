#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 || ! -x "$1" ]]; then
  echo "Usage: $0 /path/to/direct-0.2/tabref" >&2
  exit 2
fi

export TABREF_DIRECT_02="$(realpath "$1")"
export TABREF_LIVE=1 TABREF_RECORD_DIRECT_02=1
cd "$(dirname "$0")/.."
mkdir -p crates/tabref/tests/live_action_reuse/fixtures

env -u TABREF_NO_DAEMON cargo test --locked -p tabref --test live_action_reuse legacy_page:: -- --test-threads=1
TABREF_NO_DAEMON=1 cargo test --locked -p tabref --test live_action_reuse legacy_page:: -- --test-threads=1
