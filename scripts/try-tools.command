#!/usr/bin/env bash
# No model is invoked until the user clicks Send and preview.
set -euo pipefail
cd "$(dirname "$0")"
if [[ -x ./pcontext ]]; then
  exec ./pcontext demo --with-tools "$@"
fi
exec ./demo.command --with-tools "$@"
