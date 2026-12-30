#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../app"
pnpm install --frozen-lockfile
# Electron has no install script that would download its program.
node node_modules/electron/install.js
