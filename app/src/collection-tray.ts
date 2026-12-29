import { TEST_RUN_VARIABLE } from './agent-service';
import type { CollectionInput, LoadedSettings, SettingsResult } from './agent-settings';
import type { AgentStatus } from './agent-status';
import { isRunning, setupPercent } from './dashboard-setup-protocol';
import { firstReadCostText } from './first-read-cost-text';
import type { FirstReadCost, FirstReadCostResult } from './first-read-cost-protocol';
import type { SetupResult, SetupState, SetupStatus } from './dashboard-setup-protocol';
import { nextMidnight, pausedUntil, resumeReason } from './resume-label';
import { t } from './translation';
import { connectorName } from './ui/connector-name';
import { trackerTime } from './ui/time-tracker';

/**
 * Whether the app shows the menu bar icon: always, except in a test run. There the icon's reads of
 * the settings would mix with the window's in the tests that count them, and a run on a Mac would
 * leave icons in the menu bar of the person running it.
 */
export function trayWanted(env: NodeJS.ProcessEnv): boolean {
  return env[TEST_RUN_VARIABLE] !== '1';
}

/**
 * What the menu bar icon says of collection: on, paused by the person, resuming (a timed pause is
 * over but the agent has not switched collection on), not chosen yet (the first-start question is
 * not answered), or not known, while the agent does not answer.
 */
export type TrayState = 'on' | 'paused' | 'resuming' | 'unanswered' | 'unknown';

/** Collection is on when the person has answered the first-start question and the switch is on. */
export function trayState(settings: SettingsResult | null, now: Date = new Date()): TrayState {
  if (settings === null || !settings.ok) {
    return 'unknown';
  }
  if (!settings.answered) {
    return 'unanswered';
  }
  if (settings.collection.enabled) {
    return 'on';
  }
  const resumeAt = settings.collection.resumeAt;
  return resumeAt !== undefined && resumeAt <= now.getTime() ? 'resuming' : 'paused';
}

export type TrayAction =
  | 'pause-hour'
  | 'pause-tomorrow'
  | 'pause'
  | 'resume'
  | 'choose'
  | 'open'
  | 'open-status'
  | 'open-settings'
  | 'open-model'
  | 'open-tracker'
  | 'allow-accessibility'
  | 'allow-automation'
  | 'allow-screen_recording'
  | 'allow-input_monitoring'
  | 'quit';

export type TrayItem =
  | { readonly kind: 'text'; readonly label: string }
  | {
      readonly kind: 'action';
      readonly action: TrayAction;
      readonly label: string;
      readonly enabled: boolean;
    }
  | { readonly kind: 'submenu'; readonly label: string; readonly items: readonly TrayItem[] }
  | { readonly kind: 'separator' };

export interface TrayView {
  /** Whether the icon shows that nothing is collected. */
  readonly paused: boolean;
  /** Whether the icon shows that something needs the person: there is a problem. */
  readonly attention: boolean;
  readonly tooltip: string;
  readonly items: readonly TrayItem[];
}

/**
 * What a problem is about: the agent does not answer, the first-start question is not answered, a
 * permission is missing, a source failed, or the chat has nothing to run on.
 */
export type TrayProblemKind = 'agent' | 'unanswered' | 'grant' | 'source' | 'chat';

/** Something that keeps Construct from working as the person expects, and the way to mend it. */
export interface TrayProblem {
  readonly kind: TrayProblemKind;
  readonly text: string;
  readonly action: TrayAction;
  readonly actionLabel: string;
}

const claudeCodeBroken: readonly string[] = ['not installed', 'not signed in', 'does not start'];

/**
 * What is wrong, in the order the menu lists it: the agent does not answer, the first-start
 * question is not answered, a permission is missing, a source failed, the chat has nothing to run
 * on. A source the person switched off is not a problem. Nor is a chat with no model set: no
 * setup asks for one, so it would mark the icon for most people; a key the model refuses is, and
 * so is a Claude Code that is chosen and does not work. `status` is `null` before it is read.
 */
