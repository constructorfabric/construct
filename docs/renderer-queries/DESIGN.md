---
description: Ownership, caching and disposal of Electron renderer requests with TanStack Query v5.
status: DRAFT
version: 1
prd: PRD pending
---

# Technical Design — TanStack Query in the Construct renderer

<!-- toc -->

- [1. Architecture Overview](#1-architecture-overview)
  - [1.1 Architectural Vision](#11-architectural-vision)
  - [1.2 Architecture Drivers](#12-architecture-drivers)
  - [1.3 Architecture Layers](#13-architecture-layers)
- [2. Principles & Constraints](#2-principles--constraints)
  - [2.1 Design Principles](#21-design-principles)
  - [2.2 Constraints](#22-constraints)
- [3. Technical Architecture](#3-technical-architecture)
  - [3.1 Domain Model](#31-domain-model)
  - [3.2 Component Model](#32-component-model)
  - [3.3 API Contracts](#33-api-contracts)
  - [3.4 Internal Dependencies](#34-internal-dependencies)
  - [3.5 External Dependencies](#35-external-dependencies)
  - [3.6 Interactions & Sequences](#36-interactions--sequences)
  - [3.7 Database schemas & tables](#37-database-schemas--tables)
  - [3.8 Deployment Topology](#38-deployment-topology)
- [4. Additional context](#4-additional-context)
- [5. Traceability](#5-traceability)

<!-- /toc -->

- [ ] `p1` - **ID**: `cpt-cf-construct-design-renderer-queries`

All renderer requests use TanStack Query v5. Each read has a cache owner and commands have explicit lifetimes. React owns subscriptions, live chat deltas and UI state. The [audit and migration plan](migration-plan.md) records the baseline, all 100 invoke methods, 11 subscriptions, implementation status and measurements.

## 1. Architecture Overview

### 1.1 Architectural Vision

The [React 19 entry point](../../app/src/renderer.tsx) renders a Strict Mode tree for either the feedback window or [VaultGate](../../app/src/ui/VaultGate.tsx). The gate mounts [App](../../app/src/ui/App.tsx) when the workspace is available. App owns startup, agent status and consent. Its workspace keeps chat, suggestions, erasure and the link panel alive as pages change. Dashboard also mounts in a chat panel where another page can cover it without unmounting it.

The UI calls a typed Electron bridge. The main process validates requests, manages native views and talks to the local agent. The change belongs between React and [preload](../../app/src/preload.ts). The renderer gets a single way to share reads and supervise commands. Existing main-process sockets, tray polling, network calls, Rust and mobile clients stay in their current processes.

### 1.2 Architecture Drivers

#### Functional Drivers

| Driver                    | Design response                                                                                         | Verification                                |
| ------------------------- | ------------------------------------------------------------------------------------------------------- | ------------------------------------------- |
| Complete request coverage | Typed query or mutation for every invoke, including imperative commands and status reads during startup | Compare preload and adapter keys in CI      |
| Cross-page continuity     | Separate live operations from page observers                                                            | Switch pages during chat, erasure and setup |

#### NFR Allocation

| Quality attribute       | Design response                                                               | Verification                                                           |
| ----------------------- | ----------------------------------------------------------------------------- | ---------------------------------------------------------------------- |
| Vault isolation         | Private cache lifetime ends as soon as workspace access ends                  | Lock with delayed replies, unlock, verify fresh state                  |
| Low idle cost           | One polling owner per resource, visibility gates, selective subscriptions     | Count bridge calls and React commits in a repeatable session           |
| Bounded memory          | Cancel queued work, settle all callers, release unused observers and payloads | Check live resource counts and retained heap after repeated navigation |
| Correctness under races | Keep domain ordering, capability checks and last-good data rules              | Resolve requests out of order, reject IPC, restart agent               |

### 1.3 Architecture Layers

- [ ] `p1` - **ID**: `cpt-cf-construct-tech-query-renderer`

```mermaid
flowchart TD
  UI[React pages and domain hooks] --> Q[Scoped queries and mutations]
  UI --> Local[UI state and live chat reducer]
  Q --> Adapter[Typed renderer adapter]
  Adapter --> Bridge[Existing preload API]
  Bridge --> Main[Electron main]
  Main --> Agent[Local agent and native services]
  Main --> Events[Preload listeners with disposers]
  Events --> Q
  Events --> Local
```

## 2. Principles & Constraints

### 2.1 Design Principles

#### Ownership follows lifetime

- [ ] `p1` - **ID**: `cpt-cf-construct-principle-query-ownership`

One canonical copy per snapshot. Components read selected slices. Counts, formatted dates, filtered cards, maps and sets are projections. No effect mirrors a query into state. A draft is an intentional editable copy with an explicit reset boundary. A live chat thread owns its evolving messages after hydration. A background read may never overwrite a draft or a streaming answer.

#### Privacy and ordering come before reuse

- [ ] `p1` - **ID**: `cpt-cf-construct-principle-query-isolation`

Private data stays in process memory. No cache persistence, cross-window sharing, production query inspectors or payload logging. A late reply cannot repopulate a retired workspace. A completed delete cannot be undone by a read started earlier.

### 2.2 Constraints

#### Local IPC and cancellation

- [ ] `p1` - **ID**: `cpt-cf-construct-constraint-query-ipc`

[Electron invoke](https://www.electronjs.org/docs/latest/api/ipc-renderer#ipcrendererinvokechannel-args) returns a promise across a process boundary. The current API has no general cancellation channel. [Query cancellation](https://tanstack.com/query/latest/docs/framework/react/guides/query-cancellation) can suppress publication and stop work that consumes its signal. It cannot retract an invoke already sent. Preserve [socket deadlines and reply limits](../../app/src/agent-socket.ts#L195) and the explicit stop commands. For costly reads, consider a sender-scoped request ID and cancel channel only if traces show material work continuing after disposal. A socket close alone does not prove that the agent stopped computing.

#### React lifecycle

- [ ] `p1` - **ID**: `cpt-cf-construct-constraint-query-lifecycle`

[Strict Mode repeats effect setup and cleanup in development](https://react.dev/reference/react/useEffect). Subscription cleanup must be symmetric and idempotent. Use an explicit workspace transition for destructive teardown. An effect cleanup alone is insufficient evidence of a real lock. User commands never run inside a refetchable query function.

## 3. Technical Architecture

### 3.1 Domain Model

The source of truth is the TypeScript [ConstructAgentApi](../../app/src/agent-status.ts) and its protocol modules. Key families below are conceptual. Include every input that changes the answer, with stable primitive values and canonical day bounds. Put the session boundary in the client and scope agent-owned resources to a run generation. Keep status independent so it can detect restarts.

| Snapshot                                                                                     | Identity within the client                                                                                                          | Relationship and invariant                                                                                                          |
| -------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| [Vault](../../app/src/vault-protocol.ts) and status                                          | Gate status, workspace status                                                                                                       | A null vault means this platform runs without the gate. A transient unknown agent differs from a confirmed stop.                    |
| [Settings](../../app/src/agent-settings.ts)                                                  | Agent generation and settings                                                                                                       | Shared by consent, Settings, Dashboard and Memory. Keep first-start decisions and dirty fields local.                               |
| [Suggestions](../../app/src/suggestions-protocol.ts)                                         | List, progress per ID, preview per ID and option with input revision                                                                | Sidebar and time card select from the same list. Progress uses a cursor inside one record per ID.                                   |
| [Dashboard](../../app/src/dashboard-protocol.ts)                                             | Document, numbers or summary by semantic document revision, widget or sessions mode and exact day bounds, drill-down by full source | Memory reuses identical week reads. A project change invalidates dependent counts. Ignore problem-only changes for number identity. |
| [Memory](../../app/src/memory-protocol.ts)                                                   | Version, profile, node by profile revision and fact ID, matching by profile and tracker input revision                              | Retire prior revisions promptly. Never use the complete profile or names as a key.                                                  |
| [Chat](../../app/src/chat-protocol.ts)                                                       | List and transient detail by conversation ID                                                                                        | Live calls bind to call IDs in the reducer. Hydrate once, then release the detail query.                                            |
| [Phones](../../app/src/phone-protocol.ts) and [feedback](../../app/src/feedback-protocol.ts) | Roster by cursor, status by offer attempt, feedback reads by window                                                                 | Offer secrets and image buffers have short, explicit lifetimes.                                                                     |

A revision is a small opaque identifier assigned when the normalized result-affecting input changes. Compare inputs for equality, reuse a revision for equal inputs, and retire obsolete mappings. Never log raw keys, instructions, addresses, paths or private identifiers. Use a bounded per-owner revision for transient previews and filters containing user text. Include the owner ID to avoid collisions between two open previews.

### 3.2 Component Model

#### Window and workspace providers

- [ ] `p1` - **ID**: `cpt-cf-construct-component-query-lifetime`

##### Why this component exists

The window can survive several unlocks. Each unlock needs an independent private cache.

##### Responsibility scope

The gate owns a small client limited to vault status, vault actions and pre-unlock metadata. A nested provider creates a stable private client for each unlocked workspace or the lifetime of a no-vault workspace. The feedback renderer has its own client. Create clients once per owner, outside the render hot path. Route workspace lock and privacy commands back to the gate client explicitly. A change of privacy settings while still unlocked must preserve the session.

On leaving unlocked state, mark the scope closed synchronously, prevent new work, detach subscribers, settle queued reads, cancel queries and clear query and mutation caches. Release local drafts, progress, positions and stream state with that workspace. Check the captured generation before any delayed callback, queued command or cache write. Clearing a mutation cache cannot stop an executing command. Keep [main-process guards](../../app/src/main.ts#L236) and [native cleanup](../../app/src/main.ts#L962) authoritative. Use the same disposal contract in tests.

##### Responsibility boundaries

Suggestions use the running PID as their owner. Unknown status pauses their polling and keeps the last owner, so the list, run steps and previews stay on screen. The owner is tracked above the pages, so a page opened during an unknown status finds it too. When a new PID replaces a running one, the previous list stays until the new agent answers. A confirmed stop retires that owner and its list. Consent retries are keyed by PID until resolved. Other resources use workspace or view lifetimes and their existing refresh rules. The gate and native window state have separate lifetimes.

##### Related components (by ID)

Provides the session to `cpt-cf-construct-component-query-domains` and a disposal signal to `cpt-cf-construct-component-query-events`.

#### Domain queries and commands

- [ ] `p1` - **ID**: `cpt-cf-construct-component-query-domains`

##### Why readers share query definitions

A shared definition gives each reader the same identity, error handling and refresh policy.

##### Domain query responsibilities

The [queries directory](../../app/src/ui/queries) owns the client factory, typed bridge, shared options and command bindings. Feature hooks own their view-specific queries. Expose narrow hooks and named operations. Avoid a string-based generic RPC dispatcher.

Use `useQuery` for observed snapshots, `fetchQuery` for user-triggered and dependent reads, and `useInfiniteQuery` for session pages. Use `useMutation` or a scoped imperative mutation for commands. Keep effects for subscriptions, real lifecycle actions, DOM and external synchronization. The [method inventory](migration-plan.md#bridge-inventory) covers every exposed method.

| Policy      | Proposed starting point                                                                                                                                                                                                                                                                                                                                                                                       |
| ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Network     | [Always mode](https://tanstack.com/query/latest/docs/framework/react/guides/network-mode) for local IPC queries and mutations. Let main report external service errors. Never replay a queued command when internet returns.                                                                                                                                                                                  |
| Freshness   | Set `staleTime` to 15 seconds for Dashboard and Memory settings reads and Infinity for stable app metadata. Use explicit intervals for volatile state. Force a fresh read when a workflow requires it. Disable automatic focus and reconnect refresh globally. Refresh specific visible stale resources on resume.                                                                                            |
| Retention   | Set `gcTime` to 60 seconds for small shared snapshots, 15 seconds for small reusable detail results, and zero for sensitive or large transient query results. Unobserved mutations use a five-second collection interval. Pending mutations recheck on this interval, so zero would risk a tight timer loop. Reset mutation observers after consuming sensitive outcomes. Actively remove obsolete revisions. |
| Failure     | Default retries off. Preserve bounded startup retries, old-agent fallbacks and domain-controlled polling. Never auto-replay destructive or billable actions.                                                                                                                                                                                                                                                  |
| Concurrency | One polling owner per key. Other consumers use stable `select` functions without an interval. Gate reads with `enabled` and vary `refetchInterval` with job state. Coalesce manual refresh while busy. Serialize ordered writes by resource and separately reject duplicate submissions.                                                                                                                      |
| Rendering   | Keep JSON-compatible snapshots for structural sharing. Use stable selectors near consumers. Avoid subscribing the workspace to every progress tick, chat token or suggestion draft.                                                                                                                                                                                                                           |

[Inactive cache collection](https://tanstack.com/query/latest/docs/framework/react/guides/important-defaults) does not bound mounted data. [Polling timers belong to observers](https://tanstack.com/query/latest/docs/framework/react/guides/polling). A shared key alone does not eliminate staggered timers. [Mutation scopes](https://tanstack.com/query/latest/docs/framework/react/reference/functions/useMutation) order submissions but still execute both copies of a double click.

##### Domain boundaries

Keep protocol parsing and transport in their existing modules. Domain queries own repeatable data reads. Pages decide how to represent stale data, ongoing work and user feedback.

##### Domain dependencies

Uses the client from `cpt-cf-construct-component-query-lifetime` and receives updates from `cpt-cf-construct-component-query-events`.

#### Event and resource owners

- [ ] `p1` - **ID**: `cpt-cf-construct-component-query-events`

##### Why event order matters

Main can push a state change while an initial read is pending. External resources also need cleanup independent of cache freshness.

##### Event owner responsibilities

This layer subscribes once per active owner and releases all resources when its scope ends. Subscribe before reading initial state. A newer push takes precedence over an older pending snapshot. Cancel that snapshot and guard it with a revision before applying pushed data. Events carrying only a change signal invalidate the relevant key. Chat tokens and test-progress rows go to the live reducer or operation owner.

Register progress listeners before starting commands. Dispose on completion, rejection, cancellation and unmount, even if the command never replies. Order native show, hide and close commands, merge redundant resize events and keep only the latest pending bounds. Teardown commands must still reach main when a component disappears.

##### Event boundaries

Main remains responsible for native resources on renderer loss. The renderer owns disposal of its listeners and local timers.

##### Event dependencies

Receives retirement from `cpt-cf-construct-component-query-lifetime` and publishes confirmed changes to `cpt-cf-construct-component-query-domains`.

### 3.3 API Contracts

- [ ] `p1` - **ID**: `cpt-cf-construct-interface-query-bridge`

Keep the existing [global bridge type](../../app/src/bridge.d.ts), channel allowlist, sender checks, IPC validation and content security policy. The renderer adapter accepts a typed bridge for tests. Older agents may omit features. Preserve the current unsupported-command behavior.

| Boundary          | Contract                                                                                                                                                                                                                                                                                                                                                                                      |
| ----------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Read              | Return validated data, including legitimate nulls. Convert rejection and terminal protocol errors into sanitized typed errors inside the query function. Represent working, reading, refused, unsupported and unknown according to each protocol. Preserve the previous successful snapshot for transient background failures where the screen already does so.                               |
| Write             | Apply confirmed fields to the current snapshot. Cancel or fence older reads and reconcile affected keys after settlement, including partial failures. Preserve existing form drafts. A command result of false or null needs its own protocol interpretation.                                                                                                                                 |
| Sensitive payload | Keep credentials, QR offers, feedback images and message bodies out of mutation variables, keys, metadata and diagnostic errors. For sensitive commands pass an opaque operation ID, consume its input once from an owner-local slot, and release it on every exit. Transfer sensitive results directly to the intended short-lived owner. Avoid closures capturing entire forms or canvases. |
| Event             | Registration returns a disposer. Associate each listener with a session or operation. Route callbacks only while that owner is valid.                                                                                                                                                                                                                                                         |

### 3.4 Internal Dependencies

| Producer                             | Consumers and invalidation                                                                                                                                                                                                                                |
| ------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Settings writes, consent, tray event | Merge only acknowledged fields using the existing collection merge rules. Reconcile shared settings, status and collection-dependent views. Keep a bounded refresh while Dashboard needs changes from outside the window.                                 |
| Dashboard edit or setup completion   | Refresh document and affected counts, summaries, sessions and Memory tracker. Keep ordered edits and the last accepted document if a later edit fails.                                                                                                    |
| Suggestion command                   | Refresh the list and affected progress. Invalidate related tracker or Memory data when the action changes them. Keep the send guard until reconciliation.                                                                                                 |
| Forget activity or fact              | Reconcile tracker even when the second step fails. Remove deleted facts and owned nodes, retire matches, refresh profile and prevent resurrection by old requests.                                                                                        |
| Chat start, terminal event or delete | Coalesce list refreshes. Drop deleted detail and scroll entries. Never refetch the active transcript over a stream.                                                                                                                                       |
| Erasure                              | Keep the erasure coordinator alive above page changes. Reconcile settings and chats on every answer, including refusal. Reset affected queries and clear chat state, suggestion drafts and scroll positions on confirmed erasure. Active readers refetch. |

### 3.5 External Dependencies

The desktop package and lockfile pin `@tanstack/react-query` to 5.108.9. Use the existing React, Electron and TypeScript toolchain. Review bundle size and dependency changes. The renderer gains no new external data connection. The main process retains ownership of agent availability, provider calls and feedback delivery.

### 3.6 Interactions & Sequences

#### Snapshot, event and lock

**ID**: `cpt-cf-construct-seq-query-session`

```mermaid
sequenceDiagram
    participant UI as Workspace
    participant Q as Session client
    participant M as Preload and main
    UI->>M: Subscribe to state
    UI->>Q: Observe snapshot
    Q->>M: Read revision A
    M-->>UI: Newer state B
    UI->>Q: Fence A and publish B
    M-->>Q: Late reply A
    Q-->>UI: Keep B
    M-->>UI: Vault leaves unlocked state
    UI->>Q: Retire scope, cancel reads and clear caches
    UI->>M: Dispose listeners and release resources
    M-->>Q: Late command completion or rejection
    Note over Q: Closed scope cannot publish
```

#### Ordered change and recovery

**ID**: `cpt-cf-construct-seq-query-edit`

A project edit fences older polls and enters the dashboard mutation scope. Each accepted change publishes the returned document. A refusal ends the batch, keeps the accepted prefix and exposes the reason. Reconcile against the latest document before allowing an older count to replace newer results. A lost reply requires a read to discover the outcome before another user attempt.

### 3.7 Database schemas & tables

No database or persistence change. Cached data is disposable and reconstructed from main. Schema migrations, backup and replication are inapplicable. The existing main-process [feedback draft](../../app/src/feedback-window.ts#L146) survives ordinary window closure by design. Its lifetime on lock and erasure needs an explicit product decision independent of Query.

### 3.8 Deployment Topology

- [ ] `p2` - **ID**: `cpt-cf-construct-topology-query-desktop`

Ship domain changes in the desktop bundle, one owner at a time. No server, mobile, identity, infrastructure or compliance-policy change is proposed. Roll back a domain by restoring its former hook and removing its new observers together. Never run both polling paths in production.

## 4. Additional context

Capacity is dominated by payload size, active observers, open session pages and simultaneous widget reads. Start with the existing four background card slots and prioritize a directly opened node. Keep one active progress record per relevant suggestion with the existing 200-entry limit. Release closed details and images on exit. Use one settings snapshot and one suggestions schedule per workspace. Measure retained heap, IPC volume, render commits and time to usable content against the same fixture before revising budgets. The [verification plan](migration-plan.md#release-criteria) defines the acceptance checks. See the [measurements](migration-plan.md#measurements) for the observed costs and limits.

## 5. Traceability

Draft for review against desktop revision `a1804d13`. No parent PRD, ADR or feature set is registered for this work. The [audit and phased plan](migration-plan.md) links the current code, risks and tests. Proposed policy values remain subject to measurement.
