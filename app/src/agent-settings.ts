import { isCount, isRecord, parseLine, replyError } from './agent-json';
import type { ClaudeCodeCheck } from './claude-code-protocol';
import type { MemoryCheckProgress, MemoryCheckResult } from './memory-check-protocol';
/** What the window sees of the model settings. The API key is never part of it. */
export interface ModelSettings {
  readonly baseUrl: string;
  readonly model: string;
  /** Whether the agent holds a key. The key itself never comes back. */
  readonly apiKeySet: boolean;
  /** The header the key goes in; empty means `Authorization: Bearer`. Not a secret. */
  readonly keyHeader: string;
}

/** What the chat runs on: the Claude Code on this computer, or the person's own model. */
const harnesses = ['model', 'claude-code'] as const;
export type Harness = (typeof harnesses)[number];

export function isHarness(value: unknown): value is Harness {
  return harnesses.some((harness) => harness === value);
}

/** The models of Claude Code a flow can run on, by the alias Claude Code takes. */
export const claudeModels = ['opus', 'sonnet', 'haiku'] as const;
export type ClaudeModelName = (typeof claudeModels)[number];

function isClaudeModel(value: unknown): value is ClaudeModelName {
  return claudeModels.some((model) => model === value);
}

/** The Claude Code model of one of the agent's flows (`planner`, `labeller`, ...), and its default. */
export interface FlowModel {
  readonly flow: string;
  readonly model: ClaudeModelName;
  readonly defaultModel: ClaudeModelName;
}

/** The model chosen for one flow. */
export interface FlowModelInput {
  readonly flow: string;
  readonly model: ClaudeModelName;
}

/** The fields of the form. `apiKey` is left out when the user did not type one. */
export interface ModelInput {
  readonly baseUrl: string;
  readonly model: string;
  readonly apiKey?: string;
  /** The header the key goes in; empty means `Authorization: Bearer`, and left out the saved one. */
  readonly keyHeader?: string;
}

/** What the agent collects: all of it, each tool on its own, and the apps and websites. */
export interface CollectionSettings {
  readonly enabled: boolean;
  readonly claudeCode: boolean;
  readonly codex: boolean;
  readonly chatgpt: boolean;
  /** The Claude app's chats and Cowork sessions. */
  readonly claudeApp: boolean;
  /** The time in the person's apps and websites: off until the person turns it on. */
  readonly screen: boolean;
  /** When a timed pause ends, in ms since the epoch; only while paused with a time. */
  readonly resumeAt?: number;
}

/** The switches a call changes; a switch left out keeps its value. `resumeAt` goes with `enabled: false`. */
export type CollectionInput = Partial<CollectionSettings>;

/** An application the person may let Construct read, by its bundle id, with the chats to read. */
export interface AllowedApp {
  readonly bundleId: string;
  readonly name: string;
  readonly on: boolean;
  /** The chats to read; with none, every chat is read. */
  readonly chats: readonly string[];
}

/** A website, by its host, the person may let Construct read, with the chats to read. */
export interface AllowedHost {
  readonly host: string;
  readonly on: boolean;
  readonly chats: readonly string[];
}

/** What Construct may read from the screen: the applications and the websites seen lately, off until switched on. */
export interface AllowedReads {
  readonly apps: readonly AllowedApp[];
  readonly hosts: readonly AllowedHost[];
}

/** The change of one application; what is left out stays, and `chats` replaces the list. */
export interface AppUpdate {
  readonly bundleId: string;
  readonly name?: string;
  readonly on?: boolean;
  readonly chats?: readonly string[];
}

/** The change of one website; what is left out stays, and `chats` replaces the list. */
export interface HostUpdate {
  readonly host: string;
  readonly on?: boolean;
  readonly chats?: readonly string[];
}

/** The entries a call changes, at least one. */
export interface ReadsInput {
  readonly apps?: readonly AppUpdate[];
  readonly hosts?: readonly HostUpdate[];
}

/** The most chats one entry holds, and the longest one, as the agent accepts them. */
export const MAX_CHATS = 100;
export const MAX_CHAT_CHARS = 200;
const MAX_ENTRIES_PER_CALL = 50;

