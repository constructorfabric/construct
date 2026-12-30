# Construct encrypted memory

## One profile, one unlock

Construct opens one encrypted profile per Mac account. **Work** and **Personal** group items inside
Memory. Switching groups changes the visible cards without starting a new session or requesting another
authentication. Both groups share the database, chat, model settings, collection preferences and phone
pairing. The groups provide no access control within an unlocked session.

This development version starts with a new disk image in `construct-vaults/profile`. If the previous
development disk is present, protection defaults to on. Construct leaves previous data and Keychain
items in place without importing them. Existing plaintext files, source logs, browser data,
previously synchronized phones, backups, filesystem snapshots and external model providers are
outside the scope of this protection.

## Before installing or upgrading

- The default directory is `~/.local/share/construct-vaults/profile`. Setting `XDG_DATA_HOME`
  changes the parent directory of `construct-vaults`.
- Keep the entire profile together, including `memory.sparsebundle`, the matching key file,
  `profile-id` and any records waiting in `memory-inbox`. Close Construct and confirm the
  volume is detached before copying the profile.
- There is no separate recovery key. The credentials are bound to the Mac. A copy of the
  profile by itself does not restore access on another Mac.
- The encrypted volume protects data at rest after successful ejection. While mounted, other
  processes running as the same user can access the files. A lock error means the volume may
  still be accessible. Close files in the volume and retry the lock before leaving the Mac.
- Linux storage is unchanged. The Windows agent is unavailable.

## Authentication and storage

The Rust supervisor starts locked. The platform-specific storage provider owns opening the encrypted
volume, enforcing the authentication policy, monitoring the mount and confirming ejection. On Apple
Silicon Macs the signed helper uses Secure Enclave key agreement and HKDF to derive the password for
an AES-256 encrypted APFS sparse bundle. The helper passes the password to the disk utility through a
pipe. It keeps the password out of the renderer, command arguments and configuration.

The owner-only `memory-<disk UUID>.key` file beside the disk contains the encrypted, device-bound
Secure Enclave representation and a public key. Protected unlocks require a fresh user-presence
check even with a copy of this file. Keep the file and disk together.

On first launch, Construct enables automatic opening only when the agent confirms there is no
profile and no saved preference. Anyone using that signed-in account can then open the profile.
Turn on **Settings → Privacy → Require Touch ID** to require authentication. A fingerprint or the
Mac password in the system dialog opens the whole profile.
Changing protection on an existing profile requires authentication. The login Keychain stores a
device-bound wrapping credential and sealed disk password for automatic opening. Turning protection
back on replaces this record. It cannot revoke earlier copies in backups. Login Keychain operations
run without dialogs. If macOS requires permission to read the automatic policy, Construct requires
authentication. An unavailable Keychain can also prevent changing the setting.

Each new profile gets a private `profile-id` file before its first key or preference is saved.
The ID selects the profile’s Keychain entry. A clean installation at the same path cannot inherit
a previous profile’s automatic opening policy. Back up this file with the disk. Existing disks
created before profile IDs continue to use their original path-based preference.

## Session lifetime

The supervisor starts a worker only after confirming the mount. The worker runs PostgreSQL and all
memory clients. Locking removes private views, closes client connections, stops the worker and ejects
the disk. A busy mount causes an error and blocks new sessions until ejection succeeds. The helper
also watches the supervisor's lifetime pipe so an unexpected exit triggers cleanup.

When protection is on, the sidebar lock button, ⌘⇧L and **Settings → Privacy → Lock now** close the same session. Screen
lock, sleep, window close and quit close it too. With protection on, the default inactivity limit is
10 minutes. Privacy settings allow 1, 5, 10, 30 or 60 minutes. Only the interval is saved in a regular
preferences file.

Closing the window or quitting hides the app immediately. The app stays alive to finish closing
phone pairing and locking memory. Reopening waits for that work to finish. If the app cannot
confirm the lock after opening memory, it shows a retry screen.

On a clean lock, the supervisor retains a public key, the consented line-based sources and hashed file
offsets in memory. It can seal incoming records for later processing. The worker decrypts and replays
pending batches after the next unlock. A restart pauses locked collection until the next open session.
Snapshot sources, screen capture and model processing wait for an open profile. The menu bar
shows the supervisor’s status while locked and hides collection details. Quitting the desktop app
removes its icon. The login agent can continue running independently.

A dashboard setup that is running when memory closes is paused, not failed. The worker stops it
before it shuts down the host and the database. The next worker starts it again once the Construct
host is up, and it keeps its notes on the sessions it has read. This holds for every cause of a
lock, however often it happens. A run that ends because the worker died is started again up to
three times. The first setup empties the profile before it reads, so Memory says when a setup has
not finished filling it again.

