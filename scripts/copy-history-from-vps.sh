#!/usr/bin/env bash
# Copy the sessions a person worked in themselves with Claude Code and Codex on another machine (a
# VPS), and all the memory notes and rules files there, to this Mac, so that the setup read of
# Construct sees them as it sees the work done here.
#
# usage: scripts/copy-history-from-vps.sh [--host <ssh host>] [--days <n> | --since <date>]
#                                         [--until <date>] [--map <remote path>=<local path>]...
#                                         [--dry-run]
#
#   --host     the ssh host (or $HISTORY_HOST, one of the two is needed); the login must work with
#              no password prompt and the remote shell must be a POSIX shell with perl and base64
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
#   Claude Code sessions      <remote>/.claude/projects/<folder>/<id>.jsonl of a session that has at
#                             least one prompt of the person (a line whose top-level `origin` is
#                             {"kind":"human"}), with the `subagents` folder of that session
#                             (<folder>/<id>/subagents/*.jsonl and *.json). Sessions the automation
#                             ran (every prompt from a peer or a task notification) are left out, and
#                             so are the tool results of a session. The folder is renamed for the
#                             mapped path the way Claude Code names it.
#   Claude Code memory notes  <remote>/.claude/projects/<folder>/memory/** (*.md, *.markdown, *.txt),
#                             all of them, whatever the window
#   Codex sessions            <remote>/.codex/sessions/**/*.jsonl whose first line says an
#                             `originator` other than `codex_exec` (a session that `codex exec` ran
#                             has that one)
#   rules files               CLAUDE.md and AGENTS.md of the repositories under <remote
#                             home>/projects, where this Mac has the folder of the repository
#                             already. The rules of the user (~/.claude/CLAUDE.md, ~/.codex/AGENTS.md)
#                             are the Mac's own and are not copied.
# The product still reads every session it finds; this limits only what is copied.
#
# What the copy does not do:
#   - It does not look inside a file. A token that the person pasted into a prompt, or that a tool
#     printed into a result, is copied with the rest of the session: only the file names of
#     credentials are screened. The copy goes over ssh to the person's own machine, and no more
#     of it leaves that machine than the setup read sends on its own.
#   - The folder name of a session loses the difference between `-` and `/` (Claude Code's own
#     rule: every character that is not a letter or a digit becomes `-`), so a folder of
#     `/projects/x-y` and one of `/projects-x/y` get one name. The rule here works on bytes, so
#     for a character of several bytes the number of dashes can differ from Claude Code's.
#   - It does not use `rsync`, which renames a temporary file over the place; see the hard link
#     below.
#
# A file is chosen by its place, name and extension, so no credential (`.credentials.json`,
# `auth.json`, a key, an `.env`, a keychain) is ever listed, and a name that looks like one is
# dropped as well. A file that exists on this Mac is never overwritten: it is skipped, and a copy is
# put in place with a hard link, which fails if the place is taken, so a file that turned up there
# after the check is safe too. A session changed in the last five minutes is still being written and
# waits for the next run. The remote paths in the text of every copy (a session's `cwd`, a path in a
# note) are rewritten with the same map, nothing else in it is changed, and the modification time of
# the file is kept. Any failure stops the run with a message and a non-zero status; a file is put in
# place whole or not at all.
set -euo pipefail

die() {
  echo "error: $*" >&2
  exit 1
}

