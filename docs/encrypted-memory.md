# Construct encrypted memory

Approved December 18, 2026. Implement on a separate feature branch and commit each phase with sign-off. Start on Apple Silicon macOS. Keep the state machine, storage contracts, routing, queue and access checks portable so future Windows and Linux implementations supply their own authentication, encryption and lifecycle providers. Preserve existing behavior on those platforms until support ships.

## Goal

Someone who gains access to the computer cannot read locked Construct memory. When the user enables the lock, opening a space requires fresh Touch ID or Mac password authentication. With the lock off, anyone using the signed-in account can open memory. Work and Personal have independent keys, data stores, indexes, histories and retrieval contexts. Only one is open at a time.

## Design and user experience

The Rust agent enforces access for all clients. Protect separate AES-256 encrypted APFS disk images with random secrets held by macOS Keychain under user authentication. Keep keys out of the renderer, arguments, logs and config. Use the system prompt, allow password fallback, and verify that prior authentication and other mechanisms do not grant silent access.

The supervisor starts with every volume closed. On first launch, offer Touch ID before onboarding or migration. When enabled, show a full-window lock screen with a space selector, an unlock action and a Mac password option. Close the current space before switching and on screen lock, sleep, window close, quit or restart. With the lock on, also close after 10 minutes of inactivity by default. Settings → Privacy supports 1, 5, 10, 30 and 60 minutes. The sidebar lock, ⌘⇧L and Lock now all revoke the same session. Remove private views before the worker stops and confirm the disk has detached.

Choosing Not now on a fresh installation enables automatic opening without a prompt. Disabling an existing lock or turning it back on requires macOS authentication. For automatic opening, the native helper stores a device-bound wrapping credential and individually sealed volume passwords in one login Keychain item. The original protected credentials stay intact. Turning protection on replaces the automatic record. This cannot revoke earlier copies in backups. Missing policy defaults to protected access. A local preferences file stores only the idle interval.

While locked, encrypt incoming records with a public key. Only an authenticated session can decrypt them. Delay model calls, insights and profile updates until then. Assign sources explicitly, with more specific project or session rules taking precedence. Keep ambiguous information encrypted for review. Never silently classify it as Work. Isolate chat, search, trackers, dashboard, suggestions, setup, backfill, MCP, phone sync and all exports.

## Commit sequence

1. **Security design and prototype.** Inventory persistent data and trust boundaries. Establish the feature specification and traceability. Test authentication, PostgreSQL on encrypted storage, locking and crash recovery.
2. **Rust storage.** Introduce a portable vault manager with platform adapters, independent encrypted roots and keys, protected temporary files, database logs and caches, and encrypted collection while locked.
3. **Access control.** Implement locked, unlocking, unlocked and locking states, status, unlock, lock and switch commands, and enforce them throughout the agent. Handle failures without falling back to plaintext.
4. **Isolation.** Route records, enforce space-specific retrieval and prevent cross-space references. Provide classification rules and encrypted review.
5. **Desktop.** Add locked screens, native prompt integration, manual and automatic locks, privacy controls, and sensitive state cleanup across the UI.
6. **Migration.** Explain and authenticate the upgrade, encrypt and verify existing data, distinguish known records from ambiguous or mixed data, and support restart after interruptions. Remove plaintext originals only after verification. Never silently discard data.
7. **Verification.** Run Rust and desktop regressions and review security boundaries. Document limitations.

## Acceptance tests

- Inspect storage while locked and copy encrypted files elsewhere. No readable memory should be available without keys.
- Test Touch ID, password fallback, cancellation, denial, screen lock, sleep, inactivity, restart, failed unmount and crashes.
- Attempt direct agent, MCP, phone and database access when locked.
- Search or ask Work chat about Personal data and vice versa. Verify no results or model context cross the boundary.
- Verify locked ingestion writes ciphertext only, resumes on unlock, and never imports the same data twice.
- Interrupt migration and verify recovery, integrity and cleanup.

