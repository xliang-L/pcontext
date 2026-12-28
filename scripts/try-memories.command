#!/usr/bin/env bash
# The fictional album can be browsed without a model. Sending requires confirmation.
set -euo pipefail
cd "$(dirname "$0")"
if [[ -x ./pcontext ]]; then
  exec ./pcontext demo --memories "$@"
fi
exec ./demo.command --memories "$@"
