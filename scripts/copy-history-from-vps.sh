#!/usr/bin/env bash
# Copy the Claude Code and Codex history, the memory notes and the rules files of a person's work
# on another machine (a VPS) to this Mac, so that the setup read of Construct sees it as it sees the
# work done here.
#
# usage: scripts/copy-history-from-vps.sh [--host <ssh host>] [--days <n> | --since <date>]
#                                         [--until <date>] [--map <remote path>=<local path>]...
#                                         [--dry-run]
#
#   --host     the ssh host (default: geoolekom-vps, or $HISTORY_HOST); the login must work with no
#              password prompt
#   --days     sessions changed in the last n days (default 30)
#   --since    sessions changed on or after this date (YYYY-MM-DD, in the time zone of the remote);
#              it replaces --days
#   --until    sessions changed before this date (YYYY-MM-DD)
#   --map      where a folder of the remote machine sits on this Mac; the longest match wins. The
#              default maps `<remote home>/projects` to `<this home>/agent/projects` (the hub sits
#              in a different folder on each machine) and `<remote home>` to `<this home>`
#   --dry-run  say what would be copied and write nothing
#
# What is copied, and only this:
#   Claude Code sessions      <remote>/.claude/projects/<folder>/*.jsonl, the folder renamed for
#                             the mapped path as Claude Code names it
#   Claude Code memory notes  <remote>/.claude/projects/<folder>/memory/** (*.md, *.markdown, *.txt)
#   Codex sessions            <remote>/.codex/sessions/**/*.jsonl
#   rules files               CLAUDE.md and AGENTS.md of the repositories under <remote
#                             home>/projects, where this Mac has the folder of the repository
#                             already. The rules of the user (~/.claude/CLAUDE.md, ~/.codex/AGENTS.md)
#                             are the Mac's own and are not copied.
# A file is chosen by its place, name and extension, so no credential (`.credentials.json`,
# `auth.json`, a key, an `.env`, a keychain) is ever listed, and a name that looks like one is
# dropped as well. A file that exists on this Mac is never overwritten: it is skipped. A session
# changed in the last five minutes is still being written and waits for the next run. The remote
# paths in the text of every copy (a session's `cwd`, a path in a note) are rewritten with the same
# map, nothing else in it is changed, and the modification time of the file is kept.
set -euo pipefail

host=${HISTORY_HOST:-geoolekom-vps}
days=30
since=
until=
dry_run=false
maps=()
while [ $# -gt 0 ]; do
  case $1 in
    --host) host=${2:?--host needs a value}; shift 2 ;;
    --days) days=${2:?--days needs a value}; shift 2 ;;
    --since) since=${2:?--since needs a value}; shift 2 ;;
    --until) until=${2:?--until needs a value}; shift 2 ;;
    --map) maps+=("${2:?--map needs a value}"); shift 2 ;;
    --dry-run) dry_run=true; shift ;;
    -h | --help) sed -n '2,/^set -euo/p' "$0" | sed '$d;s/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
case $days in '' | *[!0-9]*) echo "--days must be a number" >&2; exit 2 ;; esac
date_pattern='^[0-9]{4}-[0-9]{2}-[0-9]{2}$'
for date in "$since" "$until"; do
  if [ -n "$date" ] && ! [[ $date =~ $date_pattern ]]; then
    echo "a date must be YYYY-MM-DD: $date" >&2
    exit 2
  fi
done

ssh_run() { ssh -o BatchMode=yes -o ConnectTimeout=20 "$host" "$@"; }