/**
 * The person's answer to the first-start question: `allow` with the sources they chose, by the
 * agent's name of each (`claude_code`, `screen`, ...), or not (`allow: false`), which leaves every
 * source off.
 */
export interface CollectionAnswer {
  readonly allow: boolean;
  readonly chosen: Readonly<Record<string, boolean>>;
}

/** The outcome of a settings call: the settings now in force, or a text to show. */
export type SettingsResult =
  | {
      readonly ok: true;
      readonly model: ModelSettings;
      /** What the chat runs on; `model` from an agent that does not tell. */
      readonly harness: Harness;
      /** The Claude Code model of each flow, in order; none from an agent that does not tell. */
      readonly flowModels: readonly FlowModel[];
      /** What the agent's background work may spend on Claude Code in an hour, in dollars; 0 is no cap. */
      readonly spendCapUsdPerHour: number;
      readonly collection: CollectionSettings;
      /** Whether this computer can collect the time in apps and websites. */
      readonly supportsScreen: boolean;
      /** The applications and websites Construct may read from the screen. */
      readonly reads: AllowedReads;
      /** Why collection is off without the user's say, when the agent says so. */
      readonly notice: string | null;
      /** Why a timed pause did not end when it was due, when the agent says so. */
      readonly resumeRefused: string | null;
      /** Whether the person has answered the first-start question; until then nothing is collected. */
      readonly answered: boolean;
      /** The sources the first-start question asks about, by the agent's names, in order. */
      readonly sources: readonly string[];
    }
  | { readonly ok: false; readonly error: string };

/** The settings of a call that worked. */
export type LoadedSettings = Extract<SettingsResult, { readonly ok: true }>;

/** The results of a check or of a Test that carry nothing but their name. */
export const plainFailures = [
  'key refused',
  'model not found',
  'unreachable',
  'timeout',
  'tools refused',
  'no tool call',
  'bad tool call',
  'wrong answer',
] as const;

export type PlainFailure = (typeof plainFailures)[number];

function isPlainFailure(result: unknown): result is PlainFailure {
  return plainFailures.some((failure) => failure === result);
}

/** How a model Test ended. `failed` is a call that did not reach the model at all. */
export type TestOutcome =
  | { readonly result: 'works'; readonly text: string }
  | { readonly result: PlainFailure }
  | { readonly result: 'error'; readonly status: number }
  | { readonly result: 'failed'; readonly error: string };

/** How one check ended: a check that did not run is `skipped`. */
export type CheckResult =
  | { readonly result: 'works' }
  | { readonly result: 'skipped' }
  | { readonly result: PlainFailure }
  | { readonly result: 'error'; readonly status: number };

/** One named check of the Test, as the agent names it (`answers`, `uses tools`). */
export type TestCheck = CheckResult & { readonly name: string };

/** The result of a Test and, when the agent sends them, its checks (none from an older agent). */
export type ModelTestResult = TestOutcome & { readonly checks: readonly TestCheck[] };

/** What the window hears while a Test runs: the names of the checks, then each check as it ends. */
export type TestProgress =
  | { readonly event: 'checks'; readonly names: readonly string[] }
  | { readonly event: 'check'; readonly check: TestCheck };

