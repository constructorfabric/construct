#!/usr/bin/env bash
# Sorts the paths a pull request changes, one a line on stdin, into the parts of the CI that test
# them, and prints a `part=true` or `part=false` line for each part, for $GITHUB_OUTPUT. With
# --all, every part is true: a push to main tests everything.
#
#   rust      the Rust workspace: the Rust jobs, the release agent and the end-to-end tests
#   app       the desktop app: its checks, the release agent and the end-to-end tests
#   scripts   the shell scripts that have tests of their own
#   passkeys  the native passkeys module, built on macOS
#
# A path no rule knows may touch any part, so it turns on every part: a new folder is tested
# until a rule says what it touches.
set -euo pipefail

rust=false app=false scripts=false passkeys=false
every_part() { rust=true app=true scripts=true passkeys=true; }

if [[ "${1:-}" == --all ]]; then
  every_part
else
  while IFS= read -r path; do
    case "$path" in
      '') ;;
      # Checked by workflows of their own, or only by pre-commit and cfs validate, which always run.
      docs/* | mobile/* | .cf-studio/* | README.md | AGENTS.md | CLAUDE.md) ;;
      .github/workflows/mobile.yml | .github/workflows/mobile-release.yml) ;;
      .github/workflows/release.yml | .github/workflows/feedback-server-image.yml) ;;
      .github/workflows/memory-check.yml | .github/workflows/retry-unstarted-mac-jobs.yml) ;;
      app/native/* | app/package.json | app/pnpm-lock.yaml | app/pnpm-workspace.yaml) app=true passkeys=true ;;
      app/*) app=true ;;
      # Built into the agent (pgvector) and bundled with the agent and the app (the tools).
      scripts/build-pgvector.sh) rust=true ;;
      tools/*) rust=true app=true ;;
      # Tested by the job that runs this script, on every pull request.
      scripts/retry-unstarted-mac-jobs.sh | scripts/test-retry-unstarted-mac-jobs.sh) ;;
      scripts/*) scripts=true ;;
      agent/* | chat-bridge/* | chat-core/* | connectors/* | feedback-server/* | phone-pairing/*) rust=true ;;
      Cargo.toml | Cargo.lock | rust-toolchain.toml | clippy.toml | rustfmt.toml | .cargo/*) rust=true ;;
      *) every_part ;;
    esac
  done
fi

printf 'rust=%s\napp=%s\nscripts=%s\npasskeys=%s\n' "$rust" "$app" "$scripts" "$passkeys"
