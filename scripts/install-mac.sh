#!/usr/bin/env bash
# Installs Construct on an Apple Silicon Mac from a disk image: the newest snapshot release of this
# repository (the default), a given release, or a .dmg on this Mac. It replaces the app as a whole, gives the app
# and its agent the signature identity that macOS keeps its permissions and keychain access under, and starts the app.
#
# usage: scripts/install-mac.sh [--tag TAG] [--force] [--no-open] [PATH.dmg]
#
#   --tag TAG   install this release instead of the newest snapshot (a snapshot's tag is `snapshot-<commit>`)
#   --force     install although a setup run is going; restarting the agent cancels that run
#   --no-open   do not start the app afterwards
#   PATH.dmg    install this disk image, for example one built with `pnpm run make`; nothing is downloaded
#
# Downloading needs the GitHub CLI (`gh`), signed in. CONSTRUCT_REPO names another repository than the default.
#
# Why it signs: the designated requirement of an ad hoc signature is, by default, the hash of that one build. macOS
# keeps the grants of Accessibility and Automation, and the keychain access of "Construct Safe Storage",
# under that requirement, so every update lost them or asked again. The app gets the requirement
# `identifier "cf.construct.browser"` and the agent `identifier "cf.construct.agent"`, which stay the same from build
# to build. The build signs them so already; this fixes a disk image made before that, and does nothing to one that
# holds the requirement. A build signed with a Developer ID is left as it is: its requirement names the team.
set -euo pipefail

app_name='Construct'
previous_name='Construct Browser'
app_identifier='cf.construct.browser'
agent_identifier='cf.construct.agent'
apps_dir=/Applications
dest="$apps_dir/$app_name.app"
agent_path='Contents/Resources/construct-agent'
default_repo='constructorfabric/construct'

say() { printf '%s\n' "$*"; }
die() {
  printf 'install-mac: %s\n' "$*" >&2
  exit 1
}

usage() {
  sed -n '/^# usage:/,/^# Downloading/p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

# The first number after a key of the agent's `status` answer; empty when the key is not there.
status_number() {
  sed -n "s/.*\"$2\":\([0-9][0-9]*\).*/\1/p" <<<"$1"
}

# The folder the agent keeps its files in, as the agent decides it.
data_dir() {
  case "${XDG_DATA_HOME:-}" in
    /*) printf '%s/construct\n' "$XDG_DATA_HOME" ;;
    *) printf '%s/.local/share/construct\n' "$HOME" ;;
  esac
}

# Where the last setup run is: a word such as `done` or `writing_files`; empty when the agent kept no run, and
# `unknown` for a file this cannot read.
setup_step() {
  local file step
  file="$(data_dir)/setup-run.json"
  [ -f "$file" ] || return 0
  step=$(tr -d '\n' <"$file" | sed -n 's/^[[:space:]]*{[[:space:]]*"step"[[:space:]]*:[[:space:]]*"\([a-z_]*\)".*/\1/p')
  printf '%s\n' "${step:-unknown}"
}

# Whether a run is going, which restarting the agent would cancel. A file this cannot read counts as going.
setup_running() {
  case "$(setup_step)" in
    '' | idle | done | failed | cancelled) return 1 ;;
    *) return 0 ;;
  esac
}

# The newest snapshot release of a repository. `gh` prints one line per release, its time first.
newest_snapshot() {
  gh release list --repo "$1" --limit 100 --json tagName,createdAt --jq '.[] | [.createdAt, .tagName] | @tsv' \
    | awk -F'\t' '$2 ~ /^snapshot-/ && $1 > newest { newest = $1; tag = $2 } END { print tag }'
}

# Match by suffix so checksums from before the rename still work.
listed_checksum() {
  awk '$NF ~ /-arm64\.dmg$/ { print $1; exit }' "$1"
}

# Whether the code holds `identifier "<id>"` as its designated requirement. `codesign -d -r-` prints a requirement
# that it made up, such as the hash of an ad hoc build, after a `# `, so only a requirement that was set matches.
# The output is read into a variable first: `grep -q` stops at its first match, and a writer of a pipe that is
# still writing then dies of SIGPIPE, which `pipefail` turns into a failure.
has_requirement() {
  local out
  out=$(codesign -d -r- "$1" 2>&1) || true
  grep -Fxq "designated => identifier \"$2\"" <<<"$out"
}

is_ad_hoc() {
  local out
  out=$(codesign -dv "$1" 2>&1) || true
  grep -Fxq 'Signature=adhoc' <<<"$out"
}

# Signs the code ad hoc under a fixed identifier and requirement, and keeps the entitlements and the flags it had.
sign() {
  codesign --force --sign - --identifier "$2" -r="designated => identifier \"$2\"" \
    --preserve-metadata=entitlements,flags "$1"
}