export interface ModelSettingsApi {
  readonly getSettings: () => Promise<SettingsResult>;
  readonly saveModel: (input: ModelInput) => Promise<SettingsResult>;
  readonly testModel: (input: ModelInput) => Promise<ModelTestResult>;
  /** Calls `listener` with the progress of each Test; returns the way to stop listening. */
  readonly onTestProgress: (listener: (progress: TestProgress) => void) => () => void;
  /** Runs the memory check on the connected model; it takes minutes, and only one runs at a time. */
  readonly runMemoryCheck: () => Promise<MemoryCheckResult>;
  /** Stops the run under way; its `runMemoryCheck` answers `cancelled`. */
  readonly cancelMemoryCheck: () => Promise<void>;
  /** Calls `listener` with the progress of each run; returns the way to stop listening. */
  readonly onMemoryCheckProgress: (listener: (progress: MemoryCheckProgress) => void) => () => void;
  readonly removeKey: () => Promise<SettingsResult>;
  /** Chooses what the chat runs on; it applies from the next answer. */
  readonly saveHarness: (harness: Harness) => Promise<SettingsResult>;
  /** Chooses the Claude Code model of one flow; it applies from the flow's next call. */
  readonly saveFlowModel: (input: FlowModelInput) => Promise<SettingsResult>;
  /** Sets what the background work may spend on Claude Code in an hour, in dollars; 0 is no cap. */
  readonly saveSpendCap: (dollars: number) => Promise<SettingsResult>;
  /** Asks the agent about Claude Code, with it chosen. It spends no tokens. */
  readonly checkClaudeCode: () => Promise<ClaudeCodeCheck>;
  readonly saveCollection: (input: CollectionInput) => Promise<SettingsResult>;
  /** Changes the applications and websites Construct may read, and the chats of each. */
  readonly saveReads: (input: ReadsInput) => Promise<SettingsResult>;
  /** Saves the answer to the first-start question and the chosen switches, in one step. */
  readonly answerCollection: (answer: CollectionAnswer) => Promise<SettingsResult>;
  /** Calls `listener` when the menu bar icon paused or resumed collection; returns the way to stop listening. */
  readonly onCollectionChanged: (listener: () => void) => () => void;
  /** Calls `listener` when an item of the menu bar icon names a page to show; returns the way to stop listening. */
  readonly onTrayShow: (listener: (target: TrayTarget) => void) => () => void;
  /** Says the page listens to `onTrayShow`; gives the target that waited for it, if any. */
  readonly trayListening: () => Promise<TrayTarget | null>;
}

export const SETTINGS_GET_CHANNEL = 'settings:get';
export const SETTINGS_SAVE_CHANNEL = 'settings:save-model';
export const SETTINGS_TEST_CHANNEL = 'settings:test-model';
export const SETTINGS_TEST_PROGRESS_CHANNEL = 'settings:test-progress';
export const SETTINGS_REMOVE_KEY_CHANNEL = 'settings:remove-key';
export const SETTINGS_COLLECTION_CHANNEL = 'settings:save-collection';
export const SETTINGS_READS_CHANNEL = 'settings:save-reads';
export const SETTINGS_HARNESS_CHANNEL = 'settings:save-harness';
export const SETTINGS_FLOW_MODEL_CHANNEL = 'settings:save-flow-model';
export const SETTINGS_SPEND_CAP_CHANNEL = 'settings:save-spend-cap';
export const SETTINGS_CLAUDE_CODE_CHANNEL = 'settings:check-claude-code';
export const SETTINGS_ANSWER_CHANNEL = 'settings:answer-collection';
export const SETTINGS_COLLECTION_CHANGED_CHANNEL = 'settings:collection-changed';
export const TRAY_SHOW_CHANNEL = 'tray:show';
export const TRAY_LISTENING_CHANNEL = 'tray:listening';

/**
 * What an item of the menu bar icon's menu asks the window to show. `settings` is what Construct
 * may read, and `model` the model: each is a tab of Settings.
 */
export type TrayTarget = 'question' | 'status' | 'settings' | 'model' | 'tracker';

export const DEFAULT_BASE_URL = 'https://api.openai.com/v1';
export const DEFAULT_MODEL = 'gpt-6-luna';

/** The settings of a page after a collection reply: only its collection, reads and notice are taken. */
export function withCollectionReply(
  current: SettingsResult | null,
  reply: {
    readonly collection: CollectionSettings;
    readonly reads: AllowedReads;
    readonly notice: string | null;
    readonly resumeRefused: string | null;
  },
): SettingsResult | null {
  return current?.ok
    ? {
        ...current,
        collection: reply.collection,
        reads: reply.reads,
        notice: reply.notice,
        resumeRefused: reply.resumeRefused,
      }
    : current;
}

/** The input of a bridge call, which comes from the window and so is checked. */
export function parseModelInput(value: unknown): ModelInput | null {
  if (!isRecord(value)) {
    return null;
  }
  const { baseUrl, model, apiKey, keyHeader } = value;
  if (typeof baseUrl !== 'string' || typeof model !== 'string') {
    return null;
  }
  if (
    (apiKey !== undefined && typeof apiKey !== 'string') ||
    (keyHeader !== undefined && typeof keyHeader !== 'string')
  ) {
    return null;
  }
  return {
    baseUrl,
    model,
    ...(apiKey !== undefined && { apiKey }),
    ...(keyHeader !== undefined && { keyHeader }),
  };
}

