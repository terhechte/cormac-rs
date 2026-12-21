#!/bin/bash
# Sign the local Cormac bundle. Set NOTARIZE=true to also submit it to Apple.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec python3 -B "$root/scripts/mac_sign.py" "$@"