export function trayProblems(state: TrayState, status: AgentStatus | null): TrayProblem[] {
  const problems: TrayProblem[] = [];
  if (state === 'unknown' || (status !== null && status.state !== 'running')) {
    problems.push({
      kind: 'agent',
      text: t('Tray.Problem.Agent'),
      action: 'open-status',
      actionLabel: t('Tray.Fix.Status'),
    });
  }
  if (state === 'unanswered') {
    problems.push({
      kind: 'unanswered',
      text: t('Tray.Problem.Unanswered'),
      action: 'choose',
      actionLabel: t('Tray.Choose'),
    });
  }
  if (status === null || status.state !== 'running') {
    return problems;
  }
  if (status.screen?.state === 'needs_permission') {
    for (const grant of status.screen.missing) {
      const name = t(`ScreenGrants.Name.${grant}`);
      problems.push({
        kind: 'grant',
        text: t('Tray.Problem.Grant', { grant: name }),
        action: `allow-${grant}`,
        actionLabel: t('Tray.Fix.Grant', { grant: name }),
      });
    }
  }
  const failed = [
    ...(status.connectors ?? [])
      .filter((connector) => connector.state === 'failed')
      .map((connector) => connectorName(connector.name)),
    ...(status.screen?.state === 'failed' ? [t('StatusPage.Screen.Title')] : []),
  ];
  for (const source of failed) {
    problems.push({
      kind: 'source',
      text: t('Tray.Problem.Source', { source }),
      action: 'open-status',
      actionLabel: t('Tray.Fix.Status'),
    });
  }
  const chat = status.chat;
  const noModel = chat?.harness === 'model' && status.modelState === 'key_rejected';
  const noClaudeCode =
    chat?.harness === 'claude-code' &&
    chat.result !== undefined &&
    claudeCodeBroken.includes(chat.result);
  if (noModel || noClaudeCode) {
    problems.push({
      kind: 'chat',
      text: t('Tray.Problem.Chat'),
      action: 'open-model',
      actionLabel: t('Tray.Fix.Settings'),
    });
  }
  return problems;
}

/** Why collection that is on collects nothing: every source is off, or no tool switched on is installed. */
export type Idle = 'all_off' | 'none_installed';

/** Each tool's switch and the name the agent's status gives it. */
const tools = [
  ['claudeCode', 'claude-code'],
  ['codex', 'codex'],
  ['chatgpt', 'chatgpt'],
  ['claudeApp', 'claude-app'],
] as const;

/**
 * Why collection that is on collects nothing: every source is off (`all_off`), or every tool
 * switched on is not installed (`none_installed`). Apps and websites count as off where this system
 * cannot collect them; switched on, they need no app, and a missing permission is a problem of its
 * own. `null` when a source switched on can collect, and when it is not known: a tool is taken as
 * missing only when a running agent's status says so.
 */
export function nothingCollected(
  settings: SettingsResult | null,
  status: AgentStatus | null,
): Idle | null {
  if (settings === null || !settings.ok) {
    return null;
  }
  const { collection } = settings;
  if (collection.screen && settings.supportsScreen) {
    return null;
  }
  const on = tools.filter(([key]) => collection[key]).map(([, name]) => name);
  if (on.length === 0) {
    return 'all_off';
  }
  const connectors = status?.state === 'running' ? (status.connectors ?? []) : [];
  const missing = (name: string): boolean =>
    connectors.some((connector) => connector.name === name && connector.notInstalled);
  return on.every(missing) ? 'none_installed' : null;
}

/** What `trayView` draws: the state, what is wrong, the first read and today's time, the change on its way. */
export interface TrayInput {
  readonly state: TrayState;
  readonly settings: SettingsResult | null;
  readonly problems: readonly TrayProblem[];
  /** The dashboard setup's status, for the progress of the first read. */
  readonly firstRead: SetupStatus | null;
  /** What the first read costs, in tokens and API prices; `null` when not known. */
  readonly firstReadCost: FirstReadCost | null;
  /** The minutes My tracker shows for today; `null` when not known. */
  readonly todayMinutes: number | null;
  /** Why collection that is on collects nothing; `null` when it collects or it is not known. */
  readonly idle: Idle | null;
  readonly busy: boolean;
  readonly error: string | null;
  /** The time of the drawing, for the time a pause ends; the view reads no clock. */
  readonly now: Date;
}

/** How many problems the menu lists before it says how many more there are. */
const problemLines = 3;

