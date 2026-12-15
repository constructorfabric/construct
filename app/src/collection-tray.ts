import { TEST_RUN_VARIABLE } from './agent-service';
import type { SettingsResult } from './agent-settings';
import { t } from './translation';

/**
 * Set to `1` to have the menu bar icon in a test run. A test run has none by default: its reads of
 * the settings would mix with the window's in the tests that count them, and a run on a Mac would
 * leave icons in the menu bar of the person running it.
 */
export const TRAY_TEST_VARIABLE = 'CONSTRUCT_TRAY';

/** Whether the app shows the menu bar icon: always, except in a test run that does not ask for it. */
export function trayWanted(env: NodeJS.ProcessEnv): boolean {
  return env[TEST_RUN_VARIABLE] !== '1' || env[TRAY_TEST_VARIABLE] === '1';
}

/**
 * What the menu bar icon says of collection: on, paused by the person, not chosen yet (the
 * first-start question is not answered), or not known, while the agent does not answer.
 */
export type TrayState = 'on' | 'paused' | 'unanswered' | 'unknown';

/** Collection is on when the person has answered the first-start question and the switch is on. */
export function trayState(settings: SettingsResult | null): TrayState {
  if (settings === null || !settings.ok) {
    return 'unknown';
  }
  if (!settings.answered) {
    return 'unanswered';
  }
  return settings.collection.enabled ? 'on' : 'paused';
}

export type TrayAction = 'pause' | 'resume' | 'choose' | 'open' | 'quit';

export type TrayItem =
  | { readonly kind: 'text'; readonly label: string }
  | {
      readonly kind: 'action';
      readonly action: TrayAction;
      readonly label: string;
      readonly enabled: boolean;
    }
  | { readonly kind: 'separator' };

export interface TrayView {
  /** Whether the icon shows that nothing is collected. */
  readonly paused: boolean;
  readonly tooltip: string;
  readonly items: readonly TrayItem[];
}

/**
 * The menu for a state: what collection is doing, the one switch, and the way to the window. A
 * change on its way (`busy`) keeps the switch from being pressed twice; `error` is why the last
 * change failed. Before the first-start question is answered the menu does not switch collection
 * on: that would answer the question for every source at once, so it leads to the window instead.
 */
export function trayView(state: TrayState, busy: boolean, error: string | null): TrayView {
  const status = t(`Tray.State.${state}`);
  const toggle: Record<TrayState, TrayAction | null> = {
    on: 'pause',
    paused: 'resume',
    unanswered: 'choose',
    unknown: null,
  };
  const action = toggle[state];
  const labels: Record<TrayAction, string> = {
    pause: t('Tray.Pause'),
    resume: t('Tray.Resume'),
    choose: t('Tray.Choose'),
    open: t('Tray.Open'),
    quit: t('Tray.Quit'),
  };
  const item = (which: TrayAction, enabled = true): TrayItem => ({
    kind: 'action',
    action: which,
    label: labels[which],
    enabled,
  });
  return {
    paused: state !== 'on',
    tooltip: t('Tray.Tooltip', { state: status }),
    items: [
      { kind: 'text', label: status },
      ...(error === null ? [] : [{ kind: 'text', label: t('Tray.Error', { error }) } as const]),
      ...(action === null ? [] : [item(action, !busy)]),
      { kind: 'separator' },
      item('open'),
      item('quit'),
    ],
  };
}

export interface TrayModelDeps {
  /** Reads the settings from the agent; a failure comes back as a result, never thrown. */
  readonly read: () => Promise<SettingsResult>;
  /** Switches all collection, as the switch in Settings does. */
  readonly save: (enabled: boolean) => Promise<SettingsResult>;
  readonly render: (view: TrayView) => void;
  /** Tells the window that the menu changed collection, so a page that shows it reads it again. */
  readonly changed: () => void;
}

/**
 * The state behind the menu bar icon. It is read from the agent now and then, taken from the
 * settings replies the window gets (a read, a collection switch, the answer to the first-start
 * question), and changed from the menu. A read that started before a change is dropped when it
 * comes back, so an old answer never shows over a newer one.
 */
export class TrayModel {
  private settings: SettingsResult | null = null;
  private busy = false;
  private error: string | null = null;
  /** Counts the changes; a read keeps the count it started with. */
  private changes = 0;
  private shown = '';

  constructor(private readonly deps: TrayModelDeps) {}

  get state(): TrayState {
    return trayState(this.settings);
  }

  /** Reads the settings again; while a change is on its way there is nothing to read. */
  async refresh(): Promise<void> {
    if (this.busy) {
      return;
    }
    const started = this.changes;
    const settings = await this.deps.read();
    if (started !== this.changes) {
      return;
    }
    this.settings = settings;
    this.render();
  }

  /** Takes the settings of a reply the window got; a failed call says nothing about them. */
  seen(settings: SettingsResult): void {
    if (!settings.ok) {
      return;
    }
    this.changes += 1;
    this.settings = settings;
    this.error = null;
    this.render();
  }

  /**
   * Turns collection on or off, as the item clicked says. Nothing goes out while a change is on
   * its way, when collection is already so (the state moved while the menu was open), or when it
   * cannot be switched from here (not answered, or not known).
   */
  async switchTo(on: boolean): Promise<void> {
    const state = this.state;
    if (this.busy || (state !== 'on' && state !== 'paused') || (state === 'on') === on) {
      return;
    }
    this.busy = true;
    this.changes += 1;
    this.render();
    const reply = await this.deps.save(on);
    this.busy = false;
    if (reply.ok) {
      this.settings = reply;
      this.error = null;
      this.deps.changed();
    } else {
      this.error = reply.error;
    }
    this.render();
  }

  private render(): void {
    const view = trayView(this.state, this.busy, this.error);
    // The same menu is not made again: a menu made while it is open closes it on some systems.
    const key = JSON.stringify(view);
    if (key !== this.shown) {
      this.shown = key;
      this.deps.render(view);
    }
  }
}
