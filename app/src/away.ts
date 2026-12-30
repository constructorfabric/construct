import { requiresAuthentication } from './vault-protocol';
import type { VaultStatus } from './vault-protocol';

/** Why the person is not at this session: its screen is locked, the computer sleeps, or another
 * person's session is shown. */
export type Absence = 'screen' | 'sleep' | 'switched';

/** Nobody was at the computer when memory closed: a screen goes off by itself after a minute or more. */
const awaySeconds = 30;
/** The person has touched the computer just now. */
const hereSeconds = 5;
/** The looks in a row that must find the person here. The screen needs a moment to come on, and the
 * agent closes memory while it is off. */
const looksHere = 3;

/**
 * Whether memory opens again by itself. Memory closes with the screen, and a setup that runs waits
 * until it is open. A person who asked for no Touch ID has nothing to confirm, so the app opens it
 * when they are back. It tries once for each absence: memory that closes for another reason, or
 * does not open, stays closed until the person opens it.
 */
export class Return {
  private readonly absences = new Set<Absence>();
  private wasAway = false;
  private wasOpen = false;
  private here = 0;

  left(why: Absence): void {
    this.absences.add(why);
    this.wasAway = true;
  }

  returned(why: Absence): void {
    this.absences.delete(why);
  }

  /** One look, about every second. Answers whether to open memory now. */
  look(status: VaultStatus, idleSeconds: number): boolean {
    const open = status.state === 'unlocked';
    if (this.wasOpen && !open && idleSeconds >= awaySeconds) this.wasAway = true;
    this.wasOpen = open;
    if (open && this.absences.size === 0) this.wasAway = false;
    const ready =
      this.wasAway &&
      this.absences.size === 0 &&
      status.state === 'locked' &&
      !status.error &&
      !requiresAuthentication(status) &&
      idleSeconds < hereSeconds;
    this.here = ready ? this.here + 1 : 0;
    if (this.here < looksHere) return false;
    this.here = 0;
    this.wasAway = false;
    return true;
  }
}

/** How many answers in a row may be missing before the screen may go off again. */
const maxSilentAnswers = 3;

export interface ScreenOnDeps {
  /** Whether a setup runs; `null` when the agent did not say. */
  readonly running: () => Promise<boolean | null>;
  /** Keeps the screen on, and answers the id to let it go with. */
  readonly hold: () => number;
  readonly release: (id: number) => void;
}

/**
 * Keeps the screen on while a setup runs: memory closes with the screen, and the setup would wait
 * for the person. Not for a person who has memory ask for Touch ID, who wants it to lock.
 */
export class ScreenOn {
  private held: number | null = null;
  private silent = 0;
  private asking = false;
  /** Goes up when an answer that is under way no longer counts. */
  private version = 0;

  constructor(private readonly deps: ScreenOnDeps) {}

  async look(status: VaultStatus): Promise<void> {
    if (status.state !== 'unlocked' || status.privacy?.enabled !== false) {
      this.stop();
      return;
    }
    if (this.asking) return;
    this.asking = true;
    const version = this.version;
    const running = await this.deps.running().finally(() => {
      this.asking = false;
    });
    if (version !== this.version) return;
    if (running === null) {
      this.silent += 1;
      if (this.silent >= maxSilentAnswers) this.release();
      return;
    }
    this.silent = 0;
    if (!running) this.release();
    else this.held ??= this.deps.hold();
  }

  stop(): void {
    this.version += 1;
    this.release();
  }

  private release(): void {
    this.silent = 0;
    if (this.held === null) return;
    this.deps.release(this.held);
    this.held = null;
  }
}