/**
 * The menu for a state: what collection is doing, what is wrong, the first read and today's time,
 * the switch, and the way to the window. A change on its way (`busy`) keeps the switch from being
 * pressed twice; `error` is why the last change failed. Before the first-start question is answered
 * the menu does not switch collection on: that would answer the question for every source at once,
 * so it leads to the window instead. A problem the state line already says (the agent does not
 * answer, the question is not answered) has no text line of its own, and no second action where the
 * state's own item is that action.
 */
export function trayView(input: TrayInput): TrayView {
  const { state, settings, problems, firstRead, firstReadCost, todayMinutes, busy, error, now } =
    input;
  // Collection on with nothing to collect says so, and shows the icon paused: nothing comes in.
  const idle = state === 'on' ? input.idle : null;
  const collection = settings?.ok ? settings.collection : null;
  const resumeAt = collection?.resumeAt;
  const refused =
    settings?.ok && resumeAt !== undefined
      ? resumeReason(resumeAt, now, settings.resumeRefused)
      : null;
  const plain =
    idle === 'all_off'
      ? t('Tray.Idle.allOff')
      : idle === 'none_installed'
        ? t('Tray.Idle.noneInstalled')
        : t(`Tray.State.${state}`);
  const status =
    state === 'paused' && collection?.resumeAt !== undefined
      ? pausedUntil(collection.resumeAt, now)
      : state === 'resuming' && refused !== null
        ? t('Resume.ResumingBecause', { reason: refused })
        : plain;
  const action = (which: TrayAction, label: string, enabled = true): TrayItem => ({
    kind: 'action',
    action: which,
    label,
    enabled,
  });
  const text = (label: string): TrayItem => ({ kind: 'text', label });
  const toggle: Record<TrayState, TrayItem | null> = {
    on: pauseMenu(busy, null),
    paused: action('resume', t('Tray.Resume'), !busy),
    resuming: action('resume', t('Tray.Resume'), !busy),
    unanswered: action('choose', t('Tray.Choose'), !busy),
    unknown: null,
  };
  const switchItem = toggle[state];
  const timedPause = state === 'paused' && collection?.resumeAt !== undefined;
  const said = (problem: TrayProblem): boolean =>
    (state === 'unknown' && problem.kind === 'agent') ||
    (state === 'unanswered' && problem.kind === 'unanswered');
  // What the state line says takes no place among the lines, nor counts in "and N more".
  const own = problems.filter((problem) => !said(problem));
  const shown = problems.filter((problem) => said(problem) || own.indexOf(problem) < problemLines);
  const first = problems[0];
  const reading = firstRead !== null && isReading(firstRead.state);
  return {
    paused: state !== 'on' || idle !== null,
    attention: problems.length > 0,
    tooltip: t('Tray.Tooltip', {
      state: first === undefined || said(first) ? plain : `${plain}. ${first.text}`,
    }),
    items: [
      text(status),
      ...(idle === null ? [] : [action('open-settings', t('Tray.Choose'))]),
      ...(error === null ? [] : [text(t('Tray.Error', { error }))]),
      ...shown.flatMap((problem): TrayItem[] => [
        ...(said(problem) ? [] : [text(problem.text)]),
        ...(problem.action === 'choose' && state === 'unanswered'
          ? []
          : [action(problem.action, problem.actionLabel)]),
      ]),
      ...(own.length > problemLines
        ? [action('open-status', t('Tray.More', { count: own.length - problemLines }))]
        : []),
      ...(reading
        ? [
            text(
              t('Tray.FirstRead', { percent: setupPercent(firstRead.state, firstRead.progress) }),
            ),
          ]
        : []),
      // What it counts before it has used anything is the earlier prompts, which this read does not
      // send: their estimate, or that there are none, says nothing of what the read will cost.
      ...(reading && firstReadCost?.kind === 'used'
        ? [text(firstReadCostText(firstReadCost))]
        : []),
      ...(!reading && todayMinutes !== null && todayMinutes > 0
        ? [action('open-tracker', t('Tray.Today', { time: trackerTime(todayMinutes) }))]
        : []),
      ...(switchItem === null ? [] : [switchItem]),
      ...(timedPause ? [pauseMenu(busy, inEffect(collection.resumeAt, now))] : []),
      // An overdue resume can still be called off, by a pause until the person resumes.
      ...(state === 'resuming' ? [pauseMenu(busy, 'timed')] : []),
      { kind: 'separator' },
      action('open', t('Tray.Open')),
      action('quit', t('Tray.Quit')),
    ],
  };
}

