import { isCount, isRecord, parseLine, replyError } from './agent-json';

/** Where a setup run is, as the agent names it. `idle`: no run has been started yet. */
export type SetupState =
  | 'idle'
  | 'writing_files'
  | 'reading_and_building'
  | 'done'
  | 'failed'
  | 'cancelled';

export const setupStates: readonly SetupState[] = [
  'idle',
  'writing_files',
  'reading_and_building',
  'done',
  'failed',
  'cancelled',
];

/** Who pays for what a setup uses. */
export type SetupPayer =
  /** A Claude subscription, by its name when the agent knows it: the run takes from its limits. */
  | { readonly kind: 'plan'; readonly name?: string }
  /** Claude Code with an API key or another provider: each call is paid for. */
  | { readonly kind: 'key' }
  /** The person's own model, at the prices of its provider. */
  | { readonly kind: 'model' }
  /** Claude Code, which does not say how the person is signed in. */
  | { readonly kind: 'account' };

/** What a run has used, its pauses left out. */
export interface SetupUsed {
  readonly calls: number;
  /** The tokens in and out together. */
  readonly tokens: number;
  /** Dollars at API prices; `null` when a call had no price. */
  readonly usd: number | null;
  readonly seconds: number;
  readonly payer: SetupPayer;
}

/** The least and the most something may be. */
export interface SetupRange {
  readonly low: number;
  readonly high: number;
}

/** What a run started now would take, as far as the agent can tell without starting it. */
export type SetupEstimate =
  | {
      /**
       * `loading`: the sessions are still being collected. `counting`: ask again. `empty`: the
       * period has no session. `failed`: it cannot be told, by an agent of before the estimate too.
       */
      readonly state: 'loading' | 'counting' | 'empty' | 'failed';
    }
  | {
      readonly state: 'ready';
      /** The sessions it would read: those of the period that no run has read. */
      readonly sessions: number;
      readonly minutes: SetupRange;
      readonly tokens: SetupRange;
      /** Dollars at API prices; `null` for a model with no known price. */
      readonly usd: SetupRange | null;
      readonly payer: SetupPayer;
    };

/** What the agent says of the run: counts and states, and the report once it is done. */
export interface SetupStatus {
  readonly state: SetupState;
  /** The session files written so far, and the bytes of text in them. */
  readonly sessions: number;
  readonly textBytes: number;
  /** The bytes sent to the model and received from it so far. */
  readonly sent: number;
  readonly received: number;
  /** The run waits, before its first step, until the sessions of the chosen tools are collected. */
  readonly loading?: true;
  /** A plain reason, when the run failed. */
  readonly error?: string;
  /** What the run found, in Markdown, when it is done. */
  readonly report?: string;
  /** How many sessions of the read are read, of how many, while a run reads them. */
  readonly progress?: { readonly read: number; readonly total: number };
  /**
   * A setup emptied Memory to build it again: a run does it now (`rebuilding`), or none has finished
   * since (`incomplete`). Missing when Memory is whole.
   */
  readonly memory?: 'rebuilding' | 'incomplete';
  /** What the run has used; missing before the first run. */
  readonly used?: SetupUsed;
}

export type SetupResult =
  | { readonly ok: true; readonly status: SetupStatus }
  | { readonly ok: false; readonly error: string };

export interface DashboardSetupApi {
  readonly startDashboardSetup: () => Promise<SetupResult>;
  readonly getDashboardSetup: () => Promise<SetupResult>;
  readonly cancelDashboardSetup: () => Promise<SetupResult>;
  readonly getSetupEstimate: () => Promise<SetupEstimate>;
}

export const SETUP_START_CHANNEL = 'dashboard-setup:start';
export const SETUP_STATUS_CHANNEL = 'dashboard-setup:status';
export const SETUP_CANCEL_CHANNEL = 'dashboard-setup:cancel';
export const SETUP_ESTIMATE_CHANNEL = 'dashboard-setup:estimate';

/** The period a run reads, in days. The agent reads the same when it is not told. */
export const setupDays = 30;

/** The window asks for the period above and nothing else: it sends no argument of its own. */
export const setupStartLine = `dashboard-setup-start ${JSON.stringify({ days: setupDays })}`;
/** The same period, so that the estimate is of the run a press starts. */
export const setupEstimateLine = `dashboard-setup-estimate ${JSON.stringify({ days: setupDays })}`;
export const setupStatusLine = 'dashboard-setup-status';
export const setupCancelLine = 'dashboard-setup-cancel';