/** The input of a harness call, which comes from the window and so is checked. */
export function parseHarness(value: unknown): Harness | null {
  return isHarness(value) ? value : null;
}

/** `settings-set {"chat":{"harness":...}}` */
export function harnessSetLine(harness: Harness): string {
  return `settings-set ${JSON.stringify({ chat: { harness } })}`;
}

/** A name of a flow or of a source as the agent gives it: lower-case words joined by `_`. */
const agentName = /^[a-z]+(?:_[a-z]+)*$/;

/** The input of a flow model call, which comes from the window and so is checked. */
export function parseFlowModelInput(value: unknown): FlowModelInput | null {
  if (
    !isRecord(value) ||
    typeof value.flow !== 'string' ||
    !agentName.test(value.flow) ||
    !isClaudeModel(value.model)
  ) {
    return null;
  }
  return { flow: value.flow, model: value.model };
}

/** `settings-set {"chat":{"models":{"<flow>":"<model>"}}}` */
export function flowModelSetLine(input: FlowModelInput): string {
  return `settings-set ${JSON.stringify({ chat: { models: { [input.flow]: input.model } } })}`;
}

/** The input of a spend cap call, which comes from the window and so is checked: dollars, 0 or more. */
export function parseSpendCapInput(value: unknown): number | null {
  return isCount(value) ? value : null;
}

/** What the person typed in the cap field as dollars: empty is 0, no cap; anything but a number of 0 or more is `null`. */
export function parseSpendCapText(text: string): number | null {
  const trimmed = text.trim();
  return trimmed === '' ? 0 : parseSpendCapInput(Number(trimmed));
}

/** `settings-set {"chat":{"spend_cap_usd_per_hour":<dollars>}}` */
export function spendCapSetLine(dollars: number): string {
  return `settings-set ${JSON.stringify({ chat: { spend_cap_usd_per_hour: dollars } })}`;
}

/** The `models` of a reply's `chat`; an agent that does not send them has none to show. */
function parseFlowModels(chat: unknown): readonly FlowModel[] {
  if (!isRecord(chat) || chat.models === undefined) {
    return [];
  }
  if (!Array.isArray(chat.models)) {
    throw new Error('the agent reply has flow models that are not a list');
  }
  return chat.models.map((entry: unknown): FlowModel => {
    if (
      !isRecord(entry) ||
      typeof entry.flow !== 'string' ||
      !isClaudeModel(entry.model) ||
      !isClaudeModel(entry.default)
    ) {
      throw new Error('the agent reply has a flow model that is not readable');
    }
    return { flow: entry.flow, model: entry.model, defaultModel: entry.default };
  });
}

/** The input of a collection call: the switches it names, each a boolean, at least one. */
export function parseCollectionInput(value: unknown): CollectionInput | null {
  if (!isRecord(value)) {
    return null;
  }
  const { enabled, claudeCode, codex, chatgpt, claudeApp, screen, resumeAt } = value;
  const given = [enabled, claudeCode, codex, chatgpt, claudeApp, screen];
  if (
    resumeAt !== undefined &&
    (enabled !== false ||
      typeof resumeAt !== 'number' ||
      !Number.isFinite(new Date(resumeAt).getTime()))
  ) {
    return null;
  }
  // `enabled: false` is itself a switch, so the at-least-one-switch check below holds with a resume time.
  if (given.every((flag) => flag === undefined)) {
    return null;
  }
  if (given.some((flag) => flag !== undefined && typeof flag !== 'boolean')) {
    return null;
  }
  return {
    ...(typeof enabled === 'boolean' && { enabled }),
    ...(typeof claudeCode === 'boolean' && { claudeCode }),
    ...(typeof codex === 'boolean' && { codex }),
    ...(typeof chatgpt === 'boolean' && { chatgpt }),
    ...(typeof claudeApp === 'boolean' && { claudeApp }),
    ...(typeof screen === 'boolean' && { screen }),
    ...(typeof resumeAt === 'number' && { resumeAt }),
  };
}

