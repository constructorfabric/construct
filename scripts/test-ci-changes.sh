#!/usr/bin/env bash
# Tests scripts/ci-changes.sh: which parts of the CI a pull request's changed paths turn on.
set -euo pipefail

sort_paths="$(dirname "$0")/ci-changes.sh"
failures=0

# expect "<paths, one a line>" "<the parts that are true, in rust app scripts passkeys order>"
expect() {
  local got
  got=$(printf '%s\n' "$1" | "$sort_paths" | awk -F= '$2 == "true" { printf "%s%s", sep, $1; sep = " " }')
  if [[ "$got" != "$2" ]]; then
    printf 'for:\n%s\nexpected: [%s]\ngot:      [%s]\n\n' "$1" "$2" "$got"
    failures=$((failures + 1))
  fi
}

expect 'agent/src/phone/sync.rs' 'rust'
expect 'Cargo.lock' 'rust'
expect 'feedback-server/Dockerfile' 'rust'
expect 'scripts/build-pgvector.sh' 'rust'
expect 'app/src/main.ts' 'app'
expect 'app/package-lock.json' 'app passkeys'
expect 'app/native/passkeys.mm' 'app passkeys'
expect 'tools/desktop.json' 'rust app'
expect 'scripts/install-mac.sh' 'scripts'
expect 'docs/design.md' ''
expect 'mobile/iosApp/App.swift' ''
expect '.github/workflows/release.yml' ''
expect '.github/workflows/memory-check.yml' ''
expect '.github/workflows/retry-unstarted-mac-jobs.yml' ''
expect 'scripts/retry-unstarted-mac-jobs.sh' ''
expect 'README.md' ''
expect "$(printf 'app/src/main.ts\nagent/src/lib.rs\ndocs/a.md')" 'rust app'
expect '.github/workflows/ci.yml' 'rust app scripts passkeys'
expect 'a-new-folder/file' 'rust app scripts passkeys'
expect 'Makefile' 'rust app scripts passkeys'
expect '' ''

got=$("$sort_paths" --all </dev/null | tr '\n' ' ')
if [[ "$got" != 'rust=true app=true scripts=true passkeys=true ' ]]; then
  printf -- '--all gave: %s\n' "$got"
  failures=$((failures + 1))
fi

if ((failures > 0)); then
  printf '%d case(s) failed\n' "$failures"
  exit 1
fi
echo 'ci-changes: every case passed'
