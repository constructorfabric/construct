import { isRecord, parseLine, replyError } from './agent-json';

/** Where a suggestion stands, as the agent names it. */
export type SuggestionState = 'open' | 'closed' | 'dismissed';

const states: readonly SuggestionState[] = ['open', 'closed', 'dismissed'];

/** How the run of an option stands, as the agent names it. */
export type RunStatus = 'running' | 'done' | 'failed';

const runStatuses: readonly RunStatus[] = ['running', 'done', 'failed'];

/** The last run of an option on a suggestion; the agent sends none for a suggestion with no run. */
export interface SuggestionRun {
  readonly status: RunStatus;
  /** The final message while the run is done; one line of why while it failed. */
  readonly message: string;
  /** The option the run was started for. */
  readonly option: string;
  /** The folder the run works in; empty until the agent has chosen one. */
  readonly folder: string;
  /** The names of the skills the run used; empty when it used none, or an older agent says nothing. */
  readonly skills: readonly string[];
  /**
   * Whether the agent started, so the run has a session to go on in. A finished run always has;
   * a failed one does when it was stopped or interrupted, and not when Claude Code never started.
   * An older agent says nothing, which reads as no.
   */
  readonly began: boolean;
}

export interface SuggestionChoice {
  readonly id: string;
  readonly label: string;
  /** One line of what the option does. */
  readonly does: string;
}

/** A thing of the profile a suggestion is linked to; it opens its page in Memory. */
export interface SuggestionLink {
  readonly id: string;
  readonly name: string;
}

/** One thing Construct knows about the work; the kinds are an open set. */
export interface SuggestionFact {
  readonly kind: string;
  readonly name: string;
  /** A web address of the thing, or empty. */
  readonly link: string;
}

/** The task of the tracker the suggestion is about: the id, and its page when it is known. */
export interface SuggestionTask {
  readonly id: string;
  readonly link: string;
}

export interface Suggestion {
  readonly id: string;
  readonly kind: 'request' | 'idea';
  /** Who asked; "you" for an idea. */
  readonly from: string;
  readonly what: string;
  /** One line of what Construct would do. */
  readonly line: string;
  /** Where it was seen: the source, the time, and what the record said. */
  readonly source: string;
  readonly time: string;
  readonly quote: string;
  readonly choices: readonly SuggestionChoice[];
  /** Empty until the agent links suggestions to the profile. */
  readonly links: readonly SuggestionLink[];
  /** What else Construct knows about the work: none when it knows nothing. */
  readonly facts: readonly SuggestionFact[];
  /** The task made for it or seen for it; `null` while there is none. */
  readonly task: SuggestionTask | null;
  readonly state: SuggestionState;
  readonly run: SuggestionRun | null;
  /**
   * Log my time only: how the last report of its run said it went, which the page shows beside
   * Done. It is left out of a suggestion that is not one, and until a run has reported.
   */
  readonly logged?: LogOutcome;
  /**
   * Log my time only: what a run started now would be asked to add, by ticket and day, as of the
   * agent's last look at the Time tracker (or, after a run, what no report says is in the
   * tracker). Left out of a suggestion that is not one, and when there is none.
   */
  readonly pending?: readonly PlannedLine[];
  /**
   * Log my time only: whether what the runs of its period added is not known, so that some of
   * the time may be in the tracker already. Left out when it is.
   */
  readonly unsure?: boolean;
}

/** One line of the time Log my time would add: a ticket, the day it is for, and the minutes. */
export interface PlannedLine {
  readonly ticket: string;
  /** The day, as `YYYY-MM-DD`. */
  readonly day: string;
  readonly minutes: number;
}

/**
 * How a run of Log my time ended: `all` of the list is in the tracker, `partly` or `nothing` of
 * it is, or `unknown` when the report did not say.
 */
export type LogOutcome = 'all' | 'partly' | 'nothing' | 'unknown';

const logOutcomes: readonly string[] = ['all', 'partly', 'nothing', 'unknown'];