function isSetupState(value: unknown): value is SetupState {
  return setupStates.some((state) => state === value);
}

/** How far the read is; anything but two counts that fit each other is none. */
function parseProgress(value: unknown): SetupStatus['progress'] {
  if (!isRecord(value) || !isCount(value.read) || !isCount(value.total)) {
    return undefined;
  }
  return value.total > 0 && value.read <= value.total
    ? { read: value.read, total: value.total }
    : undefined;
}

function parsePayer(reply: Record<string, unknown>): SetupPayer {
  const { pays, plan } = reply;
  if (pays === 'plan') {
    return { kind: 'plan', ...(typeof plan === 'string' ? { name: plan } : {}) };
  }
  return { kind: pays === 'key' || pays === 'model' ? pays : 'account' };
}

function parseUsed(value: unknown): SetupUsed | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  const { calls, in: tokensIn, out: tokensOut, seconds, usd } = value;
  if (!isCount(calls) || !isCount(tokensIn) || !isCount(tokensOut) || !isCount(seconds)) {
    return undefined;
  }
  return {
    calls,
    tokens: tokensIn + tokensOut,
    usd: isCount(usd) ? usd : null,
    seconds,
    payer: parsePayer(value),
  };
}

function parseRange(value: unknown): SetupRange | null {
  return isRecord(value) && isCount(value.low) && isCount(value.high) && value.low <= value.high
    ? { low: value.low, high: value.high }
    : null;
}

/** Turns the reply of the estimate command into one; anything it cannot read is no estimate. */
export function parseEstimateReply(line: string): SetupEstimate {
  let reply: Record<string, unknown>;
  try {
    reply = parseLine(line);
  } catch {
    return { state: 'failed' };
  }
  const { state, sessions } = reply;
  if (state === 'loading' || state === 'counting' || state === 'empty') {
    return { state };
  }
  const minutes = parseRange(reply.minutes);
  const tokens = parseRange(reply.tokens);
  if (state !== 'ready' || !isCount(sessions) || minutes === null || tokens === null) {
    return { state: 'failed' };
  }
  return { state, sessions, minutes, tokens, usd: parseRange(reply.usd), payer: parsePayer(reply) };
}

/** Turns a reply of one of the three setup commands into a result; anything else is an error. */
export function parseSetupReply(line: string): SetupResult {
  const reply = parseLine(line);
  // The status of a failed run has an `error` of its own, so only a reply with no state is a refusal.
  const error = 'state' in reply ? null : replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  const { state, sessions, text_bytes: textBytes, sent, received } = reply;
  if (
    !isSetupState(state) ||
    !isCount(sessions) ||
    !isCount(textBytes) ||
    !isCount(sent) ||
    !isCount(received)
  ) {
    throw new Error('the agent reply is not the state of a setup run');
  }
  const status: SetupStatus = { state, sessions, textBytes, sent, received };
  const progress = parseProgress(reply.progress);
  const { memory } = reply;
  const used = parseUsed(reply.used);
  return {
    ok: true,
    status: {
      ...status,
      ...(reply.loading === true ? { loading: true } : {}),
      ...(typeof reply.error === 'string' ? { error: reply.error } : {}),
      ...(typeof reply.report === 'string' ? { report: reply.report } : {}),
      ...(progress === undefined ? {} : { progress }),
      ...(used === undefined ? {} : { used }),
      ...(memory === 'rebuilding' || memory === 'incomplete' ? { memory } : {}),
    },
  };
}

/** How far a run is, as a share of its three phases; the onboarding and the menu bar show it. */
export const setupProgress = {
  idle: 0,
  writing_files: 33,
  reading_and_building: 66,
  done: 100,
} as const;

/** How far a run is, in percent: while it reads the sessions, the share that is read counts. */
export function setupPercent(
  state: keyof typeof setupProgress,
  progress: SetupStatus['progress'],
): number {
  if (state !== 'reading_and_building' || progress === undefined) {
    return setupProgress[state];
  }
  const from = setupProgress.writing_files;
  // What is left after the last session is read is the building of the dashboard.
  const to = 90;
  return Math.round(from + ((to - from) * progress.read) / progress.total);
}

/** Whether a run goes now. */
export function isRunning(state: SetupState): boolean {
  return state === 'writing_files' || state === 'reading_and_building';
}
