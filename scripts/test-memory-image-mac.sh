#!/bin/bash
# Test a disposable image with Construct's bundled PostgreSQL. No live data or Keychain items.
set -euo pipefail
umask 077
bin=${1:-"$HOME/.local/share/construct/postgres-bin/16.15.1/bin"}
test -x "$bin/initdb"
tmp=$(mktemp -d /private/tmp/construct-image.XXXXXXXX)
mount="$tmp/memory"
image="$tmp/test.sparsebundle"
key=$(openssl rand -hex 32)
cleanup() {
  if [[ -f "$mount/db/postmaster.pid" ]]; then
    "$bin/pg_ctl" -D "$mount/db" -m immediate stop || return
  fi
  if [[ -d "$mount" ]] && diskutil info "$mount" | grep -Fq "$mount"; then
    hdiutil detach "$mount" || return
  fi
  rm -rf "$tmp"
}
trap cleanup EXIT
attach() {
  printf '%s' "$key" | hdiutil attach -stdinpass -nobrowse -noautoopen -mountpoint "$mount" "$image"
}
start_database() {
  "$bin/pg_ctl" -D "$mount/db" -o "-k $tmp -h ''" -l "$mount/server.log" -w start
}
printf '%s' "$key" | hdiutil create -size 1g -fs APFS -volname Memory -type SPARSEBUNDLE -encryption AES-256 -stdinpass "$image"
attach
"$bin/initdb" -D "$mount/db" --no-locale -A trust >/dev/null
start_database
"$bin/psql" -h "$tmp" -d postgres -v ON_ERROR_STOP=1 -c "CREATE EXTENSION vector; CREATE TABLE memory AS SELECT 'construct-test-plaintext-4572' AS value;"
"$bin/pg_ctl" -D "$mount/db" -m immediate stop
hdiutil detach "$mount"
if LC_ALL=C grep -a -R -q construct-test-plaintext-4572 "$image"; then exit 1; fi
if printf '%s' wrong | hdiutil attach -stdinpass -mountpoint "$mount" "$image"; then exit 1; fi
attach
start_database
"$bin/psql" -h "$tmp" -d postgres -Atc 'SELECT value FROM memory' | grep -x construct-test-plaintext-4572
"$bin/pg_ctl" -D "$mount/db" -m fast stop
hdiutil detach "$mount"