export type SuggestionsResult =
  | { readonly ok: true; readonly suggestions: readonly Suggestion[] }
  | { readonly ok: false; readonly error: string };

export type SuggestionDismissResult =
  | { readonly ok: true }
  | { readonly ok: false; readonly error: string };

export type SuggestionCloseResult = SuggestionDismissResult;

/** The answer to a reply: it comes when the run the reply started has ended. */
export type SuggestionReplyResult = SuggestionDismissResult;

/** The answer to an option: it comes when the run the option started has ended. */
export type SuggestionChooseResult = SuggestionDismissResult;

/**
 * The answer to what the person typed: it comes when the run it started has ended. A run that
 * ended in failure is an answer too, so the page can keep the words for the next try.
 */
export type SuggestionInstructResult =
  | { readonly ok: true; readonly failed: boolean }
  | { readonly ok: false; readonly error: string };

/** What the run of an option uses of the person's setup, as the agent lists it. */
export interface SuggestionUses {
  readonly skills: readonly string[];
  readonly preferences: readonly string[];
}

/** Where the run of an option would work. */
export interface SuggestionPlace {
  readonly folder: string;
  /** The folder is the default one: nothing the suggestion knows points to it. */
  readonly generic: boolean;
}

export type SuggestionPreviewResult =
  | { readonly ok: true; readonly uses: SuggestionUses; readonly place: SuggestionPlace | null }
  | { readonly ok: false; readonly error: string };

/** One step of a run: what the agent said, or one short line of what it did. */
export interface ProgressEntry {
  /** Grows with every entry of a run; the page asks for the ones after the last it has. */
  readonly seq: number;
  /** `reply` marks where the person's reply went to the session; it has no text. */
  readonly kind: 'text' | 'tool' | 'reply';
  readonly text: string;
}

/** What the run of a suggestion has done so far, as the agent tells it. */
export interface RunProgress {
  /** Whether the run is going now. */
  readonly running: boolean;
  /** The session whose steps these are: a new run has a new one, and the page starts over. */
  readonly session: string;
  /** The number of the latest entry, 0 when there is none. */
  readonly last: number;
  readonly entries: readonly ProgressEntry[];
}

export type SuggestionProgressResult =
  | ({ readonly ok: true } & RunProgress)
  | { readonly ok: false; readonly error: string };

/**
 * Where the last run of a suggestion left its coding-agent session, as the agent tells it: the
 * session, whether Claude Code still keeps it, the folder the run worked in, and its last message.
 */
export interface SessionInfo {
  readonly session: string;
  readonly kept: boolean;
  readonly folder: string;
  readonly last: string;
}

export type SuggestionSessionResult =
  | ({ readonly ok: true } & SessionInfo)
  | { readonly ok: false; readonly error: string };

/**
 * Whether the run of a suggestion can be continued in the Claude desktop app, and if not, why.
 * `mode` is how: `resume` picks the run's own session up, `new` starts a session in the run's
 * folder with its last message, for a session Claude Code no longer keeps.
 */
export type SuggestionContinueCheck =
  | {
      readonly ok: true;
      readonly available: boolean;
      readonly reason: string;
      readonly mode: 'resume' | 'new';
    }
  | { readonly ok: false; readonly error: string };

export type SuggestionContinueResult =
  | { readonly ok: true }
  | { readonly ok: false; readonly error: string };

