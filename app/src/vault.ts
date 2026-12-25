import path from 'node:path';
import { isRecord, parseLine } from './agent-json';
import { AgentTimeoutError, agentSocketPath, callSocket } from './agent-socket';
import { TEST_RUN_VARIABLE } from './agent-service';
import { autoLockMinutes, isFreshProfile } from './vault-protocol';
import type { VaultStatus } from './vault-protocol';

const unavailable: VaultStatus = { state: 'error' };

/** How many late status answers in a row close an open session. */
const maxLateAnswers = 3;

// Only unpackaged tests can run directly against a disposable worker.
export function vaultRequired(
  platform: NodeJS.Platform,
  packaged: boolean,
  env: NodeJS.ProcessEnv,
): boolean {
  return (
    platform === 'darwin' &&
    (packaged || env[TEST_RUN_VARIABLE] !== '1' || env.CONSTRUCT_TEST_VAULT === '1')
  );
}

function validMinutes(value: unknown): value is number {
  return autoLockMinutes.some((minutes) => value === minutes);
}

function privacyCommand(enabled: boolean, minutes: number): string {
  return 'memory-privacy ' + JSON.stringify({ enabled, minutes });
}

export function vaultCommand(input: unknown): string | null {
  if (!isRecord(input)) return null;
  switch (input.action) {
    case 'status':
      return 'memory-lock-status';
    case 'lock':
      return 'memory-lock';
    case 'unlock':
      return Object.keys(input).length === 1 ? 'memory-unlock' : null;
    case 'privacy':
      return typeof input.enabled === 'boolean' && validMinutes(input.minutes)
        ? privacyCommand(input.enabled, input.minutes)
        : null;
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
  const { state, error, privacy, existing } = parseLine(line);
  if (
    (state !== 'locked' &&
      state !== 'unlocked' &&
      state !== 'locking' &&
      state !== 'unlocking' &&
      state !== 'error') ||
    (existing !== undefined && typeof existing !== 'boolean')
  )
    throw new Error('invalid vault status');
  return {
    state,
    privacy: parsePrivacy(privacy),
    existing,
    error: typeof error === 'string' ? error : undefined,
  };
}

export async function callVault(command: string): Promise<VaultStatus> {
  const socket = path.join(
    path.dirname(agentSocketPath(process.env, process.platform)),
    'vault.sock',
  );
  const deadlineMs =
    command === 'memory-lock-status' ? 3_000 : command === 'memory-lock' ? 30_000 : 180_000;
  return parseVault(await callSocket(socket, command, { deadlineMs, maxReplyChars: 8192 }));
}

/** The main process owns the session, including when the window is closed or suspended.
 * A lock supersedes even an unanswered Touch ID prompt or a slow status read. */
export class Vault {
  private version = 0;
  private pending = false;
  private lockRequest: Promise<VaultStatus> | null = null;
  private polling = false;
  /** The status answers in a row that came too late. */
  private late = 0;
  // Registration can finish after the renderer's first status request.
  private readonly startupDeadline = Date.now() + 3000;
  current: VaultStatus = { state: 'starting' };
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
      this.late = 0;
      if (version !== this.version) return;
      // Startup, agent replacement or an unlock from another client must never restore our UI.
      if (next.state === 'unlocked' && this.current.state !== 'unlocked') {
        await this.run({ action: 'lock' });
      } else {
        this.publish(next);
      }
    } catch (error) {
      if (version !== this.version) return;
      // A computer that is busy answers late, and the session is still ours: dropping it here would
      // lock memory at the next answer, under the work that runs in it. An agent that is gone or
      // answers something else ends the session at once, and so does one that stays silent.
      if (error instanceof AgentTimeoutError && this.current.state === 'unlocked') {
        this.late += 1;
        if (this.late < maxLateAnswers) return;
      }
      if (this.current.state === 'starting' && Date.now() < this.startupDeadline) return;
      this.publish(unavailable);
    } finally {
      this.polling = false;
    }
  }

  run(input: unknown): Promise<VaultStatus> {
    const line = vaultCommand(input);
    // Closing a window, quitting and a system lock can happen together.
    if (line !== 'memory-lock') return this.execute(line);
    this.lockRequest ??= this.execute(line).finally(() => {
      this.lockRequest = null;
    });
    return this.lockRequest;
  }

  private async execute(line: string | null): Promise<VaultStatus> {
    if (line === null || line === 'memory-lock-status' || (this.pending && line !== 'memory-lock'))
      return this.current;
    const wasOpen = this.current.state === 'unlocked';
    const privacy = line.startsWith('memory-privacy ');
    if (privacy && !wasOpen) return this.current;
    const initialize = line === 'memory-unlock' && isFreshProfile(this.current);
    if (line === 'memory-unlock' && wasOpen) return this.current;
    const version = ++this.version;
    this.pending = true;
    if (!privacy) {
      this.publish({
        state: line === 'memory-lock' ? 'locking' : 'unlocking',
        privacy: this.current.privacy,
      });
    }
    try {
      if (initialize) {
        // Keep initial setup and opening in one transition. A lock can interrupt either step.
        const saved = await this.call(privacyCommand(false, 10));
        if (version !== this.version) return this.current;
        if (saved.state !== 'locked') throw new Error('unexpected initial privacy state');
        if (saved.error || !saved.privacy?.asked || saved.privacy.enabled) {
          this.publish({ ...saved, error: saved.error ?? 'Could not initialize privacy' });
          return this.current;
        }
      }
      const next = await this.call(line);
      if (version === this.version) {
        if (next.state === 'unlocked' && line !== 'memory-unlock' && !(privacy && wasOpen))
          throw new Error('unexpected unlock');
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
