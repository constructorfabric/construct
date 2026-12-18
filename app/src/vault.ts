import path from 'node:path';
import { isRecord, parseLine } from './agent-json';
import { agentSocketPath, callSocket } from './agent-socket';
import { autoLockMinutes, vaultSources } from './vault-protocol';
import type { Routes, VaultStatus } from './vault-protocol';

const closed: VaultStatus = { state: 'locked', space: null, migration: false, routes: {} };
const unavailable: VaultStatus = { ...closed, state: 'error' };

function validMinutes(value: unknown): value is number {
  return autoLockMinutes.some((minutes) => value === minutes);
}

function validRoutes(value: unknown): value is Routes {
  return (
    isRecord(value) &&
    !Array.isArray(value) &&
    Object.entries(value).every(
      ([source, space]) =>
        vaultSources.some((known) => source === known) &&
        (space === 'work' || space === 'personal'),
    )
  );
}

export function vaultCommand(input: unknown): string | null {
  if (!isRecord(input)) return null;
  switch (input.action) {
    case 'status':
      return 'memory-lock-status';
    case 'lock':
      return 'memory-lock';
    case 'migrate':
      return 'memory-migrate';
    case 'review':
      return 'memory-review';
    case 'privacy':
      return typeof input.enabled === 'boolean' && validMinutes(input.minutes)
        ? 'memory-privacy ' + JSON.stringify({ enabled: input.enabled, minutes: input.minutes })
        : null;
    case 'unlock':
      return input.space === 'work' || input.space === 'personal'
        ? 'memory-unlock ' + JSON.stringify({ space: input.space })
        : null;
    case 'routes':
      return validRoutes(input.routes) ? 'memory-routes ' + JSON.stringify(input.routes) : null;
    default:
      return null;
  }
}

function parsePrivacy(privacy: unknown): VaultStatus['privacy'] {
  if (privacy === undefined) return undefined;
  if (
    !isRecord(privacy) ||
    typeof privacy.enabled !== 'boolean' ||
    typeof privacy.asked !== 'boolean' ||
    !validMinutes(privacy.minutes) ||
    (!privacy.asked && !privacy.enabled)
  )
    throw new Error('invalid privacy settings');
  return { enabled: privacy.enabled, asked: privacy.asked, minutes: privacy.minutes };
}

export function parseVault(line: string): VaultStatus {
  const {
    state,
    space,
    migration,
    routes,
    owners,
    archive,
    archivePath,
    error,
    privacy,
    existing,
  } = parseLine(line);
  if (
    (state !== 'locked' &&
      state !== 'unlocked' &&
      state !== 'locking' &&
      state !== 'unlocking' &&
      state !== 'error') ||
    (space !== 'work' && space !== 'personal' && space !== 'review' && space !== null) ||
    (state === 'unlocked' && (space === null || migration)) ||
    (space === 'review' && (typeof archivePath !== 'string' || !path.isAbsolute(archivePath))) ||
    typeof migration !== 'boolean' ||
    (existing !== undefined && typeof existing !== 'boolean') ||
    !validRoutes(routes) ||
    (owners !== undefined && !validRoutes(owners)) ||
    (archive !== undefined && typeof archive !== 'boolean')
  )
    throw new Error('invalid vault status');
  return {
    state,
    space: state === 'unlocked' ? space : null,
    migration,
    privacy: parsePrivacy(privacy),
    existing,
    routes,
    owners,
    archive,
    archivePath: space === 'review' && typeof archivePath === 'string' ? archivePath : undefined,
    error: typeof error === 'string' ? error : undefined,
  };
}

export async function callVault(command: string): Promise<VaultStatus> {
  const socket = path.join(
    path.dirname(agentSocketPath(process.env, process.platform)),
    'vault.sock',
  );
  const deadlineMs =
    command === 'memory-lock-status'
      ? 3_000
      : command === 'memory-lock'
        ? 30_000
        : command === 'memory-migrate'
          ? 3_600_000
          : 180_000;
  return parseVault(await callSocket(socket, command, { deadlineMs, maxReplyChars: 8192 }));
}

/** The main process owns the session, including when the window is closed or suspended.
 * A lock supersedes even an unanswered Touch ID prompt or a slow status read. */
export class Vault {
  private version = 0;
  private pending = false;
  private polling = false;
  current: VaultStatus = unavailable;
  constructor(
    private readonly call: (line: string) => Promise<VaultStatus>,
    private readonly changed: (next: VaultStatus, previous: VaultStatus) => void,
  ) {}

  private publish(next: VaultStatus): void {
    const previous = this.current;
    if (JSON.stringify(next) === JSON.stringify(previous)) return;
    this.current = next;
    this.changed(next, previous);
  }

  async poll(): Promise<void> {
    if (this.pending || this.polling) return;
    const version = this.version;
    this.polling = true;
    try {
      const next = await this.call('memory-lock-status');
      if (version !== this.version) return;
      // Startup, agent replacement or an unlock from another client must never restore our UI.
      if (next.state === 'unlocked' && next.space !== this.current.space) {
        await this.run({ action: 'lock' });
      } else {
        this.publish(next);
      }
    } catch {
      if (version === this.version) this.publish(unavailable);
    } finally {
      this.polling = false;
    }
  }

  async run(input: unknown): Promise<VaultStatus> {
    const line = vaultCommand(input);
    if (line === null || line === 'memory-lock-status' || (this.pending && line !== 'memory-lock'))
      return this.current;
    const wasOpen = this.current.state === 'unlocked';
    const privacy = line.startsWith('memory-privacy ');
    const saving = privacy || line.startsWith('memory-routes ');
    const initial =
      privacy && this.current.state === 'locked' && this.current.privacy?.asked === false;
    if (saving && !wasOpen && !initial) return this.current;
    const version = ++this.version;
    this.pending = true;
    if (!saving) {
      this.publish({
        ...closed,
        state: line === 'memory-lock' ? 'locking' : 'unlocking',
        migration: this.current.migration,
      });
    }
    try {
      if (wasOpen && !saving && line !== 'memory-lock') {
        const result = await this.call('memory-lock');
        if (version !== this.version) return this.current;
        if (result.state !== 'locked') throw new Error('memory still open');
      }
      const next = await this.call(line);
      if (version === this.version) {
        if (
          next.state === 'unlocked' &&
          (saving
            ? next.space !== this.current.space
            : !isRecord(input) ||
              next.space !== (input.action === 'review' ? 'review' : input.space))
        )
          throw new Error('wrong memory space');
        this.publish(next);
      }
    } catch {
      if (version === this.version) this.publish(unavailable);
    } finally {
      if (version === this.version) this.pending = false;
    }
    return this.current;
  }
}
