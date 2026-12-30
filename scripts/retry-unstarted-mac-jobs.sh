#!/usr/bin/env bash
# Runs again the jobs that GitHub cancelled because it had no machine for them, which happens to macOS
# jobs when its Macs are all taken. Such a job never started, and it fails its whole run: a snapshot is
# not published, or a pull request looks broken.
#
# A run is retried only when all of this is true:
#   - every job in it that did not succeed is one that got no machine, so no real failure is retried;
#   - it is the newest run of its workflow for its branch. An older one has nothing to add, and an old
#     snapshot that is published late would pass for the newest one;
#   - its pull request, if it has one, is still open at the same commit;
#   - it had fewer than MAX_ATTEMPTS attempts and began in the last MAX_AGE_HOURS hours.
#
# usage: GH_REPO=owner/name scripts/retry-unstarted-mac-jobs.sh [--dry-run] <workflow file>...
set -euo pipefail

: "${GH_REPO:?set GH_REPO to owner/name}"
max_attempts=${MAX_ATTEMPTS:-4}
max_age_hours=${MAX_AGE_HOURS:-24}

dry_run=false
if [[ "${1:-}" == --dry-run ]]; then
  dry_run=true
  shift
fi
(($# > 0)) || { echo 'usage: retry-unstarted-mac-jobs.sh [--dry-run] <workflow file>...' >&2; exit 2; }

get() { gh api --method GET "$@"; }

since=$(jq -nr --argjson hours "$max_age_hours" 'now - $hours * 3600 | todate')

# Whether the job, whose check run has the same id, got no machine.
got_no_machine() {
  get "repos/$GH_REPO/check-runs/$1/annotations" \
    | jq -e 'any(.[]; .message | test("not acquired by Runner"))' >/dev/null
}

# Prints why the run is left alone, or nothing when it is to be retried.
reason_to_skip() {
  local run=$1 workflow=$2 id branch event sha owner newest jobs job
  id=$(jq -r .id <<<"$run")
  branch=$(jq -r .head_branch <<<"$run")
  event=$(jq -r .event <<<"$run")
  sha=$(jq -r .head_sha <<<"$run")
  owner=$(jq -r '.head_repository.owner.login // ""' <<<"$run")

  if (($(jq -r .run_attempt <<<"$run") >= max_attempts)); then
    echo "it had $max_attempts attempts"
    return
  fi
  newest=$(get "repos/$GH_REPO/actions/workflows/$workflow/runs" -f branch="$branch" -f event="$event" -f per_page=1 \
    | jq -r '.workflow_runs[0].id')
  if [[ "$newest" != "$id" ]]; then
    echo "run $newest is newer"
    return
  fi
  if [[ "$event" == pull_request ]] &&
    ! get "repos/$GH_REPO/pulls" -f state=open -f head="$owner:$branch" \
      | jq -e --arg sha "$sha" 'any(.[]; .head.sha == $sha)' >/dev/null; then
    echo 'its pull request is closed or has a newer commit'
    return
  fi

  # The id of each job that did not succeed, or `failed` for one that did start.
  jobs=$(get "repos/$GH_REPO/actions/runs/$id/jobs" -f per_page=100 | jq -r '
    .jobs[] | select(.conclusion != "success" and .conclusion != "skipped")
    | if .conclusion == "cancelled" and (.steps | length) == 0 then .id else "failed" end')
  if [[ -z "$jobs" ]]; then
    echo 'no job of it failed'
    return
  fi
  for job in $jobs; do
    if [[ "$job" == failed ]] || ! got_no_machine "$job"; then
      echo 'a job of it failed for another reason'
      return
    fi
  done
}

errors=0
for workflow in "$@"; do
  # Only the newest failed run of each branch: the ones before it are not the newest run either, and
  # asking about each would use up the requests that GitHub allows a repository in an hour.
  runs=$(get "repos/$GH_REPO/actions/workflows/$workflow/runs" -f status=failure -f created=">=$since" -f per_page=100 \
    | jq -c '[.workflow_runs[]] | group_by([.head_branch, .event]) | map(max_by(.id)) | reverse[]')
  while IFS= read -r run; do
    [[ -n "$run" ]] || continue
    name="$workflow run $(jq -r '"\(.id) (\(.head_branch), attempt \(.run_attempt))"' <<<"$run")"
    reason=$(reason_to_skip "$run" "$workflow")
    if [[ -n "$reason" ]]; then
      echo "left alone: $name: $reason"
    elif [[ "$dry_run" == true ]]; then
      echo "would retry: $name"
    elif gh api --method POST "repos/$GH_REPO/actions/runs/$(jq -r .id <<<"$run")/rerun-failed-jobs" >/dev/null; then
      echo "retried: $name"
    else
      echo "::warning::could not retry $name"
      errors=$((errors + 1))
    fi
  done <<<"$runs"
done
((errors == 0))
