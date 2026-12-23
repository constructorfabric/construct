#!/usr/bin/env bash
# Test of the parts of scripts/install-mac.sh that need no Mac: which setup run counts as going, how the newest
# snapshot and the checksum are picked from what `gh` and a release list say, where the agent keeps its files. The
# script is loaded, not run, and `gh` is a stub, so nothing is downloaded and nothing is installed.
#
# usage: scripts/test-install-mac.sh
set -euo pipefail

script=$(cd "$(dirname "$0")" && pwd)/install-mac.sh
base=$(mktemp -d "${TMPDIR:-/tmp}/install-mac-test.XXXXXX")
trap 'rm -rf "$base"' EXIT

fail() {
  echo "FAIL: $*" >&2
  exit 1
}
ok() { echo "ok: $*"; }
expect() { # expect <what> <wanted> <got>
  [ "$2" = "$3" ] || fail "$1: wanted '$2', got '$3'"
  ok "$1"
}

# shellcheck source=./install-mac.sh
. "$script"

# --- where the agent keeps its files: XDG_DATA_HOME when it is an absolute path, else under the home
home="$base/home"
mkdir -p "$home"
expect 'data dir under the home' "$home/.local/share/construct" "$(HOME=$home XDG_DATA_HOME='' data_dir)"
expect 'data dir ignores a relative XDG_DATA_HOME' "$home/.local/share/construct" \
  "$(HOME=$home XDG_DATA_HOME=data data_dir)"
expect 'data dir follows an absolute XDG_DATA_HOME' "$base/xdg/construct" \
  "$(HOME=$home XDG_DATA_HOME=$base/xdg data_dir)"

# --- a setup run: only a step that the agent is working in counts as going
export HOME=$home XDG_DATA_HOME=$base/xdg
data="$XDG_DATA_HOME/construct"
mkdir -p "$data"

expect 'no run kept: no step' '' "$(setup_step)"
setup_running && fail 'no run kept counted as going'
ok 'no run kept is not going'

run() { # run <what the file holds> <contents of setup-run.json> <going|not going>
  printf '%s' "$2" >"$data/setup-run.json"
  if setup_running; then got='going'; else got='not going'; fi
  expect "setup run $1" "$3" "$got"
}
for step in idle 'done' failed cancelled; do
  run "at step $step" "{\"step\":\"$step\",\"sessions\":3,\"error\":null}" 'not going'
done
for step in writing_files reading_and_building; do
  run "at step $step" "{\"step\":\"$step\",\"sessions\":3,\"error\":null}" 'going'
done
# the file as a person would format it, over several lines
run 'formatted over lines, reading' "$(printf '{\n  "step": "reading_and_building",\n  "sessions": 3\n}\n')" 'going'
run 'formatted over lines, done' "$(printf '{\n  "step": "done",\n  "sessions": 3\n}\n')" 'not going'
# a file this cannot read counts as going: it is better to refuse than to cancel a run
run 'empty file' '' 'going'
run 'not json' 'not json' 'going'
run 'without a step' '{"sessions":3}' 'going'
run 'at a step nobody knows' '{"step":"a-step-nobody-knows"}' 'going'
rm -f "$data/setup-run.json"

# --- the newest snapshot: by time, among tags named snapshot-…, whatever order `gh` lists them in
mkdir -p "$base/bin"
cat >"$base/bin/gh" <<'SH'
#!/usr/bin/env bash
# a stub of `gh release list --repo R --limit N --json tagName,createdAt --jq FILTER`
[ "$1 $2" = 'release list' ] || { echo "stub gh: unexpected $*" >&2; exit 2; }
printf '%s\n' "$STUB_RELEASES"
SH
chmod +x "$base/bin/gh"
# the stub prints what `--jq '.[] | [.createdAt, .tagName] | @tsv'` would: the time, a tab, the tag
tab=$(printf '\t')
releases() { # one "<time> <tag>" argument per release
  local out='' line
  for line in "$@"; do out+="${line% *}${tab}${line#* }"$'\n'; done
  printf '%s' "${out%$'\n'}"
}
snapshot() { PATH="$base/bin:$PATH" STUB_RELEASES="$(releases "$@")" newest_snapshot some/repo; }

expect 'newest snapshot among several' snapshot-bbb2222 \
  "$(snapshot '2026-12-01T10:00:00Z snapshot-aaa1111' '2026-12-03T10:00:00Z snapshot-bbb2222' '2026-12-02T10:00:00Z snapshot-ccc3333')"
expect 'newest snapshot, oldest listed last' snapshot-ccc3333 \
  "$(snapshot '2026-12-05T10:00:00Z snapshot-ccc3333' '2026-12-01T10:00:00Z snapshot-aaa1111')"
expect 'a newer release that is not a snapshot is skipped' snapshot-aaa1111 \
  "$(snapshot '2026-12-06T10:00:00Z v1.2.0' '2026-12-01T10:00:00Z snapshot-aaa1111' '2026-12-04T10:00:00Z nightly-snapshot-x')"
expect 'no snapshot: nothing' '' "$(snapshot '2026-12-06T10:00:00Z v1.2.0')"
expect 'no release: nothing' '' "$(PATH="$base/bin:$PATH" STUB_RELEASES='' newest_snapshot some/repo)"

