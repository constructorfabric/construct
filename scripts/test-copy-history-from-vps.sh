#!/usr/bin/env bash
# Test of scripts/copy-history-from-vps.sh on a made-up "remote" home and a made-up Mac home in a
# temporary folder. A fake `ssh` runs the remote command on this machine with the remote home as
# $HOME, so no network and no real history is touched.
#
# usage: scripts/test-copy-history-from-vps.sh
set -euo pipefail

script=$(cd "$(dirname "$0")" && pwd)/copy-history-from-vps.sh
base=$(mktemp -d "${TMPDIR:-/tmp}/copy-history-test.XXXXXX")
trap 'rm -rf "$base"' EXIT
remote=$base/remote.home_1
mac="$base/mac home"
mkdir -p "$remote" "$mac" "$base/bin"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}
enc() { printf %s "$1" | tr -c 'a-zA-Z0-9' '-'; }
ok() { echo "ok: $*"; }
mtime() { stat -c %Y "$1" 2>/dev/null || stat -f %m "$1"; }

cat >"$base/bin/ssh" <<'SH'
#!/usr/bin/env bash
# fake ssh: ssh [-o option]... <host> <command>
while [ "$1" = -o ]; do shift 2; done
shift
HOME="$FAKE_REMOTE_HOME" exec bash -c "$1"
SH
chmod +x "$base/bin/ssh"

# a file changed an hour ago: inside the window of 30 days, outside the last five minutes
age() { perl -e 'utime(time - 3600, time - 3600, @ARGV) or die' -- "$@"; }

# The remote: a Claude Code project folder named the way Claude Code names a path with `_` and `.`.
folder=$(enc "$remote/projects/hub")
proj=$remote/.claude/projects/$folder
mkdir -p "$proj/human-1/subagents" "$proj/human-1/tool-results" "$proj/bot-1" "$proj/memory"
cwd=$remote/projects/hub
# a session with a prompt of the person, in both spellings of the JSON, among prompts of a peer
printf '%s\n' \
  "{\"type\":\"user\",\"cwd\":\"$cwd\",\"origin\":{\"kind\":\"peer\"},\"message\":\"a\"}" \
  "{\"type\":\"user\",\"cwd\":\"$cwd\",\"origin\": {\"kind\": \"human\"},\"message\":\"see $remote/projects/hub/x.rs, not /mnt$remote/projects and not $remote/projects-old\"}" \
  "{\"type\":\"user\",\"message\":\"line one\\n$remote/projects/hub/y.rs and $remote/.claude/notes\"}" \
  >"$proj/human-1.jsonl"
# a session of the automation: the string only appears inside the text of a tool result
printf '%s\n' \
  "{\"type\":\"user\",\"origin\":{\"kind\":\"task-notification\"},\"message\":\"a\"}" \
  '{"type":"user","message":"grep gave \"origin\":{\"kind\":\"human\"}"}' \
  >"$proj/bot-1.jsonl"
printf '{"type":"assistant","cwd":"%s"}\n' "$cwd" >"$proj/human-1/subagents/agent-1.jsonl"
printf '{"agentType":"x"}\n' >"$proj/human-1/subagents/agent-1.meta.json"
printf '{"tool":"result"}\n' >"$proj/human-1/tool-results/r.json"
printf 'secret\n' >"$proj/human-1/subagents/auth.json"
printf '# a note about %s\n' "$cwd" >"$proj/memory/note.md"
printf 'secret\n' >"$proj/memory/.credentials.json"
# a session of the person that changed a minute ago is still being written
printf '{"origin":{"kind":"human"}}\n' >"$proj/fresh.jsonl"
age "$proj/human-1.jsonl" "$proj/bot-1.jsonl" "$proj/human-1/subagents/"* "$proj/memory/"* \
  "$proj/human-1/tool-results/r.json"