# Whether two copies of a program are the same program, whatever they are signed with.
same_program() {
  local copies
  copies=$(mktemp -d "$work/compare.XXXXXX")
  cp "$1" "$copies/a"
  cp "$2" "$copies/b"
  codesign --remove-signature "$copies/a" "$copies/b" 2>/dev/null || true
  cmp -s "$copies/a" "$copies/b"
}

# Check both paths before stopping anything. A different app could already have the shorter name.
check_bundle() {
  local identifier
  identifier=$(plutil -extract CFBundleIdentifier raw "$1/Contents/Info.plist" 2>/dev/null) || identifier=''
  [ ! -L "$1" ] && [ "$identifier" = "$app_identifier" ] || die "$1 is not a $app_name installation"
}

# The process id the agent reports, empty when it does not answer.
agent_pid() {
  local out
  out=$("$1/$agent_path" status 2>/dev/null) || return 0
  status_number "$out" pid
}

# The volume leaves before its folder is removed, and `rmdir` leaves a folder that is still a volume.
cleanup() {
  if [ -n "${mounted:-}" ]; then
    hdiutil detach -quiet "$mounted" 2>/dev/null || true
    rmdir "$mounted" 2>/dev/null || true
  fi
  if [ -n "${work:-}" ]; then rm -rf "$work"; fi
  if [ -n "${stage:-}" ]; then rm -rf "$stage"; fi
}

# Quits the app and stops the agent, which launchd would start again. The app is asked to quit, so that it can end a
# phone pairing that is going; the request runs in the background, because macOS can hold it for minutes at a
# question that nobody answers (whether this shell may control the app), and the app is stopped after 20 seconds
# whatever came of it.
stop_app() {
  local bundle="${1%.app}[.]app"
  if pgrep -f "^$bundle/Contents/MacOS/" >/dev/null; then
    osascript -e "tell application id \"$app_identifier\" to quit" >/dev/null 2>&1 &
    local asking=$!
    for _ in $(seq 1 40); do
      pgrep -f "^$bundle/Contents/MacOS/" >/dev/null || break
      sleep 0.5
    done
    kill "$asking" 2>/dev/null || true
    wait "$asking" 2>/dev/null || true
    pkill -f "^$bundle/Contents/MacOS/" 2>/dev/null || true
  fi
  launchctl bootout "gui/$(id -u)/$agent_identifier" 2>/dev/null || true
  pkill -f "^$bundle/$agent_path" 2>/dev/null || true
  for _ in $(seq 1 20); do
    pgrep -f "^$bundle/$agent_path" >/dev/null || return 0
    sleep 0.5
  done
  die 'the old agent did not stop'
}