export interface SuggestionsApi {
  readonly getSuggestions: () => Promise<SuggestionsResult>;
  readonly dismissSuggestion: (id: string) => Promise<SuggestionDismissResult>;
  readonly closeSuggestion: (id: string) => Promise<SuggestionCloseResult>;
  readonly replyToSuggestion: (id: string, reply: string) => Promise<SuggestionReplyResult>;
  readonly chooseSuggestion: (id: string, option: string) => Promise<SuggestionChooseResult>;
  /** Runs the coding agent on what the person typed, for a suggestion with no option to run. */
  readonly instructSuggestion: (
    id: string,
    instruction: string,
  ) => Promise<SuggestionInstructResult>;
  /**
   * The folder, skills and preferences the run of an option would use; nothing runs. For the
   * option `instruct` the words typed so far are given too.
   */
  readonly previewSuggestion: (
    id: string,
    option: string,
    instruction?: string,
  ) => Promise<SuggestionPreviewResult>;
  /** What the run has done after the entry numbered `after` (0 for all). Answers at once. */
  readonly getSuggestionProgress: (id: string, after: number) => Promise<SuggestionProgressResult>;
  /** Whether the run can be opened in the Claude desktop app now. Answers at once. */
  readonly canContinueSuggestion: (id: string) => Promise<SuggestionContinueCheck>;
  /** Opens the run's session in the Claude desktop app. */
  readonly continueSuggestion: (id: string) => Promise<SuggestionContinueResult>;
  /**
   * Log my time, from the Time tracker: the suggestion of that name is made now when there is time
   * on tickets to log and none is open, and its id comes back. Nothing runs: the person's press of
   * Log it does.
   */
  readonly makeTimeCard: () => Promise<TimeCardResult>;
}

/**
 * The suggestion Log my time, as the agent answers to the button of the Time tracker, or why there
 * is none ("Nothing to submit since 5 Dec 10:15").
 */
export type TimeCardResult =
  | { readonly ok: true; readonly id: string; readonly running: boolean }
  | { readonly ok: false; readonly error: string };

export const SUGGESTIONS_LIST_CHANNEL = 'suggestions:list';
export const SUGGESTIONS_TIME_CARD_CHANNEL = 'suggestions:time-card';
export const SUGGESTIONS_DISMISS_CHANNEL = 'suggestions:dismiss';
export const SUGGESTIONS_CLOSE_CHANNEL = 'suggestions:close';
export const SUGGESTIONS_REPLY_CHANNEL = 'suggestions:reply';
export const SUGGESTIONS_CHOOSE_CHANNEL = 'suggestions:choose';
export const SUGGESTIONS_INSTRUCT_CHANNEL = 'suggestions:instruct';
export const SUGGESTIONS_PREVIEW_CHANNEL = 'suggestions:preview';
export const SUGGESTIONS_PROGRESS_CHANNEL = 'suggestions:progress';
export const SUGGESTIONS_CAN_CONTINUE_CHANNEL = 'suggestions:can-continue';
export const SUGGESTIONS_CONTINUE_CHANNEL = 'suggestions:continue';

/** Every suggestion in any state, newest first. */
export const suggestionsListLine = 'suggestions-all';

/** Makes the suggestion Log my time when there is time to log; the agent runs nothing for it. */
export const timeCardLine = 'suggestion-time-card';

/** The `source` of the suggestion Log my time: the agent makes it from the Time tracker's numbers. */
export const TIME_TRACKER_SOURCE = 'time-tracker';

/** The option of that suggestion that runs it: the one the Time tracker's button chooses. */
export const LOG_TIME_OPTION = 'log_time';

/** The option that goes on after the person looked in the tracker: it adds every line not reported. */
export const LOG_CHECKED_OPTION = 'log_checked';

/** The id comes from the window: only the shape the agent makes is put in a command. */
const idShape = /^[0-9a-f]{16}$/;

export function isSuggestionId(value: unknown): value is string {
  return typeof value === 'string' && idShape.test(value);
}

export function dismissLine(id: string): string {
  return `suggestion-dismiss ${id}`;
}

export function closeLine(id: string): string {
  return `suggestion-close ${id}`;
}

/** The option that keeps the suggestion in Memory; every other option but Dismiss runs the agent. */
export const ADD_ITEM_OPTION = 'add_item';

/** The option that does the work of the task a suggestion has; it follows Create a task. */
export const IMPLEMENT_OPTION = 'implement';

/** The option comes from the window too: only the shape the agent gives its options is sent. */
const optionShape = /^[a-z][a-z_]{0,31}$/;

export function isOptionId(value: unknown): value is string {
  return typeof value === 'string' && optionShape.test(value);
}