# Codex: one session of the desktop app, one of `codex exec`
mkdir -p "$remote/.codex/sessions/2026/12/05"
printf '{"type":"session_meta","payload":{"cwd":"%s","originator":"Codex Desktop"}}\n' "$cwd" \
  >"$remote/.codex/sessions/2026/12/05/desktop.jsonl"
printf '{"type":"session_meta","payload":{"originator":"codex_exec"}}\n' \
  >"$remote/.codex/sessions/2026/12/05/exec.jsonl"
age "$remote/.codex/sessions/2026/12/05/"*
# rules files: one of a repository the Mac has, one of a repository it has not
mkdir -p "$remote/projects/hub" "$remote/projects/other" "$mac/agent/projects/hub"
printf 'rules of hub\n' >"$remote/projects/hub/CLAUDE.md"
printf 'rules of other\n' >"$remote/projects/other/CLAUDE.md"

run() {
  HOME=$mac FAKE_REMOTE_HOME=$remote PATH="$base/bin:$PATH" HISTORY_HOST=fake "$script" "$@"
}
mac_folder=$(enc "$mac/agent/projects/hub")
mproj=$mac/.claude/projects/$mac_folder

# --- a dry run writes nothing
run --dry-run >"$base/dry.out" 2>&1
[ ! -e "$mac/.claude" ] && [ ! -e "$mac/.codex" ] && [ ! -e "$mac/agent/projects/hub/CLAUDE.md" ] ||
  fail "a dry run wrote files"
grep -q '^claude: 2 sessions in the window, 1 chosen (+3 subagent files)' "$base/dry.out" ||
  { cat "$base/dry.out"; fail "the dry run did not count the sessions"; }
ok "a dry run writes nothing"

# --- a Mac file that exists is never overwritten, a new one is copied
mkdir -p "$mproj/memory"
printf 'mine\n' >"$mproj/memory/note.md"
mtime_before=$(mtime "$mproj/memory/note.md")
printf 'mine too\n' >"$mac/agent/projects/hub/CLAUDE.md"
run >"$base/run1.out" 2>&1 || { cat "$base/run1.out"; fail "the copy failed"; }
[ "$(cat "$mproj/memory/note.md")" = mine ] || fail "a note on the Mac was overwritten"
[ "$(cat "$mac/agent/projects/hub/CLAUDE.md")" = 'mine too' ] || fail "a rules file on the Mac was overwritten"
[ "$(mtime "$mproj/memory/note.md")" = "$mtime_before" ] ||
  fail "the time of a file on the Mac changed"
ok "files on the Mac are never overwritten"

# --- the sessions of the person, with their subagents, and nothing of the automation
[ -f "$mproj/human-1.jsonl" ] || fail "the session of the person was not copied"
[ ! -e "$mproj/bot-1.jsonl" ] || fail "a session of the automation was copied"
[ ! -e "$mproj/fresh.jsonl" ] || fail "a session still being written was copied"
[ -f "$mproj/human-1/subagents/agent-1.jsonl" ] && [ -f "$mproj/human-1/subagents/agent-1.meta.json" ] ||
  fail "the subagents were not copied"
[ ! -e "$mproj/human-1/tool-results" ] || fail "the tool results were copied"
ok "only the sessions of the person are copied, with their subagents"

# --- no credential
[ ! -e "$mproj/human-1/subagents/auth.json" ] && [ ! -e "$mproj/memory/.credentials.json" ] ||
  fail "a credential was copied"
ok "no credential is copied"

# --- the remote paths are rewritten, and only where they stand alone
grep -q "$mac/agent/projects/hub/x.rs" "$mproj/human-1.jsonl" || fail "a path in a session was not rewritten"
grep -q "line one\\\\n$mac/agent/projects/hub/y.rs and $mac/.claude/notes" "$mproj/human-1.jsonl" ||
  fail "a path after a JSON newline was not rewritten"