function isChatList(value: unknown): value is string[] {
  return (
    Array.isArray(value) &&
    value.length <= MAX_CHATS &&
    value.every(
      (chat) =>
        typeof chat === 'string' &&
        chat.trim() !== '' &&
        chat.length <= MAX_CHAT_CHARS &&
        // eslint-disable-next-line no-control-regex
        !/[\u0000-\u001f\u007f-\u009f]/.test(chat),
    )
  );
}

/** The fields an app and a host update share, checked; `null` when one is of the wrong kind. */
function parseSharedFields(
  value: Record<string, unknown>,
): { readonly on?: boolean; readonly chats?: readonly string[] } | null {
  const { on, chats } = value;
  if (
    (on !== undefined && typeof on !== 'boolean') ||
    (chats !== undefined && !isChatList(chats))
  ) {
    return null;
  }
  return { ...(on !== undefined && { on }), ...(chats !== undefined && { chats }) };
}

function parseAppUpdate(value: unknown): AppUpdate | null {
  if (!isRecord(value)) {
    return null;
  }
  const { bundleId, name } = value;
  const shared = parseSharedFields(value);
  if (
    typeof bundleId !== 'string' ||
    bundleId.trim() === '' ||
    (name !== undefined && (typeof name !== 'string' || name.trim() === '')) ||
    shared === null
  ) {
    return null;
  }
  return { bundleId, ...(name !== undefined && { name }), ...shared };
}

function parseHostUpdate(value: unknown): HostUpdate | null {
  if (!isRecord(value)) {
    return null;
  }
  const { host } = value;
  const shared = parseSharedFields(value);
  if (typeof host !== 'string' || host.trim() === '' || shared === null) {
    return null;
  }
  return { host, ...shared };
}

/** The input of a reads call: the entries it changes, each checked, at least one. */
export function parseReadsInput(value: unknown): ReadsInput | null {
  if (!isRecord(value)) {
    return null;
  }
  const { apps = [], hosts = [] } = value;
  if (
    !Array.isArray(apps) ||
    !Array.isArray(hosts) ||
    apps.length + hosts.length === 0 ||
    apps.length > MAX_ENTRIES_PER_CALL ||
    hosts.length > MAX_ENTRIES_PER_CALL
  ) {
    return null;
  }
  const parsedApps = apps.map(parseAppUpdate);
  const parsedHosts = hosts.map(parseHostUpdate);
  if (!parsedApps.every((app) => app !== null) || !parsedHosts.every((host) => host !== null)) {
    return null;
  }
  return {
    ...(parsedApps.length > 0 && { apps: parsedApps }),
    ...(parsedHosts.length > 0 && { hosts: parsedHosts }),
  };
}

/** The input of an answer call: `allow` and up to 16 named sources, each a boolean. */
export function parseCollectionAnswer(value: unknown): CollectionAnswer | null {
  if (!isRecord(value) || typeof value.allow !== 'boolean' || !isRecord(value.chosen)) {
    return null;
  }
  const entries = Object.entries(value.chosen);
  if (
    entries.length > 16 ||
    entries.some(
      ([name, on]) => !agentName.test(name) || name === 'enabled' || typeof on !== 'boolean',
    )
  ) {
    return null;
  }
  return { allow: value.allow, chosen: Object.fromEntries(entries) as Record<string, boolean> };
}

/**
 * `settings-set {"answered":true,"collection":{...}}`: the answer and the switches in one step.
 * Collection is on when the person allowed it and chose at least one source. An Allow saves the
 * chosen switches even with collection off, so a source said no to stays off when Settings turns
 * collection on later; a decline saves only that collection is off.
 */
export function answerSetLine(answer: CollectionAnswer): string {
  const enabled = answer.allow && Object.values(answer.chosen).some(Boolean);
  const collection = answer.allow ? { enabled, ...answer.chosen } : { enabled };
  return `settings-set ${JSON.stringify({ answered: true, collection })}`;
}

/** `settings-set {"collection":{...}}`: the agent's names, and only the switches given. */
export function collectionSetLine(input: CollectionInput): string {
  const collection = {
    enabled: input.enabled,
    claude_code: input.claudeCode,
    codex: input.codex,
    chatgpt: input.chatgpt,
    claude_app: input.claudeApp,
    screen: input.screen,
    resume_at: input.resumeAt === undefined ? undefined : new Date(input.resumeAt).toISOString(),
  };
  return `settings-set ${JSON.stringify({ collection })}`;
}