/** Add as my item is its own command; any other option runs the person's coding agent. */
export function chooseLine(id: string, option: string): string {
  return option === ADD_ITEM_OPTION
    ? `suggestion-add-item ${id}`
    : `suggestion-run ${JSON.stringify({ id, option })}`;
}

/**
 * What the run of `option` would use. For the option `instruct` the words typed so far go too: the
 * folder, the skills and the preferences follow what they name.
 */
export function previewLine(id: string, option: string, instruction?: string): string {
  const request = instruction === undefined ? { id, option } : { id, option, instruction };
  return `suggestion-preview ${JSON.stringify(request)}`;
}

/** The steps of the run after the entry numbered `after`; the agent knows the id alone as well. */
export function progressLine(id: string, after: number): string {
  return `suggestion-progress ${JSON.stringify({ id, after })}`;
}

/** Where the last run of the suggestion left its session; the agent runs nothing for it. */
export function sessionLine(id: string): string {
  return `suggestion-session ${JSON.stringify({ id })}`;
}

/** The most characters of the words the app sends for a suggestion: a reply, or an instruction. */
export const maxWordsText = 4000;

/** The reply is free text, so the line carries it as JSON: one line whatever the reply holds. */
export function replyLine(id: string, reply: string): string {
  return `suggestion-reply ${JSON.stringify({ id, reply })}`;
}

/** The option that records a run of what the person typed; no suggestion offers it as a button. */
export const INSTRUCT_OPTION = 'instruct';

/** An instruction is free text too: it goes in the same line as a run, as JSON. */
export function instructLine(id: string, instruction: string): string {
  return `suggestion-run ${JSON.stringify({ id, option: INSTRUCT_OPTION, instruction })}`;
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : '';
}

function parseChoice(value: unknown): SuggestionChoice | null {
  if (!isRecord(value) || typeof value.id !== 'string' || typeof value.label !== 'string') {
    return null;
  }
  return { id: value.id, label: value.label, does: text(value.does) };
}

function parseLink(value: unknown): SuggestionLink | null {
  if (!isRecord(value) || typeof value.id !== 'string' || typeof value.name !== 'string') {
    return null;
  }
  return { id: value.id, name: value.name };
}

function strings(value: unknown): readonly string[] {
  return Array.isArray(value)
    ? value.filter((item): item is string => typeof item === 'string' && item.trim() !== '')
    : [];
}

function parseRun(value: unknown): SuggestionRun | null {
  if (!isRecord(value)) {
    return null;
  }
  const status = runStatuses.find((known) => known === value.status);
  return status === undefined
    ? null
    : {
        status,
        message: text(value.message),
        option: text(value.option),
        folder: text(value.folder),
        skills: strings(value.skills),
        began: value.began === true,
      };
}

/** Only a web address is a link: anything else the agent sends is shown as text, never opened. */
function webLink(value: unknown): string {
  return typeof value === 'string' && /^https?:\/\/\S+$/.test(value) ? value : '';
}

function parseFact(value: unknown): SuggestionFact | null {
  if (!isRecord(value) || typeof value.kind !== 'string' || typeof value.name !== 'string') {
    return null;
  }
  return value.kind.trim() === '' || value.name.trim() === ''
    ? null
    : { kind: value.kind, name: value.name, link: webLink(value.link) };
}

function parsePlanned(value: unknown): PlannedLine | null {
  if (
    !isRecord(value) ||
    typeof value.ticket !== 'string' ||
    typeof value.day !== 'string' ||
    typeof value.minutes !== 'number' ||
    !Number.isInteger(value.minutes) ||
    value.minutes <= 0
  ) {
    return null;
  }
  return { ticket: value.ticket, day: value.day, minutes: value.minutes };
}

function parseTask(value: unknown): SuggestionTask | null {
  if (!isRecord(value) || typeof value.id !== 'string' || value.id.trim() === '') {
    return null;
  }
  return { id: value.id, link: webLink(value.link) };
}

