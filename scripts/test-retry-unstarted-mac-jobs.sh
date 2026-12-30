#!/usr/bin/env bash
# Tests scripts/retry-unstarted-mac-jobs.sh with a stand-in for `gh`, which answers from files and
# writes down what it is asked to run again. It needs no network and changes nothing on GitHub.
set -euo pipefail

script=$(cd "$(dirname "$0")" && pwd)/retry-unstarted-mac-jobs.sh
base=$(mktemp -d "${TMPDIR:-/tmp}/retry-mac-jobs-test.XXXXXX")
trap 'rm -rf "$base"' EXIT
mkdir "$base/bin"
cat >"$base/bin/gh" <<'SHIM'
#!/usr/bin/env bash
# gh api --method <method> <path> [-f key=value]...
method=$3 path=$4
if [[ "$method" == POST ]]; then
  echo "$path" >>"$ANSWERS/posted"
  exit "${POST_STATUS:-0}"
fi
case "$path $*" in
  */annotations\ *) cat "$ANSWERS/annotations" ;;
  */jobs\ *) cat "$ANSWERS/jobs" ;;
  */pulls\ *) cat "$ANSWERS/pulls" ;;
  */runs\ *status=failure*) cat "$ANSWERS/failed" ;;
  */runs\ *) cat "$ANSWERS/newest" ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
SHIM
chmod +x "$base/bin/gh"

failures=0
unstarted='{"id":71,"conclusion":"cancelled","steps":[]}'
good='{"id":70,"conclusion":"success","steps":[{}]},{"id":72,"conclusion":"skipped","steps":[]}'
no_machine='[{"message":"The job was not acquired by Runner of type hosted even after multiple attempts"}]'

# A push to main whose Mac job got no machine; each case changes one thing.
reset() {
  event=push attempt=1 newest=5 older='' jobs="$good,$unstarted" annotations=$no_machine pull_sha=abc post_status=0
  options=()
}

# expect <case> <retried or not> <exit status>
expect() {
  local answers="$base/answers" status=0 posted=no
  rm -rf "$answers"
  mkdir "$answers"
  echo "{\"workflow_runs\":[{\"id\":5,\"head_branch\":\"b\",\"event\":\"$event\",\"head_sha\":\"abc\",\"run_attempt\":$attempt,\"head_repository\":{\"owner\":{\"login\":\"o\"}}}$older]}" >"$answers/failed"
  echo "{\"workflow_runs\":[{\"id\":$newest}]}" >"$answers/newest"
  echo "{\"jobs\":[$jobs]}" >"$answers/jobs"
  echo "$annotations" >"$answers/annotations"
  if [[ -n "$pull_sha" ]]; then echo "[{\"head\":{\"sha\":\"$pull_sha\"}}]"; else echo '[]'; fi >"$answers/pulls"
  PATH="$base/bin:$PATH" ANSWERS=$answers POST_STATUS=$post_status GH_REPO=o/r \
    "$script" ${options[@]+"${options[@]}"} ci.yml >"$base/out" 2>&1 || status=$?
  if [[ -e "$answers/posted" ]]; then
    posted=yes
    [[ "$(cat "$answers/posted")" == repos/o/r/actions/runs/5/rerun-failed-jobs ]] || posted=wrong
  fi
  if [[ "$posted $status" != "$2 $3" ]]; then
    printf 'FAIL: %s: expected [%s %s], got [%s %s]\n' "$1" "$2" "$3" "$posted" "$status"
    cat "$base/out"
    failures=$((failures + 1))
  fi
  reset
}

reset
expect 'a Mac job that got no machine' yes 0
event=pull_request
expect 'the same in an open pull request' yes 0
event=pull_request pull_sha=
expect 'a closed pull request' no 0
event=pull_request pull_sha=def
expect 'a pull request with a newer commit' no 0
newest=6
expect 'a newer run of the branch' no 0
older=',{"id":4,"head_branch":"b","event":"push","head_sha":"old","run_attempt":1}'
expect 'an older failed run of the branch beside it' yes 0
attempt=3
expect 'the last attempt that is retried' yes 0
attempt=4
expect 'too many attempts' no 0
jobs="$unstarted,{\"id\":73,\"conclusion\":\"failure\",\"steps\":[{}]}"
expect 'a real failure beside it' no 0
annotations='[{"message":"The run was canceled by @someone."}]'
expect 'a job a person cancelled in the queue' no 0
annotations='[]'
expect 'a cancelled job with no reason' no 0
jobs='{"id":71,"conclusion":"cancelled","steps":[{}]}'
expect 'a job cancelled after it started' no 0
jobs=$good
expect 'a run with no failed job' no 0
options=(--dry-run)
expect 'a dry run' no 0
post_status=1
expect 'a retry GitHub refuses' yes 1

if ((failures > 0)); then
  printf '%d case(s) failed\n' "$failures"
  exit 1
fi
echo 'retry-unstarted-mac-jobs: every case passed'