## Limits

Mounted files may be available to other processes while unlocked. Original third-party logs, previously synchronized phones, backups, snapshots and external model providers are outside this local protection. Loss of keys can prevent recovery. A user-held recovery key requires a separate design.

## Implementation map

The public agent starts locked. It owns authentication, mount lifetime and revocation. Run the existing services in a disposable process scoped to one mounted directory. Closing the process invalidates cached records, local API tokens, open client connections and in-flight tasks together. Do not expose an unlocked worker after supervisor death. Never allow the worker to create a fallback directory under an absent mount.

| Responsibility | Files | Verification |
| --- | --- | --- |
| Platform storage | agent/src/vault, agent/build.rs | Key access, cancellation, detach, reattach and database crash recovery |
| Lifetime | agent/src/main.rs, ipc.rs, mac_signals.rs | Locked startup, expiry, lock during unlock, worker death |
| Data boundaries | records.rs, follow.rs, settings.rs, database.rs, host.rs | Per-space data, config, workspace, phone tokens, database, temp files and ingest |
| UI | app/src/main.ts, preload.ts, renderer.tsx, ui | Lock screen, fresh state, no stale chat or tracker |
| Upgrade | agent/src/vault | Resumable verified encrypted import and ambiguity review |

The application cannot distinguish all personal content within a work session. Treat assignments as a user decision. Do not route old combined graphs by the presentation label. The current memory-model.ts treats absent labels as Work. A mixed legacy database must be preserved separately until reviewed.

On macOS, run `bash scripts/test-memory-image-mac.sh /path/to/postgres/bin` with pgvector installed to test a temporary volume, abrupt database shutdown and recovery, rejected credentials and the absence of a test string in the encrypted image. This exercise does not access production database files or verify the interactive Keychain prompt.

## Implementation and test notes

The portable `Storage` interface owns container discovery, activation, health checks and closure. The Rust supervisor uses Unix sockets and a short-lived worker today. A Linux implementation can supply a new storage provider and session events. Windows also needs a process and IPC adapter for the existing Unix agent. The Electron controls use the same messages independently of the native authentication provider.

On macOS the Swift helper derives a separate disk password for each image using a user-presence-protected Secure Enclave key, a public peer and HKDF. Its lifetime pipe closes when the supervisor exits. The watcher identifies and ejects the image, including when its filesystem was unmounted separately. A busy filesystem produces a lock error. The supervisor refuses further unlocks until cleanup succeeds.

Source assignment is at the connector level. Unassigned sources stay off. Do not mix projects from different spaces within one assigned source. The encrypted queue covers line-based log sources after a clean lock in this run. A public key and hashed offsets stay in RAM. Snapshot readers and screen capture wait for an open space. The original mixed graph and settings are preserved in Earlier memory. There is no automatic import of its individual records into the new spaces.

### Automated verification

- Run `cargo test --locked -p construct-agent --lib --test vault --test run_binary --test chat_files --test chat_logs` for the backend. The test-only service fixture exercises the worker without adding a runtime bypass.
- Run `cargo build --locked -p construct-agent` and then `python3 scripts/test-memory-service-mac.py` on macOS. This test uses a temporary copy of the agent and a temporary helper with a disposable credential. It exercises real encrypted APFS storage, migration, work and personal isolation, queue replay, PostgreSQL and crash cleanup.
- Run `npm run lint`, `npm run lint:ts` and `npm run test:unit` from `app`. Run the isolated Electron test in `app/tests/vault.spec.ts` against a packaged build.

### Interactive verification for release

Use a disposable macOS account on an Apple Silicon Mac. Confirm a fresh prompt on creation, reopening and switching, including immediately after logging in. Check Touch ID, password fallback with Touch ID disabled, cancellation, refusal and successful reopening after an app update. Lock the screen, suspend and leave the machine idle to confirm ejection. Hold an archive file open and verify that a failed eject cannot be mistaken for a completed lock. Do not enter a Mac password into Construct itself.
