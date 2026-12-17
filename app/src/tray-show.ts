import type { TrayTarget } from './agent-settings';

export interface TrayShowDeps {
  /** Sends the target to the window's page. */
  readonly send: (target: TrayTarget) => void;
  /** Whether there is a window to send to. */
  readonly hasWindow: () => boolean;
}

/**
 * Tells the window's page what an item of the menu bar icon names. A page that is new or still
 * loading does not listen yet: the target waits until the page says it does.
 */
export class TrayShow {
  private isListening = false;
  private pending: TrayTarget | null = null;

  constructor(private readonly deps: TrayShowDeps) {}

  /** Sends `target` at once to a listening page, else keeps it (the last one) for the page. */
  show(target: TrayTarget): void {
    if (!this.deps.hasWindow()) {
      return;
    }
    if (this.isListening) {
      this.deps.send(target);
    } else {
      this.pending = target;
    }
  }

  /** The page listens: gives what waited for it, if anything. */
  listening(): TrayTarget | null {
    const target = this.pending;
    this.pending = null;
    this.isListening = true;
    return target;
  }

  /** The window's page starts loading: it does not listen until it says so. */
  reset(): void {
    this.isListening = false;
  }

  /** A new window: its page does not listen, and nothing meant for a closed window waits for it. */
  newWindow(): void {
    this.isListening = false;
    this.pending = null;
  }
}
