#!/bin/bash
# Pulls the latest code and rebuilds + reinstalls Island.
#   ./scripts/mac/update.sh
set -euo pipefail
cd "$(dirname "$0")/../.."
git pull --ff-only
exec ./scripts/mac/install.sh