# --- the checksum of the Apple Silicon disk image: the list names the file with a space, the asset has a dot
sums="$base/SHA256SUMS"
a=$(printf 'a%.0s' $(seq 1 64))
b=$(printf 'b%.0s' $(seq 1 64))
printf '%s  %s\n%s  %s\n' "$a" 'Construct Browser-1.0.0-arm64.dmg' "$b" 'construct-browser_1.0.0_amd64.deb' >"$sums"
expect 'checksum of a disk image named with a space' "$a" "$(listed_checksum "$sums")"
printf '%s  %s\n%s  %s\n' "$b" 'construct-browser_1.0.0_amd64.deb' "$a" 'Construct.Browser-1.0.0-arm64.dmg' >"$sums"
expect 'checksum of a disk image named with a dot, listed second' "$a" "$(listed_checksum "$sums")"
printf '%s  %s\n%s  %s\n' "$b" 'construct-browser_1.0.0_amd64.deb' "$a" 'Construct-1.0.0-arm64.dmg' >"$sums"
expect 'checksum of a disk image of the renamed app' "$a" "$(listed_checksum "$sums")"
printf '%s  %s\n' "$b" 'construct-browser_1.0.0_amd64.deb' >"$sums"
expect 'no disk image listed: no checksum' '' "$(listed_checksum "$sums")"

# --- a number of the agent's `status` answer
status='{"status":"running","pid":4242,"uptime":17,"service":"registered","screen":{"grants":["accessibility"]}}'
expect 'pid from a status answer' 4242 "$(status_number "$status" pid)"
expect 'a key that is not there: nothing' '' "$(status_number "$status" port)"
expect 'a key that is not a number: nothing' '' "$(status_number "$status" status)"

# --- the help text is the head of the script, and `--help` asks for nothing else
help=$(usage)
case "$help" in
  'usage: scripts/install-mac.sh'*'PATH.dmg'*) ok 'usage names the options' ;;
  *) fail "usage prints: $help" ;;
esac
"$script" --help >/dev/null || fail '--help failed'
ok '--help exits cleanly'
if "$script" --no-such-option >/dev/null 2>&1; then fail 'an unknown option was accepted'; fi
ok 'an unknown option is refused'
if "$script" --tag snapshot-x some.dmg >/dev/null 2>&1; then fail 'a tag and a disk image were both accepted'; fi
ok 'a tag together with a disk image is refused'

# --- the rename: which name the disk image holds, and that installing either one replaces the other
image="$base/image"
mkdir -p "$image/Construct.app"
expect 'a disk image of the app' 'Construct' "$(name_on_image "$image")"
mv "$image/Construct.app" "$image/Construct Browser.app"
expect 'a disk image made before the rename' 'Construct Browser' "$(name_on_image "$image")"
expect 'the app replaces the old name' 'Construct Browser' "$(other_name Construct)"
expect 'an older release replaces the new name' 'Construct' "$(other_name 'Construct Browser')"

# the agent that ran before is the one of either app
expect 'the agent of the app being replaced' 11 \
  "$(agent_pid() { [ "$1" = dest ] && echo 11 || echo 22; }; running_agent dest other)"
expect 'else the agent of the other name' 22 \
  "$(agent_pid() { [ "$1" = dest ] || echo 22; }; running_agent dest other)"

# `stop_app` is stubbed: it writes down what it was asked to stop
stopped="$base/stopped"
stop_app() { printf '%s\n' "${1##*/}" >>"$stopped"; }
# replace <directory> <apps that are there>...: installs a staged Construct.app over them
replace() {
  local dir=$1 there
  shift
  mkdir -p "$dir/apps" "$dir/keep" "$dir/staged/Construct.app"
  echo new >"$dir/staged/Construct.app/version"
  for there in "$@"; do
    mkdir -p "$dir/apps/$there.app"
    echo old >"$dir/apps/$there.app/version"
  done
  : >"$stopped"
  replace_app "$dir/staged/Construct.app" "$dir/apps/Construct.app" "$dir/apps/Construct Browser.app" "$dir/keep"
}
replace "$base/upgrade" 'Construct Browser'
expect 'an upgrade stops both apps' $'Construct Browser.app\nConstruct.app' "$(cat "$stopped")"
expect 'an upgrade leaves only the new app' 'Construct.app' "$(ls "$base/upgrade/apps")"
expect 'the new app is in place' new "$(cat "$base/upgrade/apps/Construct.app/version")"
replace "$base/both" 'Construct' 'Construct Browser'
expect 'with both apps there, only the new one stays' 'Construct.app' "$(ls "$base/both/apps")"
expect 'the previous app is kept aside' old "$(cat "$base/both/keep/previous.app/version")"

# a staged app that cannot be moved leaves what was there
mkdir -p "$base/broken/apps/Construct.app" "$base/broken/apps/Construct Browser.app" "$base/broken/keep"
if (replace_app "$base/broken/missing.app" "$base/broken/apps/Construct.app" \
  "$base/broken/apps/Construct Browser.app" "$base/broken/keep") >/dev/null 2>&1; then
  fail 'a missing staged app was installed'
fi
expect 'a failed install keeps both apps' $'Construct Browser.app\nConstruct.app' \
  "$(ls "$base/broken/apps" | LC_ALL=C sort)"

echo 'all passed'