function parseSuggestion(value: unknown): Suggestion {
  if (
    !isRecord(value) ||
    typeof value.id !== 'string' ||
    (value.kind !== 'request' && value.kind !== 'idea') ||
    !states.some((state) => state === value.state)
  ) {
    throw new Error('the agent reply is not a suggestion');
  }
  const choices = Array.isArray(value.choices) ? value.choices : [];
  const links = Array.isArray(value.links) ? value.links : [];
  const facts = Array.isArray(value.facts) ? value.facts : [];
  const outcome = isRecord(value.time_log) ? text(value.time_log.outcome) : '';
  const pending =
    isRecord(value.time_log) && Array.isArray(value.time_log.pending)
      ? value.time_log.pending.map(parsePlanned).filter((line) => line !== null)
      : [];
  const unsure = isRecord(value.time_log) && value.time_log.unsure === true;
  return {
    id: value.id,
    kind: value.kind,
    from: text(value.from),
    what: text(value.what),
    line: text(value.line),
    source: text(value.source),
    time: text(value.time),
    quote: text(value.quote),
    choices: choices.map(parseChoice).filter((choice) => choice !== null),
    links: links.map(parseLink).filter((link) => link !== null),
    facts: facts.map(parseFact).filter((fact) => fact !== null),
    task: parseTask(value.task),
    state: value.state as SuggestionState,
    run: parseRun(value.run),
    ...(logOutcomes.includes(outcome) ? { logged: outcome as LogOutcome } : {}),
    ...(pending.length > 0 ? { pending } : {}),
    ...(unsure ? { unsure } : {}),
  };
}

/** Turns the reply of `suggestions-all` into a result; anything else is an error. */
export function parseSuggestionsReply(line: string): SuggestionsResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (!Array.isArray(reply.suggestions)) {
    throw new Error('the agent reply is not a list of suggestions');
  }
  return { ok: true, suggestions: reply.suggestions.map(parseSuggestion) };
}

/**
 * Turns the reply of `suggestion-dismiss`, `suggestion-close`, `suggestion-reply`,
 * `suggestion-run` or `suggestion-add-item` into a result.
 */
export function parseDismissReply(line: string): SuggestionDismissResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (!isRecord(reply.suggestion)) {
    throw new Error('the agent reply is not a dismissed suggestion');
  }
  return { ok: true };
}

/** Turns the reply of `suggestion-time-card` into a result; the error is a line for the person. */
export function parseTimeCardReply(line: string): TimeCardResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (!isRecord(reply.suggestion) || !isSuggestionId(reply.suggestion.id)) {
    throw new Error('the agent reply is not a suggestion');
  }
  const run = parseRun(reply.suggestion.run);
  return { ok: true, id: reply.suggestion.id, running: run?.status === 'running' };
}

/**
 * The latest suggestion Log my time that is still on the page, with its group: the Time tracker's
 * button shows the same state the card does. `null` when there is none.
 */
export function timeCardOf(
  suggestions: readonly Suggestion[],
): { readonly suggestion: Suggestion; readonly group: SuggestionGroup } | null {
  for (const suggestion of suggestions) {
    // A closed one is out of the way: it stays on the page, in Done, but the button has done with
    // it, unless a reply to it is going.
    const away = suggestion.state === 'closed' && suggestion.run?.status !== 'running';
    const group = suggestion.source === TIME_TRACKER_SOURCE && !away ? groupOf(suggestion) : null;
    if (group !== null) {
      return { suggestion, group };
    }
  }
  return null;
}

/**
 * Turns the reply of `suggestion-run` with an instruction into a result: the suggestion with its
 * run, which may have ended in failure.
 */
export function parseInstructReply(line: string): SuggestionInstructResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (!isRecord(reply.suggestion)) {
    throw new Error('the agent reply is not a suggestion');
  }
  const run = parseRun(reply.suggestion.run);
  return { ok: true, failed: run?.status === 'failed' };
}