# shellcheck disable=SC2016 # $HOME is the one of the remote machine
REMOTE_HOME=$(ssh_run 'printf %s "$HOME"')
if [ ${#maps[@]} -eq 0 ]; then
  maps=("$REMOTE_HOME/projects=$HOME/agent/projects" "$REMOTE_HOME=$HOME")
fi
MAPS=''
for m in "${maps[@]}"; do MAPS="$MAPS$m"$'\n'; done
export MAPS REMOTE_HOME

# Reads the NUL-separated list of the remote paths of one source, writes the ones to copy to `want`
# (for tar) and to `map` (the path, then where it goes on this Mac), and prints the counts: listed,
# to copy, skipped, dropped. `mode` says where a path goes: `claude` (under `root`, the folder of
# the project renamed the way Claude Code names it, every `/` and `.` of the path becomes `-`),
# `codex` (under `root` as it is) or `rules` (the remote home mapped as a path). The longest map
# applies first.
classify=$(
  cat <<'PERL'
use strict;
use warnings;
my ($mode, $root, $list, $want, $map, $folder_must_exist) = @ARGV;
my @maps = sort { length($b->[0]) <=> length($a->[0]) }
  map { [split /=/, $_, 2] } grep { length } split /\n/, $ENV{MAPS};
sub enc { my $s = shift; $s =~ tr{/.}{--}; return $s }
sub map_path {
  my $p = shift;
  for my $m (@maps) {
    my ($from, $to) = @$m;
    return $to if $p eq $from;
    return $to . substr($p, length $from) if index($p, "$from/") == 0;
  }
  return $p;
}
sub map_folder {
  my $f = shift;
  for my $m (@maps) {
    my ($from, $to) = (enc($m->[0]), enc($m->[1]));
    return $to if $f eq $from;
    return $to . substr($f, length $from) if index($f, "$from-") == 0;
  }
  return $f;
}
my $credential = qr/^(?:\.credentials\.json|credentials\.json|auth\.json|\.env(?:\..*)?|id_(?:rsa|dsa|ecdsa|ed25519)(?:\.pub)?|.*\.(?:pem|key|p8|p12|kdbx|token)|.*keychain.*|\.netrc)$/i;
open my $in, '<', $list or die "$list: $!";
open my $want_fh, '>', $want or die "$want: $!";
open my $map_fh, '>', $map or die "$map: $!";
$/ = "\0";
my ($total, $keep, $skipped, $dropped) = (0, 0, 0, 0);
while (defined(my $line = <$in>)) {
  chomp $line;
  next unless length $line;
  $total++;
  my $name = (split m{/}, $line)[-1];
  if ($name =~ $credential) { $dropped++; next }
  my $target;
  if ($mode eq 'claude') {
    my ($folder, $rest) = split m{/}, $line, 2;
    $target = "$root/" . map_folder($folder) . "/$rest";
  } elsif ($mode eq 'codex') {
    $target = "$root/$line";
  } else {
    $target = map_path("$ENV{REMOTE_HOME}/$line");
  }
  if (-e $target || -l $target) { $skipped++; next }
  if ($folder_must_exist) {
    (my $dir = $target) =~ s{/[^/]*$}{};
    if (!-d $dir) { $skipped++; next }
  }
  print {$want_fh} "$line\0";
  print {$map_fh} "$line\0$target\0";
  $keep++;
}
close $want_fh or die "$want: $!";
close $map_fh or die "$map: $!";
print "$total $keep $skipped $dropped\n";
PERL
)

# Rewrites the remote paths in the files given as arguments to the paths on this Mac: one pass with
# one pattern, the longest path first, so a text is never rewritten twice. A file with no remote
# path is not touched; one that has is written back with the time it had.
rewrite=$(
  cat <<'PERL'
use strict;
use warnings;
my %to = map { split /=/, $_, 2 } grep { length } split /\n/, $ENV{MAPS};
my $re = join '|', map { quotemeta } sort { length($b) <=> length($a) } keys %to;
for my $file (@ARGV) {
  my ($atime, $mtime) = (stat $file)[8, 9];
  open my $in, '<', $file or die "$file: $!";
  local $/;
  my $text = <$in>;
  close $in;
  next unless $text =~ s{($re)(?![\w.-])}{$to{$1}}g;
  open my $out, '>', $file or die "$file: $!";
  print {$out} $text;
  close $out or die "$file: $!";
  utime $atime, $mtime, $file;
}
PERL
)

# Moves the copies from the staging folder to their places. A link fails if the place is taken, so
# nothing is overwritten even if a file turned up there after the check. Prints: copied, skipped.
place=$(
  cat <<'PERL'
use strict;
use warnings;
use File::Copy ();
use File::Path qw(make_path);
my ($stage, $map) = @ARGV;
open my $in, '<', $map or die "$map: $!";
$/ = "\0";
my ($copied, $skipped) = (0, 0);
while (defined(my $line = <$in>)) {
  chomp $line;
  defined(my $target = <$in>) or die "$map: a path without a place\n";
  chomp $target;
  my $src = "$stage/$line";
  next unless -f $src;
  if (-e $target || -l $target) { $skipped++; next }
  (my $dir = $target) =~ s{/[^/]*$}{};
  make_path($dir);
  if (link $src, $target) {
    $copied++;
  } elsif ($!{EEXIST}) {
    $skipped++;
  } elsif ($!{EXDEV}) {
    my $part = "$target.part";
    File::Copy::copy($src, $part) or die "$target: $!";
    if (link $part, $target) { $copied++ } else { $skipped++ }
    unlink $part;
  } else {
    die "$target: $!";
  }
  unlink $src;
}
print "$copied $skipped\n";
PERL
)

# The window of a find on the remote machine.
window="-mtime -$days"
[ -z "$since" ] || window="-newermt $since"
[ -z "$until" ] || window="$window ! -newermt $until"
window="$window ! -mmin -5"

work=$(mktemp -d "${TMPDIR:-/tmp}/copy-history.XXXXXX")
trap 'rm -rf "$work"' EXIT

copied=0
skipped=0
dropped=0

# One source: lists the files below `remote_dir` that `find_args` names, keeps those that have no
# copy on this Mac yet, and moves them over. `mode` and `root` are those of `classify`;
# `folder_must_exist` is 1 for the rules files.
transfer() {
  local kind=$1 mode=$2 root=$3 remote_dir=$4 find_args=$5 folder_must_exist=${6:-0}
  local list="$work/$kind.list" want="$work/$kind.want" map="$work/$kind.map" stage="$work/$kind"
  local counts total keep skip drop
  # shellcheck disable=SC2029 # the command is built here on purpose
  ssh_run "test -d '$remote_dir' || exit 0; cd '$remote_dir' && $find_args" >"$list"
  counts=$(perl -e "$classify" -- "$mode" "$root" "$list" "$want" "$map" "$folder_must_exist")
  read -r total keep skip drop <<<"$counts"
  echo "$kind: $total on the remote, $keep to copy, $skip on the Mac already, $drop credential names dropped"
  skipped=$((skipped + skip))
  dropped=$((dropped + drop))
  if [ "$keep" -eq 0 ] || $dry_run; then return; fi
  mkdir -p "$stage"
  # tar exits 1 when a file changed while it was read: the copy is what it was then, not an error.
  # shellcheck disable=SC2029
  ssh_run "cd '$remote_dir' || exit 2; tar -czf - --null -T -; test \$? -le 1" <"$want" | tar -xzf - -C "$stage"
  find "$stage" -type f -print0 | xargs -0 perl -e "$rewrite" --
  counts=$(perl -e "$place" -- "$stage" "$map")
  read -r total skip <<<"$counts"
  copied=$((copied + total))
  skipped=$((skipped + skip))
  rm -rf "$stage"
  echo "$kind: copied $total"
}

transfer claude-sessions claude "$HOME/.claude/projects" "$REMOTE_HOME/.claude/projects" \
  "find . -mindepth 2 -maxdepth 2 -type f -name '*.jsonl' $window -printf '%P\\0'"
transfer claude-memory claude "$HOME/.claude/projects" "$REMOTE_HOME/.claude/projects" \
  "find . -mindepth 3 -maxdepth 6 -type f -path './*/memory/*' \\( -name '*.md' -o -name '*.markdown' -o -name '*.txt' \\) -printf '%P\\0'"
transfer codex-sessions codex "$HOME/.codex/sessions" "$REMOTE_HOME/.codex/sessions" \
  "find . -type f -name '*.jsonl' $window -printf '%P\\0'"
transfer rules rules "" "$REMOTE_HOME" \
  "find projects -maxdepth 6 \\( -name node_modules -o -name .git -o -path '*/.claude/worktrees' -o -name target \\) -prune -o -type f \\( -name CLAUDE.md -o -name AGENTS.md \\) -print0" \
  1

if $dry_run; then
  echo "dry run: nothing was written"
else
  echo "copied $copied files, skipped (on the Mac already) $skipped, dropped (credential names) $dropped"
fi