/** The first read goes while the setup run writes its files or reads and builds. */
function isReading(state: SetupState): state is 'writing_files' | 'reading_and_building' {
  return isRunning(state);
}

/** Which timed pause a resume time is: until tomorrow when it is the next midnight, else the hour. */
function inEffect(resumeAt: number, now: Date): 'pause-hour' | 'pause-tomorrow' {
  return resumeAt === nextMidnight(now) ? 'pause-tomorrow' : 'pause-hour';
}

/**
 * The submenu with the pauses, without the timed one already in effect; with `'timed'`, only the
 * pause until the person resumes.
 */
function pauseMenu(
  busy: boolean,
  inEffect: 'pause-hour' | 'pause-tomorrow' | 'timed' | null,
): TrayItem {
  const pause = (which: TrayAction, label: string): TrayItem => ({
    kind: 'action',
    action: which,
    label,
    enabled: !busy,
  });
  return {
    kind: 'submenu',
    label: t('Tray.PauseMenu'),
    items: [
      ...(inEffect === 'pause-hour' || inEffect === 'timed'
        ? []
        : [pause('pause-hour', t('Tray.PauseHour'))]),
      ...(inEffect === 'pause-tomorrow' || inEffect === 'timed'
        ? []
        : [pause('pause-tomorrow', t('Tray.PauseTomorrow'))]),
      pause('pause', t('Tray.PauseIndefinitely')),
    ],
  };
}

export interface TrayModelDeps {
  /** Reads the settings from the agent; a failure comes back as a result, never thrown. */
  readonly read: () => Promise<SettingsResult>;
  /** Reads the status of the agent; a failure may be thrown, and shows as the agent not answering. */
  readonly readStatus: () => Promise<AgentStatus>;
  /** Reads the dashboard setup's status, for the progress of the first read. */
  readonly readSetup: () => Promise<SetupResult>;
  /** Reads what the first read has used. */
  readonly readFirstReadCost: () => Promise<FirstReadCostResult>;
  /** Reads the minutes My tracker shows for today; `null` when not known. */
  readonly readToday: () => Promise<number | null>;
  /** Changes collection, as the switch in Settings does. */
  readonly save: (input: CollectionInput) => Promise<SettingsResult>;
  readonly render: (view: TrayView) => void;
  /** The time now; the clock of the system when not given. */
  readonly now?: () => Date;
  /** Tells the window that collection changed, so a page that shows it reads it again. */
  readonly changed: () => void;
}

/** What the status is taken for while it cannot be read. */
const notAnswering: AgentStatus = { state: 'unknown', reason: '', startAtLogin: 'unknown' };

const hourMs = 60 * 60 * 1000;

/**
 * The state behind the menu bar icon. It is read from the agent now and then, taken from the
 * settings replies the window gets (a read, a collection switch, the answer to the first-start
 * question), and changed from the menu. A read that started before a change is dropped when it
 * comes back, so an old answer never shows over a newer one.
 */
export class TrayModel {
  private settings: SettingsResult | null = null;
  /** The last settings read or saved without a failure: what a read is compared with. */
  private lastOk: LoadedSettings | null = null;
  private status: AgentStatus | null = null;
  /** How many status reads in a row found no running agent. */
  private statusFailures = 0;
  private setup: SetupStatus | null = null;
  private firstReadCost: FirstReadCost | null = null;
  private todayMinutes: number | null = null;
  private busy = false;
  private error: string | null = null;
  /** Counts the changes; a read keeps the count it started with. */
  private changes = 0;
  private shown = '';

  constructor(private readonly deps: TrayModelDeps) {}

  private now(): Date {
    return this.deps.now?.() ?? new Date();
  }

  get state(): TrayState {
    return trayState(this.settings, this.now());
  }