grep -q "/mnt$remote/projects" "$mproj/human-1.jsonl" || fail "a path inside a longer path was rewritten"
grep -q "$mac/projects-old" "$mproj/human-1.jsonl" || fail "a longer name was not mapped by the home"
! grep -q "$mac/agent/projects-old" "$mproj/human-1.jsonl" || fail "a longer name was taken for the projects folder"
grep -q "\"cwd\":\"$mac/agent/projects/hub\"" "$mproj/human-1/subagents/agent-1.jsonl" ||
  fail "a path in a subagent was not rewritten"
ok "remote paths are rewritten where they stand alone"

# --- the time of a copy is the time of the original
[ "$(mtime "$mproj/human-1.jsonl")" = "$(mtime "$proj/human-1.jsonl")" ] ||
  fail "the modification time was not kept"
ok "modification times are kept"

# --- Codex: not the sessions of `codex exec`
[ -f "$mac/.codex/sessions/2026/12/05/desktop.jsonl" ] || fail "a Codex session of the person was not copied"
[ ! -e "$mac/.codex/sessions/2026/12/05/exec.jsonl" ] || fail "a session of codex exec was copied"
grep -q "\"cwd\":\"$mac/agent/projects/hub\"" "$mac/.codex/sessions/2026/12/05/desktop.jsonl" ||
  fail "a path in a Codex session was not rewritten"
ok "Codex sessions of codex exec are left out"

# --- the memory notes and the rules files: all, but only where the Mac has the folder
[ -f "$mproj/memory/note.md" ] || fail "the note is gone"
ok "memory notes are copied"
[ ! -e "$mac/agent/projects/other" ] || fail "a rules file was put in a folder the Mac does not have"
rm -f "$mac/agent/projects/hub/CLAUDE.md"
run >"$base/run2.out" 2>&1 || { cat "$base/run2.out"; fail "the second copy failed"; }
[ "$(cat "$mac/agent/projects/hub/CLAUDE.md")" = 'rules of hub' ] || fail "the rules file was not copied"
ok "rules files are copied where the repository is"

# --- one more run copies nothing and changes nothing
sum_before=$(find "$mac" -type f -exec cksum {} + | sort | cksum)
run >"$base/run3.out" 2>&1 || { cat "$base/run3.out"; fail "the third copy failed"; }
grep -q '^copied 0 files' "$base/run3.out" || { cat "$base/run3.out"; fail "a run copied files again"; }
[ "$(find "$mac" -type f -exec cksum {} + | sort | cksum)" = "$sum_before" ] || fail "a run changed the files"
ok "a run after the copy copies nothing"

# --- a run needs a host, and a map needs both of its sides; neither is a copy
sum_before=$(find "$mac" -type f -exec cksum {} + | sort | cksum)
if env -u HISTORY_HOST HOME="$mac" FAKE_REMOTE_HOME="$remote" PATH="$base/bin:$PATH" "$script" >"$base/nohost.out" 2>&1; then
  fail "a run with no host was not an error"
fi
grep -q 'name the ssh host' "$base/nohost.out" || { cat "$base/nohost.out"; fail "a run with no host did not say so"; }
for map in =x x= '='; do
  if run --map "$map" >"$base/map.out" 2>&1; then
    fail "the map '$map' was not an error"
  fi
  grep -q 'wants both a remote path and a local path' "$base/map.out" || { cat "$base/map.out"; fail "the map '$map' did not say so"; }
done
[ "$(find "$mac" -type f -exec cksum {} + | sort | cksum)" = "$sum_before" ] || fail "a refused run changed the files"
ok "a run with no host or an empty side of a map stops before it copies"

# --- a failure of the remote is an error
printf '#!/usr/bin/env bash\nexit 255\n' >"$base/bin/ssh"
if HOME=$mac PATH="$base/bin:$PATH" HISTORY_HOST=fake "$script" >/dev/null 2>&1; then
  fail "a failed login was not an error"
fi
ok "a failed login stops the run"

echo "all passed"