/** `settings-set {"reads":{...}}`: the agent's names, and only the fields given. */
export function readsSetLine(input: ReadsInput): string {
  const reads = {
    ...(input.apps !== undefined && {
      apps: input.apps.map((app) => ({
        bundle_id: app.bundleId,
        name: app.name,
        on: app.on,
        chats: app.chats,
      })),
    }),
    ...(input.hosts !== undefined && {
      hosts: input.hosts.map((host) => ({ host: host.host, on: host.on, chats: host.chats })),
    }),
  };
  return `settings-set ${JSON.stringify({ reads })}`;
}

/** `{"model":{...}}` for `settings-set`; the key is sent only when there is one. */
export function settingsSetLine(input: ModelInput): string {
  const model: Record<string, string> = { base_url: input.baseUrl, model: input.model };
  if (input.apiKey !== undefined && input.apiKey !== '') {
    model.api_key = input.apiKey;
  }
  if (input.keyHeader !== undefined) {
    model.key_header = input.keyHeader;
  }
  return `settings-set ${JSON.stringify({ model })}`;
}

export const settingsGetLine = 'settings-get';
export const removeKeyLine = `settings-set ${JSON.stringify({ model: { remove_key: true } })}`;

/**
 * `settings-test {...}`: the typed values; a missing one is taken from the saved settings. The
 * agent answers a line for each check before the last line.
 */
export function settingsTestLine(input: ModelInput): string {
  const body: Record<string, string | boolean> = {};
  if (input.baseUrl !== '') {
    body.base_url = input.baseUrl;
  }
  if (input.model !== '') {
    body.model = input.model;
  }
  if (input.apiKey !== undefined && input.apiKey !== '') {
    body.api_key = input.apiKey;
  }
  if (input.keyHeader !== undefined) {
    body.key_header = input.keyHeader;
  }
  body.progress = true;
  return `settings-test ${JSON.stringify(body)}`;
}

function parseChats(value: unknown): readonly string[] {
  if (!Array.isArray(value) || !value.every((chat) => typeof chat === 'string')) {
    throw new Error('the agent reply has chats that are not text');
  }
  return value as string[];
}

/** The `reads` of a reply; an agent that does not send them has none to show. */
function parseReads(value: unknown): AllowedReads {
  if (value === undefined) {
    return { apps: [], hosts: [] };
  }
  if (!isRecord(value) || !Array.isArray(value.apps) || !Array.isArray(value.hosts)) {
    throw new Error('the agent reply has no list of what it may read');
  }
  const apps = value.apps.map((app: unknown): AllowedApp => {
    if (
      !isRecord(app) ||
      typeof app.bundle_id !== 'string' ||
      typeof app.name !== 'string' ||
      typeof app.on !== 'boolean'
    ) {
      throw new Error('the agent reply has an application that is not readable');
    }
    return { bundleId: app.bundle_id, name: app.name, on: app.on, chats: parseChats(app.chats) };
  });
  const hosts = value.hosts.map((host: unknown): AllowedHost => {
    if (!isRecord(host) || typeof host.host !== 'string' || typeof host.on !== 'boolean') {
      throw new Error('the agent reply has a website that is not readable');
    }
    return { host: host.host, on: host.on, chats: parseChats(host.chats) };
  });
  return { apps, hosts };
}