  /** Reads the settings, the status and the setup again; while a change is on its way there is nothing to read. */
  async refresh(): Promise<void> {
    if (this.busy) {
      return;
    }
    const started = this.changes;
    const [settings, status, setup, cost] = await Promise.all([
      this.deps.read(),
      this.deps.readStatus().catch(() => notAnswering),
      this.deps.readSetup().catch((): SetupResult => ({ ok: false, error: '' })),
      this.deps.readFirstReadCost().catch((): FirstReadCostResult => ({ ok: false, error: '' })),
    ]);
    if (started !== this.changes) {
      return;
    }
    const before = this.lastOk;
    this.settings = settings;
    if (settings.ok) {
      this.lastOk = settings;
    }
    // The agent's check of Claude Code can outlast one status read, so one read that fails is not
    // yet an agent that does not answer; one with the settings read failing too is.
    this.statusFailures = status.state === 'running' ? 0 : this.statusFailures + 1;
    if (status.state === 'running' || this.statusFailures > 1 || !settings.ok) {
      this.status = status;
    }
    this.setup = setup.ok ? setup.status : null;
    this.firstReadCost = cost.ok ? cost.cost : null;
    this.render();
    // The agent resumed by itself, or a change came from elsewhere: an open Settings page is stale.
    if (before !== null && settings.ok && collectionMoved(before, settings)) {
      this.deps.changed();
    }
  }

  /** Reads today's tracked time, which is slower than the rest and goes on its own schedule. */
  async refreshToday(): Promise<void> {
    this.todayMinutes = await this.deps.readToday().catch(() => null);
    this.render();
  }

  /** Takes the settings of a reply the window got. */
  seen(settings: LoadedSettings): void {
    this.changes += 1;
    this.settings = settings;
    this.lastOk = settings;
    this.error = null;
    this.render();
  }

  /**
   * Pauses collection for an hour, until the next midnight, or until it is resumed. Nothing goes
   * out while a change is on its way, or when collection is neither on nor paused (not answered,
   * or not known). A pause until resumed also calls off an overdue resume. A timed pause goes out
   * only while collecting or already paused with a time, the states whose menu offers it: from a
   * menu left open while collection was paused without a time (by the person, or by an erasure),
   * it would make collection come back by itself.
   */
  async pause(until: 'hour' | 'tomorrow' | 'indefinitely'): Promise<void> {
    const state = this.state;
    const timed = this.settings?.ok === true && this.settings.collection.resumeAt !== undefined;
    const allowed =
      until === 'indefinitely'
        ? state === 'on' || state === 'paused' || state === 'resuming'
        : state === 'on' || (state === 'paused' && timed);
    if (!allowed) {
      return;
    }
    const now = this.now();
    await this.change(
      until === 'indefinitely'
        ? { enabled: false }
        : {
            enabled: false,
            resumeAt: until === 'hour' ? now.getTime() + hourMs : nextMidnight(now),
          },
    );
  }

  /** Switches collection on again, while it is paused or a timed pause is over. */
  async resume(): Promise<void> {
    const state = this.state;
    if (state !== 'paused' && state !== 'resuming') {
      return;
    }
    await this.change({ enabled: true });
  }

  private async change(input: CollectionInput): Promise<void> {
    if (this.busy) {
      return;
    }
    this.busy = true;
    this.changes += 1;
    this.render();
    const reply = await this.deps.save(input);
    this.busy = false;
    if (reply.ok) {
      this.settings = reply;
      this.lastOk = reply;
      this.error = null;
      this.deps.changed();
    } else {
      this.error = reply.error;
    }
    this.render();
  }

  private render(): void {
    const state = this.state;
    const view = trayView({
      state,
      settings: this.settings,
      problems: trayProblems(state, this.status),
      firstRead: this.setup,
      firstReadCost: this.firstReadCost,
      todayMinutes: this.todayMinutes,
      idle: nothingCollected(this.settings, this.status),
      busy: this.busy,
      error: this.error,
      now: this.now(),
    });
    // The same menu is not made again: a menu made while it is open closes it on some systems.
    const key = JSON.stringify(view);
    if (key !== this.shown) {
      this.shown = key;
      this.deps.render(view);
    }
  }
}

/**
 * Whether collection was switched, its resume time moved, or its resume became refused or no longer
 * refused, between two reads.
 */
function collectionMoved(before: LoadedSettings, after: LoadedSettings): boolean {
  return (
    before.collection.enabled !== after.collection.enabled ||
    before.collection.resumeAt !== after.collection.resumeAt ||
    before.resumeRefused !== after.resumeRefused
  );
}