With protection off the app keeps the screen on while a setup runs, so that memory does not close under
it. It lets the screen go when the run ends, when memory closes, and when the agent stays silent. With
protection off it also opens memory again after an absence: the screen was locked, the Mac slept,
another user's session was shown, or the screen went off with nobody at the computer. It waits until
the absence is over and the person touches the computer, and tries once. Memory that closes for
another reason, or that does not open, waits for the person. With protection on neither happens.

The app reads the lock status every second. A late answer while memory is open does not close it.
Three late answers in a row do, and so does an agent that is gone.

System links received while locked wait for the unlocked workspace. Private browser views and
feedback windows close on lock. An MCP connection is bound to one worker and must reconnect
after a new unlock.

## Background work across locks

Before a normal lock, the worker saves unfinished work in `.worker-state-v1` at the root of the
encrypted volume. Each component writes a private file and consumes it once after unlock. The
supervisor receives no screen text, suggestion inputs or cached answers from these files.

- Suggestions resume with eligible inputs from the current local day, including batches waiting
  for an answer. Newer reads of the same window supersede older ones.
- Screen text keeps its pending lines, delivery IDs and retry deadlines. The worker checks
  collection and window permissions again. Time locked does not count toward giving up on a
  missing host.
- Activity labels retain per-session failures and the time of the next pass. Memory matching
  and recommendations reuse completed answers and honor the original retry delays.
- Claude Code remembers unavailable models per flow. A rejected API key is recognized by the
  identity and modification time of the settings file. The handoff contains no copy of the key.
  A successful request can still clear the rejection.

Changing the model configuration clears model history and cached answers. Erasing memory also
clears pending work. A full agent restart discards these temporary files on the next open.
The handoff is best effort. A crash or forced shutdown can lose unfinished work, and a model
request interrupted by locking may run again.

## Hourly spending cap

Locking Construct or replacing a crashed worker preserves the last 60 minutes of reported
Claude Code costs. Time spent locked counts toward that hour. Each charge expires one hour
after the call finished. The cap still applies if the worker reopens before that time.

The supervisor keeps amounts, timestamps and the last cap state in RAM. The worker sends
these updates separately from the diagnostic lines over their private connection. The next
worker receives the unexpired charges before it starts background work. No spending history
is read back from the log. Restarting the entire agent resets the counter. The configured
limit remains in the encrypted settings.

## Agent log

The installed Mac agent writes diagnostics to `~/Library/Logs/construct-agent.log`. This file
sits **outside the encrypted profile** and remains readable after locking. It can reveal which
model ran, how much it cost and how much processing took place. Treat it as private when sharing
a bug report.

- A Claude Code attempt with a result emits `model: usage` with the flow, input, cache writes,
  cache reads, output, cost in USD and elapsed milliseconds. Recognized Claude model IDs can have
  individual costs. An unknown model ID is omitted and its cost still counts toward the total.

- A successful compatible API response that reports usage emits `model: tokens` with input and
  output counts. The memory check reads both formats, including cache tokens in the prompt count.

- Other records cover prompt sizes, retry outcomes, API status, changes in cap state, setup progress and aggregate
  counts for labels, suggestions, recommendations and memory matching.

- `memory closed:` says in fixed words why a session ended, such as `the app asked for it` or
  `the screen is locked or off`.

- `panic at` names the source file and line of a panic in the worker. The panic's message can quote
  private data and stays out of the log.

The worker sends selected events over a private connection to the supervisor. Ordinary worker
output, tracing and tool output stay disconnected from the log. Diagnostics are best effort.
A missing record cannot be recovered from this log. A log failure must never delay locking.

When adding a diagnostic, use `Event` in `agent/src/diagnostics.rs`. Keep request and response
text, custom names, paths, URLs, credentials and raw errors out of the event. Test changes to
the worker launch or log format with `cargo test --locked -p construct-agent --lib diagnostics::tests`.
The test launches two processes, checks the resulting log with the memory check parser and
verifies that private output and forged records stay out.

## Verification

- Run `cargo test --locked -p construct-agent --lib --test vault --test run_binary --test chat_files --test chat_logs`.
- Build with `cargo build --locked -p construct-agent` on macOS. Run `python3 scripts/test-memory-service-mac.py`
  to exercise real encrypted storage with disposable credentials, including cancellation, automatic opening,
  queued records, worker cleanup and recovery from a supervisor crash. The test sends a request to
  a local model fixture and checks that private content stays out of the log. After the fixture
  stops, a lock and unlock must preserve the cached match and rejected-key status. It verifies that the
  cap and its original release time survive both a lock and a worker crash. Run it on an awake,
  unlocked Mac. It uses a test credential provider and a temporary directory under `/private/tmp`.
- From `app`, run `pnpm run lint`, `pnpm run lint:ts` and `pnpm run test:unit`. After packaging the app,
  run `pnpm exec playwright test tests/vault.spec.ts` to verify one unlock, both Memory groups and the lock controls.
- On a test account, try Touch ID and password fallback. Verify cancellation, screen lock, sleep, inactivity,
  restart and failure to eject a busy volume. Check that switching Memory groups never prompts.
