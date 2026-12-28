#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
if [[ -x ./pcontext ]]; then
  exec ./pcontext demo "$@"
fi
if [[ -x ../target/release/pcontext ]]; then
  exec ../target/release/pcontext demo "$@"
fi
echo "Build the CLI first with ./scripts/build.sh" >&2
exit 1