/** Turns the reply of `suggestion-preview` into a result; anything else is an error. */
export function parsePreviewReply(line: string): SuggestionPreviewResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (!isRecord(reply.uses)) {
    throw new Error('the agent reply is not a preview');
  }
  return {
    ok: true,
    uses: { skills: strings(reply.uses.skills), preferences: strings(reply.uses.preferences) },
    place:
      typeof reply.folder === 'string' && reply.folder !== ''
        ? { folder: reply.folder, generic: reply.generic === true }
        : null,
  };
}

function parseEntry(value: unknown): ProgressEntry | null {
  if (
    !isRecord(value) ||
    typeof value.seq !== 'number' ||
    !Number.isSafeInteger(value.seq) ||
    value.seq < 1
  ) {
    return null;
  }
  const kind = value.kind === 'text' || value.kind === 'tool' || value.kind === 'reply';
  return kind
    ? { seq: value.seq, kind: value.kind as ProgressEntry['kind'], text: text(value.text) }
    : null;
}

/**
 * Turns the reply of `suggestion-progress` into a result. An agent that does not know the command
 * answers with an error, which the page takes as no live steps; an entry it cannot read is left out.
 */
export function parseProgressReply(line: string): SuggestionProgressResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (!Array.isArray(reply.entries) || typeof reply.running !== 'boolean') {
    throw new Error('the agent reply is not the progress of a run');
  }
  const last = typeof reply.last === 'number' && reply.last >= 0 ? reply.last : 0;
  return {
    ok: true,
    running: reply.running,
    session: text(reply.session),
    last,
    entries: reply.entries.map(parseEntry).filter((entry) => entry !== null),
  };
}

/** Turns the reply of `suggestion-session` into a result. */
export function parseSessionReply(line: string): SuggestionSessionResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (typeof reply.session !== 'string' || typeof reply.kept !== 'boolean') {
    throw new Error('the agent reply is not the session of a run');
  }
  return {
    ok: true,
    session: reply.session,
    kept: reply.kept,
    folder: text(reply.folder),
    last: text(reply.last),
  };
}

/**
 * The entries of `have` and those that `next` brings, for the run of one session. A reader that
 * asked for what came after the last entry it had gets the entries that follow; another session
 * (a new run) or a latest number below what it had (the agent started over) replaces what it had.
 * The most entries kept are those the agent keeps.
 */
export function mergeProgress(
  have: RunProgress | null,
  next: RunProgress,
  limit = 200,
): RunProgress {
  const sameRun = have !== null && have.session === next.session && next.last >= have.last;
  const known = sameRun ? have.entries : [];
  const seen = known.at(-1)?.seq ?? 0;
  const entries = [...known, ...next.entries.filter((entry) => entry.seq > seen)];
  return { ...next, entries: entries.slice(Math.max(0, entries.length - limit)) };
}

/**
 * The latest thing the run did, as one line for its row: the first line of the last text or tool
 * entry. `null` when the run has no step yet.
 */
export function latestStep(progress: RunProgress | undefined): string | null {
  for (const entry of [...(progress?.entries ?? [])].reverse()) {
    const line =
      entry.kind === 'reply'
        ? undefined
        : entry.text.split('\n').find((part) => part.trim() !== '');
    if (line !== undefined) {
      return line.trim();
    }
  }
  return null;
}

/** The tabs of the page, in the order they show. */
export type SuggestionGroup = 'new' | 'running' | 'done';

export const groupOrder: readonly SuggestionGroup[] = ['new', 'running', 'done'];

/**
 * The tab a suggestion shows in. An open one is new until a run starts; a run that failed puts it
 * back among the new ones, with its options to choose again. A run that ended, or a suggestion
 * the person closed, is done, unless a reply to it is going: it is in progress until that ends. A
 * dismissed one shows in none: the agent may still list it.
 */