main() {
  local tag='' force=0 open_app=1 dmg='' repo="${CONSTRUCT_REPO:-$default_repo}"
  while [ $# -gt 0 ]; do
    case "$1" in
      --tag)
        [ $# -ge 2 ] || die '--tag needs a release tag'
        tag=$2
        shift 2
        ;;
      --force) force=1 && shift ;;
      --no-open) open_app=0 && shift ;;
      -h | --help)
        usage
        exit 0
        ;;
      -*) die "unknown option $1 (see --help)" ;;
      *)
        [ -z "$dmg" ] || die 'give one disk image'
        dmg=$1
        shift
        ;;
    esac
  done
  [ -z "$tag" ] || [ -z "$dmg" ] || die 'give a release or a disk image, not both'
  [ "$(uname -s)" = Darwin ] || die 'this installs the macOS app; on Linux install the .deb'
  [ "$(sysctl -in hw.optional.arm64 2>/dev/null || true)" = 1 ] || die 'the app is built for Apple Silicon only'

  # Before anything is touched: restarting the agent cancels a setup run.
  if setup_running; then
    [ "$force" = 1 ] || die "a setup run is going (step $(setup_step)), and restarting the agent would cancel it; wait for it to end, or run again with --force"
    say "A setup run is going (step $(setup_step)); --force is given, so it is cancelled."
  fi
  [ -w "$apps_dir" ] || die "$apps_dir is not writable for this user"

  work=$(mktemp -d "${TMPDIR:-/tmp}/construct-install.XXXXXX")
  trap cleanup EXIT

  if [ -z "$dmg" ]; then
    command -v gh >/dev/null || die 'downloading a release needs the GitHub CLI (gh); install it, or pass a .dmg'
    if [ -z "$tag" ]; then
      tag=$(newest_snapshot "$repo")
      [ -n "$tag" ] || die "$repo has no snapshot release"
    fi
    say "Downloading $tag from $repo"
    mkdir "$work/download"
    gh release download "$tag" --repo "$repo" --pattern '*.dmg' --pattern SHA256SUMS --dir "$work/download" >/dev/null
    local files=("$work"/download/*.dmg)
    [ ${#files[@]} -eq 1 ] && [ -f "${files[0]}" ] || die "release $tag has no single .dmg"
    dmg=${files[0]}
    local listed actual
    listed=$(listed_checksum "$work/download/SHA256SUMS")
    actual=$(shasum -a 256 "$dmg" | cut -d' ' -f1)
    [ -n "$listed" ] && [ "$listed" = "$actual" ] || die "the disk image does not match the checksum that release $tag lists"
  else
    [ -f "$dmg" ] || die "$dmg is not a file"
    tag=$(basename "$dmg")
  fi

  mounted=$(mktemp -d "${TMPDIR:-/tmp}/construct-volume.XXXXXX")
  # hdiutil warns on every call that `attach` is deprecated, which says nothing to the person; what it says when it
  # fails is shown.
  local opened
  opened=$(hdiutil attach -nobrowse -readonly -noautoopen -mountpoint "$mounted" "$dmg" 2>&1 >/dev/null) \
    || die "cannot open $dmg: $opened"
  local source="$mounted/$app_name.app"
  if [ ! -d "$source" ]; then source="$mounted/$previous_name.app"; fi
  [ -d "$source" ] || die "$tag holds no $app_name.app"

  check_bundle "$source"
  local previous="$apps_dir/$previous_name.app" installed
  for installed in "$dest" "$previous"; do
    if [ -e "$installed" ] || [ -L "$installed" ]; then check_bundle "$installed"; fi
  done

  # The new app is made whole beside the old one, and replaces it only when it checks out.
  stage=$(mktemp -d "$apps_dir/.construct-install.XXXXXX")
  local staged="$stage/$app_name.app" staged_agent="$stage/$app_name.app/$agent_path"
  ditto "$source" "$staged"
  xattr -dr com.apple.quarantine "$staged" 2>/dev/null || true

  if is_ad_hoc "$staged"; then
    local resign_app=0
    if ! has_requirement "$staged_agent" "$agent_identifier"; then
      sign "$staged_agent" "$agent_identifier"
      resign_app=1
    fi
    if [ "$resign_app" = 1 ] || ! has_requirement "$staged" "$app_identifier"; then
      sign "$staged" "$app_identifier"
    fi
  else
    say 'The app is signed with a Developer ID; its signature is left as it is.'
  fi
  codesign --verify --deep --strict "$staged" || die 'the new app does not pass the signature check'
  same_program "$source/$agent_path" "$staged_agent" || die 'the agent in the new app is not the one on the disk image'

  local old_pid
  old_pid=$(agent_pid "$dest")
  if [ -z "$old_pid" ]; then old_pid=$(agent_pid "$previous"); fi
  say "Stopping $app_name${old_pid:+ (agent $old_pid)}"
  if [ -d "$previous" ]; then stop_app "$previous"; fi
  stop_app "$dest"

  if [ -e "$dest" ]; then mv "$dest" "$stage/previous.app"; fi
  if ! mv "$staged" "$dest"; then
    [ ! -e "$stage/previous.app" ] || mv "$stage/previous.app" "$dest"
    die "cannot put the new app in place; the previous one is back"
  fi
  if [ -d "$previous" ]; then mv "$previous" "$stage/legacy.app"; fi
  say "Installed $tag in $dest"

  if [ "$open_app" = 1 ]; then
    open "$dest"
    local out=''
    for _ in $(seq 1 90); do
      out=$("$dest/$agent_path" status 2>/dev/null) || out=''
      grep -Fq '"status":"running"' <<<"$out" && break
      out=''
      sleep 1
    done
    [ -n "$out" ] || die 'the app is installed, but its agent did not report running within 90 seconds'
    local pid
    pid=$(status_number "$out" pid)
    [ -n "$pid" ] && [ "$pid" != "$old_pid" ] || die "the agent that answers (pid ${pid:-none}) is not a new one"
    [ "$(ps -p "$pid" -o comm= | sed 's/[[:space:]]*$//')" = "$dest/$agent_path" ] \
      || die "the agent that answers (pid $pid) does not run from $dest"
    say "Agent $pid runs from the new app, and reports running."
    say "Permissions the agent reports: $(grep -o '"grants":\[[^]]*\]' <<<"$out" || say 'none')"
  fi
  local app_req agent_req
  app_req=$(codesign -d -r- "$dest" 2>&1) || true
  agent_req=$(codesign -d -r- "$dest/$agent_path" 2>&1) || true
  say "App requirement:   $(grep -F 'designated =>' <<<"$app_req")"
  say "Agent requirement: $(grep -F 'designated =>' <<<"$agent_req")"
}

# Run when started, not when a test loads the functions.
if [ "${BASH_SOURCE[0]}" = "$0" ]; then main "$@"; fi
