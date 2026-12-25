# Renderer request audit and TanStack Query migration plan

**Desktop baseline `a1804d13`** · [Architecture](DESIGN.md) · [Bridge inventory](#bridge-inventory) · [Rollout](#rollout) · [Release criteria](#release-criteria)

## Implementation status

The renderer routes **100 of 100 invoke methods** through TanStack Query v5. The [typed bridge](../../app/src/ui/queries/bridge.ts) separates 34 reads from 67 commands. Vault status and actions use the same method. The 11 push subscriptions still have explicit disposers. The [coverage test](../../app/unit/renderer-coverage.test.ts) compares the adapter and call sites with preload and rejects direct renderer access.

The [client factory](../../app/src/ui/queries/client.ts) isolates windows and unlocked sessions. [Imperative commands](../../app/src/ui/queries/commands.ts) use scoped mutations, drop arguments after dispatch and remove settled records. [Chat](../../app/src/ui/ChatProvider.tsx) isolates token updates from navigation. Suggestions and Time Tracker share one [list schedule](../../app/src/ui/queries/suggestions.ts). A confirmed erasure resets affected queries, chats, scroll positions and suggestion drafts. [Lifetime tests](../../app/unit/request-lifetime.test.ts) exercise stalled reads, rejected sends, repeated deletes and erasure. [Session tests](../../app/unit/renderer-queries.test.ts) cover 50 lock cycles under Strict Mode.

A page that polls keeps what it shows. Query clears the error of a read that never succeeded when the next one starts, so polled pages take their failure from [useShownError](../../app/src/ui/queries/failure.ts), which holds it until that read settles. Memory says so when a profile it had read can no longer be read. Known name matches stay while the agent matches a changed request. A recount keeps the previous frame of the same layout while the agent reads the history. The [background read tests](../../app/unit/background-reads.test.ts) pass on the baseline hooks and on the migrated ones. [Suggestion status tests](../../app/unit/suggestion-status.test.tsx) cover an unknown status, a replaced agent and a failed preview.

An idle page makes no repeated reads beyond its schedule. A Memory profile check that finds the same version does not read the cards again. A covered Dashboard stops retrying the history, and an open one retries it without reporting a failure. The [idle page tests](../../app/unit/idle-pages.test.tsx) cover these cases, and the recommendation, session, chat list and erasure cases found in review.

The migrated UI has **60 `useEffect` calls in 31 files**, five layout effects and zero direct `setInterval` calls. Remaining effects handle events, workflow transitions, external resources and UI synchronization. Main-process polling is outside this migration.

### Measurements

Two production renderer builds used the same Electron harness and synthetic data. Each version ran twice in alternating order with four warm-ups and 20 measured navigation cycles per run. Other tests were running on the desktop. These are local observations, with 40 samples per page and version.

| Page ready after navigation | Baseline p50 / p95 | Migrated p50 / p95 |
|---|---|---|
| Memory cards | 31 / 56 ms | 31 / 57 ms |
| Empty tracker | 30 / 65 ms | 32 / 55 ms |
| Settings tabs | 31 / 55 ms | 31 / 54 ms |

Each 20-cycle run went from 40 settings reads to 20. Dashboard document and setup reads stayed at 40 and 20 respectively. Memory and Dashboard reuse successful settings snapshots for 15 seconds. Settings checks on entry. There is no clear latency improvement in this sample. The production Vite renderer JavaScript increased from 494.81 to 510.51 kB gzip.

Run the [opt-in Electron profile](../../app/tests/renderer-lifetime.spec.ts) from `app` after `npm run package` with the test worker toolchain available.

```sh
CONSTRUCT_PROFILE_RENDERER=1 CONSTRUCT_PROFILE_CYCLES=150 npx playwright test tests/renderer-lifetime.spec.ts
```

The profile navigates Memory, My tracker, Settings, Suggestions and Status. It collects garbage before sampling every ten cycles and after 65 seconds idle. It compares heap constructor counts in memory and asserts that document, DOM node and listener counts return to their warm range. It does not measure main-process allocations, native images or every user workflow. Clearing a renderer cache cannot stop IPC already received by main.

## Baseline and gaps

The following audit describes commit `a1804d13`. At that revision, while the agent was running, [useSuggestions](../../app/src/ui/useSuggestions.ts) and [LogMyTime](../../app/src/ui/LogMyTime.tsx) each scheduled the same list read every five seconds. Sharing one schedule and deriving the button with `timeCardOf` takes the nominal steady rate from 24 to 12 scheduled reads per minute while both are mounted, excluding initial loads, commands and focus. This estimate applies only to scheduled suggestions reads.

A TypeScript syntax walk of [preload](../../app/src/preload.ts) and the [renderer UI](../../app/src/ui) found **100 invoke methods at 135 request call sites** and **11 subscriptions at 11 sites**. All 111 exposed methods are used. The scan counted multiline property calls and local aliases of `window.constructAgent`. The browser-opened subscription also sends a readiness signal internally. No direct renderer fetch, XHR or WebSocket call was found. The main process and tray are separate consumers.

| Priority | Evidence | Change and failure test |
|---|---|---|
| P0 | [Memory card queue](../../app/src/ui/useMemory.ts) drops waiting starters on [delete](../../app/src/ui/useMemory.ts) and [profile reload](../../app/src/ui/useMemory.ts). Completion can start another read after unmount. | Keep the four-card cap. Cancel and settle queued callers on deletion, version change, unmount and lock. Never drain into a retired queue. Test with six reads and a stalled bridge. |
| P0 | [Chat](../../app/src/ui/useChat.ts) ends a refused send but has no rejection handler. [Delete-all waiters](../../app/src/ui/useChat.ts) stay registered after timeout until every live call ends. | Release live IDs on rejected sends and terminal events. Remove each waiter on timeout, success or disposal. Preserve the distinction between accepted send and completed stream. Test missing terminal events and repeated deletion. |
| P0 | [Main](../../app/src/main.ts#L242) rejects outdated workspace replies. A new cache above the gate could retain data across lock and unlock. | Keep the gate separate. Test lock during a read, a queued write, a streamed answer and feedback capture. Unlock with a new client and check that old data never appears. |
| P1 | [Dashboard document](../../app/src/ui/useDashboard.ts), [setup](../../app/src/ui/useDashboardSetup.ts) and suggestions use intervals without a per-tick in-flight guard. [Status](../../app/src/status-poller.ts) already guards overlap. | Hold replies past two periods, assert one active read per key and retain one follow-up refresh if a write changed data. |
| P1 | [Settings](../../app/src/ui/SettingsPage.tsx), [consent](../../app/src/ui/useConsentQuestion.ts), Dashboard and Memory independently read settings. [Memory tracker](../../app/src/ui/memory-tracker.ts) repeats document and widget access. | Share keys only for equivalent inputs. Race an old read against a save and tray toggle. Verify field-level updates across screens without overwriting dirty controls. |
| P1 | [Update](../../app/src/ui/UpdateItem.tsx), [browser](../../app/src/ui/WebBrowserPage.tsx) and [link panel](../../app/src/ui/useLinkPanel.ts) subscribe and then apply an initial async snapshot. [VaultGate](../../app/src/ui/VaultGate.tsx) already guards against a newer push. | Resolve the initial read last. Newer pushed state must win. Test unsubscribe and remount under Strict Mode. |
| P1 | [Model test](../../app/src/ui/ModelSettingsForm.tsx) and [memory check](../../app/src/ui/MemoryCheckBlock.tsx) release listeners in finally. A hung request can keep the old listener after navigation. | Detach the view on unmount. Use an operation owner if the check continues elsewhere. Test rejection, cancellation, no reply and a second run. |
| P2 | [Positions](../../app/src/ui/ChatPage.tsx), [suggestion drafts](../../app/src/ui/useSuggestions.ts) and [progress](../../app/src/ui/useRunProgress.ts) can retain IDs over long sessions. The [parked tracker](../../app/src/ui/LinkPanel.tsx) can remain mounted while hidden. | Drop temporary position aliases and deleted IDs, prune empty drafts, retain unsent edits across navigation, expire inactive progress and explicitly pause covered pages. |

**What was reproduced.** A temporary isolated harness ran the baseline hook functions with fake React refs, timers and a delayed bridge. After one successful deletion and completion of all four active card calls, two of six callers remained pending with no queued starter. In a separate run, releasing one active read after cleanup started a fifth. Three simulated chat delete timeouts without a terminal event left three waiters. These observations establish broken cleanup paths. Unreachable pending promises can still be garbage collected. Actual retained heap and user-visible performance require the Electron measurements below.

The baseline desktop unit suite passed 1,605 tests across 92 files with local test sockets enabled.

## Effect review at baseline

At the baseline there were **80 `useEffect` calls across 38 files** and **5 `useLayoutEffect` calls**. Of the 80, 31 directly contain an invoke, four more directly register a bridge subscription only, and 45 have neither directly. The last group includes helpers such as `read`, `look`, `load` and `readNode` that perform IPC. Direct counts are a lower bound for migration work.

| Treatment | Examples | Intended outcome |
|---|---|---|
| Replace read effects | `useAgentStatus`, `useSuggestions`, `LogMyTime`, `useDashboard`, `useMemory`, `useSessions`, `useRecommendations`, settings and capabilities | Express dependencies in keys and enabled conditions. Remove redundant timers, promise maps, mirrored results, loading flags and manual ordering only after equivalent race tests pass. |
| Split mixed effects | Vault, update, browser, panel, phone offer, feedback bootstrap, setup, progress and erasure | Observe reads with queries. Use mutations for commands, keep event disposers, expiry clocks, workflow transitions and guarded auto-starts. |
| Keep external synchronization | [BrowserBox](../../app/src/ui/BrowserBox.tsx), [useSize](../../app/src/ui/useSize.ts), [useNarrow](../../app/src/ui/useNarrow.ts), [chat scrolling](../../app/src/ui/ChatPage.tsx), canvas drawing, focus and shortcuts | Preserve observer disconnects, frame cancellation and listener removal. Clear the [drag timer](../../app/src/ui/ChatDock.tsx#L94) on unmount. Layout effects stay where paint order matters. |
| Review local state separately | App startup latch, responsive dock, address drafts, delayed loaders, suggestion reply state | Derive pure display values in render. Keep intentional history and drafts. Profile before moving live state closer to consumers. |

### Render cost outside requests

At the baseline, [App](../../app/src/ui/App.tsx) called both `useChat` and `useSuggestions` in the workspace. Each reducer update for a streamed token and each suggestion draft keystroke can therefore rerender the workspace. Profile the sidebar and active page during a long answer and rapid typing. Move the stream reducer into a persistent chat owner with separate subscriptions for active messages and sidebar metadata. Keep suggestion drafts in a workspace-lifetime owner read only by the editor. The sidebar should observe only its derived count. Keep these changes separate from the request conversion so the profiler can attribute any improvements.

## Bridge inventory

The target covers **every renderer invoke**. A query is a repeatable read. A mutation is an explicit command, including native window operations. The inventory has 34 read methods and 67 command methods. The vault API appears in both columns because the action selects the behavior. A notification is a subscription with a disposer. Preserve the existing hook-facing result contracts while replacing their internals.

| Domain | Queries | Mutations |
|---|---|---|
| Vault and shell | `memoryVault` (status), `getNeedsMove`, `getUserName`, `getStatus` | `memoryVault` (unlock, lock, privacy), `trayListening` (consumes a waiting target) |
| Settings | `getSettings`, `checkClaudeCode`, `getBrowserChat`, `hasNpx` | `saveModel`, `removeKey`, `testModel`, `saveHarness`, `saveFlowModel`, `saveSpendCap`, `saveCollection`, `saveReads`, `answerCollection`, `setBrowserChat` |
| Memory and erasure | `getMemoryProfile`, `getMemoryVersion`, `getMemoryNode`, `matchMemoryNames`, `getErasing`, `getMemoryClient` | `deleteMemoryFact`, `eraseEverything`, `connectMemoryClient`, `disconnectMemoryClient`, `runMemoryCheck`, `cancelMemoryCheck` |
| Dashboard | `getDashboardDocument`, `getDashboardNumbers`, `getDashboardSummary`, `getDashboardSessions`, `getDashboardSetup`, `getRecommendations` | `changeDashboardProject`, `forgetDashboardActivity`, `startDashboardSetup`, `cancelDashboardSetup` |
| Suggestions | `getSuggestions`, `getSuggestionProgress`, `previewSuggestion`, `canContinueSuggestion` | `makeTimeCard`, `dismissSuggestion`, `closeSuggestion`, `replyToSuggestion`, `chooseSuggestion`, `continueSuggestion`, `instructSuggestion` |
| Chat | `listConversations`, `getConversation` | `sendMessage`, `stopAnswer`, `stopAllAnswers`, `deleteConversation` |
| Phones | `getPhonePairingStatus`, `listPhones` | `openPhonePairing`, `closePhonePairing`, `unpairPhone` |
| Feedback | `getFeedbackDraft`, `getFeedbackContext`, `getFeedbackPicture` | `openFeedback`, `saveFeedbackDraft`, `sendFeedback`, `sizeFeedback`, `closeFeedback`, `setFeedbackPage` |
| Updates and OS | `getUpdateState` | `checkForUpdate`, `installUpdate`, `openLink`, `openPane`, `copyText` |
| Glasshouse | State comes from show and events | `showGlasshouse`, `hideGlasshouse`, `goGlasshouse`, `stepGlasshouse`, `selectGlasshouseTab`, `closeGlasshouseTab` |
| Browser | `getBrowser` | `showBrowser`, `hideBrowser`, `goBrowser`, `toggleBookmark`, `openInBrowser`, `stepBrowser`, `newBrowserTab`, `selectBrowserTab`, `closeBrowserTab` |
| Link panel | `getLinkPanel` | `openInPanel`, `showLinkPanel`, `hideLinkPanel`, `stepLinkPanel`, `closeLinkPanel` |

| Event ownership | Subscription methods |
|---|---|
| Gate and workspace | `onVaultChanged`, `onTrayShow`, `onBrowserOpened`, `onCollectionChanged`, `onUpdateState` |
| Active native view or panel | `onBrowserState`, `onGlasshouseState`, `onLinkPanelState` |
| Stream and operation owners | `onChatEvent`, `onTestProgress`, `onMemoryCheckProgress` |

## Polling and retention decisions

Preserve current timing first. Pause page polling when parked or invisible. Use a single explicit resume refresh for visible stale data. Continue safety-critical deadlines and required command completion tracking independently of page visibility. A disabled query can retain an observer. Unmount unneeded observers and dispose private data at scope boundaries.

| Resource | Schedule and safeguards |
|---|---|
| Status and consent | Status every 3 s plus guarded manual refresh. Consent starts on a running PID, allows 10 retries 3 s apart and must let startup proceed after the first failure. A different PID resets the failure budget. |
| Suggestions and progress | List every 5 s while running. Preserve time-card focus refresh. Progress every 2 s for relevant runs plus one final opened-run read. Merge by session and sequence with the [200-entry bound](../../app/src/suggestions-protocol.ts#L628). Stop on unsupported command. Retain the 300 ms preview debounce. |
| Dashboard | Document every 2 s, counts every 15 s, retry reading history after 2 s. A background failure keeps last-good data. Preserve same-shape display on rename or hide. Never show another date's data. Keep the previous complete frame while a new batch settles, then release it. Stop the history retry when no page observes the counts. |
| Dashboard setup | One read on entry, 1 s while running. Share between Settings and onboarding. Guard automatic start. Cancel stays pending until the agent stops. |
| Memory | Version every 3 s while open and ready. Read version before profile. Recount two tracker weeks every 15 s, retry unfinished matches on the version cadence. Limit visible card requests to four and prioritize fresh detail. |
| Recommendations | Keep [afterLook](../../app/src/ui/useRecommendations.ts) and existing cards. Wait 2 s while working, 30 s if unavailable and 5 min after completion. Recompute day bounds at local date rollover. Avoid automatic focus or retry calls that could trigger model work. A return to the window reads again only when the current wait has passed. |
| Sessions and phone roster | Sessions use 20 rows, returned next offset and one outstanding More request. Release pages on dialog close. Roster uses actual cursor every 5 s while pairing. Offer status every 1 s until expiry or inactive. Invalidate all affected pages after unpair. |
| Chat and erasure | Retry the initial chat list every 2 s until successful. On agent recovery replace a read still under way, since it may yet fail. Preserve the [bounded busy retry](../../app/src/ui/chat-delete.ts) after stopping answers. Erasure checks on startup and Settings entry, then every 1 s while waiting with a 180 s deadline. Retain the original refusal if the operation continues. |

## Rollout

Each step is independently reviewable. Move every consumer of the same resource together. Remove obsolete pollers and mirrors in that step. Keep the public hook or component contract stable so a failed step can be reverted without dual reads.

| Step | Deliverable and dependencies | Exit check |
|---|---|---|
| 0. Baseline and cleanup | Record the performance scenario below. Add failing lifecycle tests for the three reproduced cases plus send rejection. Fix cleanup before replacing the affected hooks. | Every caller settles once. Zero new queue starts after disposal and zero timed-out waiters. |
| 1. Foundation | Pin v5, introduce scoped providers and an injected typed adapter, test offline IPC, rejection mapping and retirement. Cover gate bootstrap, lock, status, shell metadata and tray handshake. | Lock/unlock and Strict Mode tests pass. No private query or command crosses workspaces. |
| 2. First shared feature | Migrate suggestions list, time card, commands, previews and progress together. Keep drafts local to the workspace and subscribe the sidebar only to the count. | One list schedule. No duplicate run after double click. Failed instruction retains draft. Test agent stop during a poll. |
| 3. Settings and operations | Consolidate settings, consent, onboarding, browser chat, model and memory checks, memory clients, phone pairing and erasure. Connect invalidation to remaining consumers through their existing hooks. | No credential retained in mutation state. Tray changes propagate. Offer closes after open, including a fast exit. Erasure survives leaving Settings. |
| 4. Dashboard and tracker | Share document and count options with Memory. Migrate setup, recommendations, sessions and ordered project writes. Gate parked panel activity. | Preserve loading, partial failure, project edits, exact periods and pagination. Compare widget fan-out against baseline. |
| 5. Memory | Replace node promise map with keyed queries plus a disposable limiter. Migrate version, profile, matching and ordered forget operations. | No resurrection after delete and no queue growth under rapid scrolling, repeated reloads or navigation. |
| 6. Chat | Keep [chatReducer](../../app/src/ui/chat-state.ts) for live threads. Move canonical list ownership to Query, remove the duplicate list from the reducer, and hydrate a thread only once from a transient detail read. Migrate send, stop and delete commands. | Concurrent streams survive page changes. No cached transcript copy or list request per token. Delete-all, refusal, timeout and missing-terminal cases pass. |
| 7. Remaining commands and enforcement | Cover updates, native views, links, clipboard and feedback. Coalesce resize traffic, order hide after show and serialize draft saves with one replaceable pending value. Flush before close and prevent stale saves after send. | No raw bridge access outside the adapter and event boundary. All 100 invokes and 11 subscriptions accounted for. Retain [main tray polling](../../app/src/collection-tray-view.ts#L198). |

## Release criteria

1. **Coverage and behavior.** Type-check an exhaustive registry against `keyof ConstructAgentApi` and restrict direct `window.constructAgent` access in UI code. Use fresh clients, fake timers and deferred promises per test. Run desktop lint, type checks, unit tests and the relevant [Electron specs](../../app/tests), especially vault, consent, log-my-time, suggestions, dashboard, memory, chat, phone-pairing, feedback and your-data.
2. **Work and response time.** Use the same packaged build mode, fixture, time zone and window size before and after. Count calls, simultaneous reads, payload sizes and React commits by domain. Compare startup and page-ready p50 and p95 across repeated runs. Investigate regressions beyond baseline variance before shipping. Expect one scheduled suggestions read per 5 s, zero page polls while covered and no full workspace commit for an unchanged status.
3. **Resource lifetime.** Run 50 cycles of navigating Dashboard, opening sessions, scrolling Memory, switching chats, closing feedback, pairing and locking. Repeat with slow replies, rejected IPC, offline OS state, a PID change and a pushed event arriving before a snapshot. After requests settle and the longest configured inactive lifetime passes, require zero retired observers, listeners, timers, waiters, queued work, pending mutations and old-session cache entries. Count IPC handlers in preload and main as well as renderer resources.
4. **Heap verification.** Warm up five cycles, then compare forced-GC test snapshots after cycles 5, 25 and 50 using synthetic data. Inspect renderer heap, detached DOM, canvases, external buffers and main-process memory separately. Compare retained object paths with an idle control. Any growth tied to retired sessions, old payloads or repeated operations blocks release. A stable process RSS alone cannot establish cleanup.
5. **Privacy.** Insert synthetic canaries into model keys, prompts, messages, QR offers and screenshots. Inspect query keys, mutation variables, retained results, error objects and logs. After lock or erasure, resolve old promises and check both the UI and cache for reappearance. Keep heap dumps local and disposable.

## Decisions still requiring evidence

- **Main-process feedback drafts.** Preserve intentional draft recovery on ordinary close. Decide separately whether lock and erasure should discard unsent feedback. Clearing the renderer cache cannot enforce this.
- **Session list size.** Preserve existing scrollback on More. Measure the largest supported dialog. If active pages exceed the agreed memory budget, introduce bidirectional paging and scroll restoration before applying a hard page cap.
- **Transport cancellation.** Measure abandoned work through main deadlines. Add explicit cross-process cancellation for expensive operations that continue materially beyond their owners. Keep generation checks even with cancellation.
- **Cache budgets.** Review the [current values](DESIGN.md#32-component-model) on representative profiles. Tune from observed hit rate, retained size and latency. Do not trade away vault isolation or command ordering for a higher cache hit rate.