export function groupOf(suggestion: Suggestion): SuggestionGroup | null {
  if (suggestion.state === 'dismissed') {
    return null;
  }
  if (suggestion.state === 'closed') {
    return suggestion.run?.status === 'running' ? 'running' : 'done';
  }
  switch (suggestion.run?.status) {
    case 'running':
      return 'running';
    case 'done':
      return 'done';
    default:
      return 'new';
  }
}

/** How many suggestions are new; the sidebar shows it. */
export function newCount(suggestions: readonly Suggestion[]): number {
  return suggestions.filter((s) => groupOf(s) === 'new').length;
}

/** Why a Dismiss of one suggestion did not go through. */
export interface DismissFailure {
  readonly id: string;
  readonly reason: string;
}

/**
 * A failed Dismiss is told only while its suggestion is still new: once the suggestion has moved
 * to another group (the person closed it another way), the failure is about nothing on the page.
 */
export function failureWhileNew(
  suggestions: readonly Suggestion[],
  failure: DismissFailure | null,
): DismissFailure | null {
  return failure !== null && suggestions.some((s) => s.id === failure.id && groupOf(s) === 'new')
    ? failure
    : null;
}

/** The suggestions of each tab, empty ones too, in the order the agent gave them (newest first). */
export function groupSuggestions(
  suggestions: readonly Suggestion[],
): readonly { readonly group: SuggestionGroup; readonly items: readonly Suggestion[] }[] {
  return groupOrder.map((group) => ({
    group,
    items: suggestions.filter((s) => groupOf(s) === group),
  }));
}

/**
 * Whether the person can reply to the suggestion: its run is done (also when they closed it), or
 * it is open and its run failed after the agent had started (it was stopped or interrupted), so
 * the session goes on.
 */
export function canReply(suggestion: Suggestion): boolean {
  const run = suggestion.run;
  if (run === null) {
    return false;
  }
  if (suggestion.state === 'closed') {
    return run.status === 'done';
  }
  return (
    suggestion.state === 'open' && (run.status === 'done' || (run.status === 'failed' && run.began))
  );
}

/** Whether the person can close the suggestion with their reply: its run is done. */
export function canClose(suggestion: Suggestion): boolean {
  return suggestion.state === 'open' && suggestion.run?.status === 'done';
}

/** Whether the run has a session the Claude desktop app could open: it is not going, and began. */
export function hasSession(suggestion: Suggestion): boolean {
  const run = suggestion.run;
  return run !== null && (run.status === 'done' || (run.status === 'failed' && run.began));
}

/**
 * Whether the person can tell Construct what to do: the suggestion is new and none of its options
 * runs the agent (Add as my item and Dismiss do not), so there is nothing to choose. A run of the
 * words that failed after its session began is gone on with by the reply, not by a second field.
 */
export function canInstruct(suggestion: Suggestion): boolean {
  return (
    groupOf(suggestion) === 'new' &&
    !canReply(suggestion) &&
    suggestion.choices.every((choice) => choice.id === 'dismiss' || choice.id === ADD_ITEM_OPTION)
  );
}

/**
 * The option a finished card goes on with: Implement it, once a run has made the task (or the task
 * was seen) and the run that ended was not that one. `null` for any other card.
 */
export function followUp(suggestion: Suggestion): SuggestionChoice | null {
  if (
    suggestion.state !== 'open' ||
    suggestion.run?.status !== 'done' ||
    suggestion.run.option === IMPLEMENT_OPTION ||
    suggestion.task === null
  ) {
    return null;
  }
  return suggestion.choices.find((choice) => choice.id === IMPLEMENT_OPTION) ?? null;
}

/** The suggestions as the page shows them while the runs and replies in `replying` go on. */
export function withReplying(
  suggestions: readonly Suggestion[],
  replying: ReadonlySet<string>,
): readonly Suggestion[] {
  return suggestions.map((s) =>
    replying.has(s.id)
      ? {
          ...s,
          run: {
            status: 'running',
            message: '',
            option: s.run?.option ?? '',
            folder: s.run?.folder ?? '',
            skills: [],
            began: s.run?.began ?? false,
          },
        }
      : s,
  );
}