/** Turns a `settings-get` or `settings-set` reply into a result. */
export function parseSettingsReply(line: string): SettingsResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  const { model } = reply;
  if (
    !isRecord(model) ||
    typeof model.base_url !== 'string' ||
    typeof model.model !== 'string' ||
    typeof model.api_key_set !== 'boolean'
  ) {
    throw new Error('the agent reply has no model settings');
  }
  const { collection, notice } = reply;
  if (
    !isRecord(collection) ||
    typeof collection.enabled !== 'boolean' ||
    typeof collection.claude_code !== 'boolean' ||
    typeof collection.codex !== 'boolean' ||
    typeof collection.chatgpt !== 'boolean' ||
    typeof collection.claude_app !== 'boolean'
  ) {
    throw new Error('the agent reply has no collection settings');
  }
  const { supports } = reply;
  if (
    typeof collection.screen !== 'boolean' ||
    !isRecord(supports) ||
    typeof supports.screen !== 'boolean'
  ) {
    throw new Error('the agent reply has no screen settings');
  }
  const { chat } = reply;
  const parsedResume =
    typeof collection.resume_at === 'string' ? Date.parse(collection.resume_at) : Number.NaN;
  const resumeAt = Number.isFinite(parsedResume) ? parsedResume : undefined;
  const { answered, sources } = reply;
  if (
    typeof answered !== 'boolean' ||
    !Array.isArray(sources) ||
    !sources.every((name) => typeof name === 'string')
  ) {
    throw new Error('the agent reply has no first-start question');
  }
  return {
    ok: true,
    harness: isRecord(chat) && isHarness(chat.harness) ? chat.harness : 'model',
    flowModels: parseFlowModels(chat),
    spendCapUsdPerHour:
      isRecord(chat) && isCount(chat.spend_cap_usd_per_hour) ? chat.spend_cap_usd_per_hour : 0,
    model: {
      baseUrl: model.base_url,
      model: model.model,
      apiKeySet: model.api_key_set,
      keyHeader: typeof model.key_header === 'string' ? model.key_header : '',
    },
    collection: {
      enabled: collection.enabled,
      claudeCode: collection.claude_code,
      codex: collection.codex,
      chatgpt: collection.chatgpt,
      claudeApp: collection.claude_app,
      screen: collection.screen,
      ...(resumeAt !== undefined && { resumeAt }),
    },
    supportsScreen: supports.screen,
    reads: parseReads(reply.reads),
    notice: typeof notice === 'string' ? notice : null,
    resumeRefused: typeof reply.resume_refused === 'string' ? reply.resume_refused : null,
    answered,
    sources: sources as string[],
  };
}

function parseCheck(value: unknown): TestCheck {
  if (!isRecord(value) || typeof value.name !== 'string' || typeof value.result !== 'string') {
    throw new Error('the agent reply has a check that is not readable');
  }
  const { name, result } = value;
  if (result === 'works' || result === 'skipped') {
    return { name, result };
  }
  if (result === 'error') {
    if (typeof value.status !== 'number') {
      throw new Error('the agent reply has no status');
    }
    return { name, result, status: value.status };
  }
  if (isPlainFailure(result)) {
    return { name, result };
  }
  throw new Error('the agent gave an unknown check result');
}

function parseChecks(value: unknown): readonly TestCheck[] {
  if (value === undefined) {
    return [];
  }
  if (!Array.isArray(value)) {
    throw new Error('the agent reply has checks that are not a list');
  }
  return value.map(parseCheck);
}

function parseOutcome(reply: Record<string, unknown>): TestOutcome {
  const error = replyError(reply);
  if (error !== null) {
    return { result: 'failed', error };
  }
  switch (reply.result) {
    case 'works':
      if (typeof reply.text !== 'string') {
        throw new Error('the agent reply has no text');
      }
      return { result: 'works', text: reply.text };
    case 'error':
      if (typeof reply.status !== 'number') {
        throw new Error('the agent reply has no status');
      }
      return { result: 'error', status: reply.status };
    default:
      if (isPlainFailure(reply.result)) {
        return { result: reply.result };
      }
      throw new Error('the agent gave an unknown test result');
  }
}

/** One line of a `settings-test` answer: the names, a check as it ends, or the last line. */
export type TestLine =
  | { readonly kind: 'progress'; readonly progress: TestProgress }
  | { readonly kind: 'last'; readonly result: ModelTestResult };

/**
 * Turns a line of a `settings-test` answer into what it is. The last line has the result and,
 * from an agent that sends them, the entry of every check; the provider's own text is never in it.
 */
export function parseTestLine(line: string): TestLine {
  const reply = parseLine(line);
  if (Array.isArray(reply.checks) && Object.keys(reply).length === 1) {
    if (!reply.checks.every((name) => typeof name === 'string')) {
      throw new Error('the agent reply has a check name that is not text');
    }
    return { kind: 'progress', progress: { event: 'checks', names: reply.checks as string[] } };
  }
  if (reply.check !== undefined) {
    return { kind: 'progress', progress: { event: 'check', check: parseCheck(reply.check) } };
  }
  return { kind: 'last', result: { ...parseOutcome(reply), checks: parseChecks(reply.checks) } };
}