host=${HISTORY_HOST:-}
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
[ -n "$host" ] || {
  echo "name the ssh host with --host or HISTORY_HOST" >&2
  exit 2
}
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
REMOTE_HOME=$(ssh_run 'printf %s "$HOME"') || die "cannot log in to $host"
case $REMOTE_HOME in
  /* | '') ;;
  *) die "the home of the remote machine is not an absolute path: $REMOTE_HOME" ;;
esac
case $REMOTE_HOME in *"'"* | *$'\n'*) die "the home of the remote machine has a quote or a newline" ;; esac
if [ ${#maps[@]} -eq 0 ]; then
  maps=("$REMOTE_HOME/projects=$HOME/agent/projects" "$REMOTE_HOME=$HOME")
fi
MAPS=''
backslash=\\
for m in "${maps[@]}"; do
  case $m in *=*) ;; *) die "--map wants <remote path>=<local path>: $m" ;; esac
  if [ -z "${m%%=*}" ] || [ -z "${m#*=}" ]; then
    die "--map wants both a remote path and a local path: $m"
  fi
  # The local path goes into JSON text as it is.
  case ${m#*=} in *'"'* | *"$backslash"* | *$'\n'*) die "a local path with a quote, a backslash or a newline: ${m#*=}" ;; esac
  MAPS="$MAPS$m"$'\n'
done
export MAPS REMOTE_HOME

# Runs on the remote machine. Reads the NUL-separated list of the paths of one source on its standard
# input (`mode` is its argument) and writes to its standard output those to copy, NUL-separated.
#   claude: a session whose file has a line that is a JSON object with origin.kind "human", then
#           the files of its `subagents` folder
#   codex:  a session whose first line says an originator other than `codex_exec`
# The counts go to the standard error.
select_sessions=$(
  cat <<'PERL'
use strict;
use warnings;
use File::Find ();
use JSON::PP ();
my $mode = shift @ARGV;
my $json = JSON::PP->new;
my $cheap = '"origin"';
sub human {
  my $file = shift;
  open my $fh, '<:raw', $file or die "$file: $!\n";
  local $/ = "\n";
  while (my $line = <$fh>) {
    next if index($line, $cheap) < 0;
    my $obj = eval { $json->decode($line) };
    next unless ref $obj eq 'HASH' && ref $obj->{origin} eq 'HASH';
    return 1 if ($obj->{origin}{kind} // '') eq 'human';
  }
  return 0;
}
sub not_exec {
  my $file = shift;
  open my $fh, '<:raw', $file or die "$file: $!\n";
  local $/ = "\n";
  my $first = <$fh>;
  return 0 unless defined $first;
  return $first =~ /"originator"\s*:\s*"codex_exec"/ ? 0 : 1;
}
$/ = "\0";
my ($seen, $picked, $extra) = (0, 0, 0);
while (defined(my $path = <STDIN>)) {
  chomp $path;
  $path =~ s{^\./}{};
  next unless length $path;
  $seen++;
  if ($mode eq 'claude') {
    next unless human($path);
    $picked++;
    print "$path\0";
    (my $dir = $path) =~ s/\.jsonl$//;
    next unless -d "$dir/subagents";
    File::Find::find({ no_chdir => 1, wanted => sub {
      return unless -f $_ && !-l $_ && /\.jsonl?$/;
      $extra++;
      print "$_\0";
    } }, "$dir/subagents");
  } else {
    next unless not_exec($path);
    $picked++;
    print "$path\0";
  }
}
print STDERR "$mode: $seen sessions in the window, $picked chosen"
  . ($mode eq 'claude' ? " (+$extra subagent files)" : "") . "\n";
PERL
)
select_b64=$(printf '%s' "$select_sessions" | base64 | tr -d '\n')

# Reads the NUL-separated list of the remote paths of one source, writes the ones to copy to `want`
# (for tar) and to `map` (the path, then where it goes on this Mac), and prints the counts: listed,
# to copy, skipped, dropped. `mode` says where a path goes: `claude` (under `root`, the folder of
# the project renamed the way Claude Code names it: every character that is not a letter or a digit
# becomes `-`), `codex` (under `root` as it is) or `rules` (the remote home mapped as a path). The
# longest map applies first.
classify=$(
  cat <<'PERL'
use strict;
use warnings;
my ($mode, $root, $list, $want, $map, $folder_must_exist) = @ARGV;
my @maps = sort { length($b->[0]) <=> length($a->[0]) }
  map { [split /=/, $_, 2] } grep { length } split /\n/, $ENV{MAPS};
sub enc { my $s = shift; $s =~ tr/a-zA-Z0-9/-/c; return $s }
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
  $line =~ s{^\./}{};
  next unless length $line;
  die "an unsafe path from the remote: $line\n" if $line =~ m{(?:^|/)\.\.(?:/|$)} || $line =~ m{^/};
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
# one pattern, the longest path first, so a text is never rewritten twice. A path is taken when it
# does not continue another path before it (a letter, a digit, `.`, `-` or `/`, except after the `\n`,
# `\r` or `\t` of a JSON string) and does not continue into a longer name after it (a letter, a
# digit, `_`, `-`, or a `.` and a letter), so `/mnt/<home>/x` and `<home>-old` stay. A file with no
# remote path is not touched; one that has is written back with the time it had.
rewrite=$(
  cat <<'PERL'
use strict;
use warnings;
my %to = map { split /=/, $_, 2 } grep { length } split /\n/, $ENV{MAPS};
my $re = join '|', map { quotemeta } sort { length($b) <=> length($a) } keys %to;
my $path = qr{(?:(?<![\w.\-/])|(?<=\\[nrt]))($re)(?![\w\-]|\.\w)};
for my $file (@ARGV) {
  my ($atime, $mtime) = (stat $file)[8, 9];
  my $part = "$file.rewrite";
  open my $in, '<:raw', $file or die "$file: $!";
  open my $out, '>:raw', $part or die "$part: $!";
  my $changed = 0;
  while (my $line = <$in>) {
    $changed += ($line =~ s{$path}{$to{$1}}g);
    print {$out} $line;
  }
  close $in;
  close $out or die "$part: $!";
  if ($changed) {
    utime $atime, $mtime, $part;
    rename $part, $file or die "$file: $!";
  } else {
    unlink $part;
  }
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
use File::Temp ();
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
    # The staging folder is on another volume: copy to a new name next to the place, then link.
    my ($fh, $part) = File::Temp::tempfile('.copy-history-XXXXXX', DIR => $dir);
    close $fh;
    my $made = eval {
      File::Copy::copy($src, $part) or die "$target: $!\n";
      # Keep the modification time, as the link of the same volume does.
      utime((stat $src)[8, 9], $part) or die "$target: $!\n";
      link $part, $target;
    };
    my $error = $@ || ($made || $!{EEXIST} ? '' : "$target: $!\n");
    unlink $part;
    die $error if $error;
    $made ? $copied++ : $skipped++;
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

# The command of the remote machine for one source: list with find, then (for a session source) keep
# the sessions to copy. The find runs into a file, so its failure is seen.
remote_template=$(
  cat <<'SH'
test -d @DIR@ || exit 0
cd @DIR@ || exit 2
t=$(mktemp) || exit 2
trap 'rm -f "$t"' EXIT
find @FIND@ >"$t" || exit 2
@FILTER@
SH
)

copied=0
skipped=0
dropped=0

# One source: lists the files below `remote_dir` that `find_args` names (a list of NUL-terminated
# paths, so it ends in -print0), keeps those that have no copy on this Mac yet, and moves them over.
# `mode` and `root` are those of `classify`; `folder_must_exist` is 1 for the rules files; `filter`
# is `claude` or `codex` to keep only the sessions of the person.
transfer() {
  local kind=$1 mode=$2 root=$3 remote_dir=$4 find_args=$5 folder_must_exist=${6:-0} filter=${7:-}
  local list="$work/$kind.list" want="$work/$kind.want" map="$work/$kind.map" stage="$work/$kind"
  local q="'" cmd counts total keep skip drop
  cmd=${remote_template//@DIR@/$q$remote_dir$q}
  cmd=${cmd//@FIND@/$find_args}
  if [ -n "$filter" ]; then
    cmd=${cmd//@FILTER@/perl -e \"\$(echo $select_b64 | base64 -d)\" $filter <\"\$t\"}
  else
    cmd=${cmd//@FILTER@/cat \"\$t\"}
  fi
  ssh_run "$cmd" >"$list" || die "$kind: cannot list the files on $host"
  counts=$(perl -e "$classify" -- "$mode" "$root" "$list" "$want" "$map" "$folder_must_exist") ||
    die "$kind: cannot sort the list of files"
  read -r total keep skip drop <<<"$counts"
  echo "$kind: $total files on the remote, $keep to copy, $skip on the Mac already, $drop credential names dropped"
  skipped=$((skipped + skip))
  dropped=$((dropped + drop))
  if [ "$keep" -eq 0 ] || $dry_run; then return 0; fi
  mkdir -p "$stage"
  # tar exits 1 when a file changed while it was read: the copy is what it was then, not an error.
  # shellcheck disable=SC2029 # the command is built here on purpose
  { ssh_run "cd '$remote_dir' || exit 2; tar -czf - --null -T -; test \$? -le 1" <"$want" | tar -xzf - -C "$stage"; } ||
    die "$kind: cannot copy the files from $host"
  find "$stage" -type f -print0 | xargs -0 perl -e "$rewrite" -- || die "$kind: cannot rewrite the paths"
  counts=$(perl -e "$place" -- "$stage" "$map") || die "$kind: cannot put the files in place"
  read -r total skip <<<"$counts"
  copied=$((copied + total))
  skipped=$((skipped + skip))
  rm -rf "$stage"
  echo "$kind: copied $total"
}

transfer claude-sessions claude "$HOME/.claude/projects" "$REMOTE_HOME/.claude/projects" \
  ". -mindepth 2 -maxdepth 2 -type f -name '*.jsonl' $window -print0" 0 claude
transfer claude-memory claude "$HOME/.claude/projects" "$REMOTE_HOME/.claude/projects" \
  ". -mindepth 3 -maxdepth 6 -type f -path './*/memory/*' \\( -name '*.md' -o -name '*.markdown' -o -name '*.txt' \\) -print0"
transfer codex-sessions codex "$HOME/.codex/sessions" "$REMOTE_HOME/.codex/sessions" \
  ". -type f -name '*.jsonl' $window -print0" 0 codex
transfer rules rules "" "$REMOTE_HOME" \
  "projects -maxdepth 6 \\( -name node_modules -o -name .git -o -path '*/.claude/worktrees' -o -name target \\) -prune -o -type f \\( -name CLAUDE.md -o -name AGENTS.md \\) -print0" \
  1

if $dry_run; then
  echo "dry run: nothing was written"
else
  echo "copied $copied files, skipped (on the Mac already) $skipped, dropped (credential names) $dropped"
fi
