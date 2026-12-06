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
}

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

export interface SuggestionsApi {
  readonly getSuggestions: () => Promise<SuggestionsResult>;
  readonly dismissSuggestion: (id: string) => Promise<SuggestionDismissResult>;
  readonly closeSuggestion: (id: string) => Promise<SuggestionCloseResult>;
  readonly replyToSuggestion: (id: string, reply: string) => Promise<SuggestionReplyResult>;
  readonly chooseSuggestion: (id: string, option: string) => Promise<SuggestionChooseResult>;
  /** The skills and preferences the run of an option would use; nothing runs. */
  readonly previewSuggestion: (id: string, option: string) => Promise<SuggestionPreviewResult>;
}

export const SUGGESTIONS_LIST_CHANNEL = 'suggestions:list';
export const SUGGESTIONS_DISMISS_CHANNEL = 'suggestions:dismiss';
export const SUGGESTIONS_CLOSE_CHANNEL = 'suggestions:close';
export const SUGGESTIONS_REPLY_CHANNEL = 'suggestions:reply';
export const SUGGESTIONS_CHOOSE_CHANNEL = 'suggestions:choose';
export const SUGGESTIONS_PREVIEW_CHANNEL = 'suggestions:preview';

/** Every suggestion in any state, newest first. */
export const suggestionsListLine = 'suggestions-all';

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

export function previewLine(id: string, option: string): string {
  return `suggestion-preview ${JSON.stringify({ id, option })}`;
}

/** The most characters of a reply the app sends. */
export const maxReplyText = 4000;

/** The reply is free text, so the line carries it as JSON: one line whatever the reply holds. */
export function replyLine(id: string, reply: string): string {
  return `suggestion-reply ${JSON.stringify({ id, reply })}`;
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

/** The tabs of the page, in the order they show. */
export type SuggestionGroup = 'new' | 'running' | 'done';

export const groupOrder: readonly SuggestionGroup[] = ['new', 'running', 'done'];

/**
 * The tab a suggestion shows in. An open one is new until a run starts; a run that failed puts it
 * back among the new ones, with its options to choose again. A run that ended, or a suggestion
 * the person closed, is done. A dismissed one shows in none: the agent may still list it.
 */
export function groupOf(suggestion: Suggestion): SuggestionGroup | null {
  if (suggestion.state === 'dismissed') {
    return null;
  }
  if (suggestion.state === 'closed') {
    return 'done';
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

/** Whether the person can reply to the suggestion and close it: it is open and its run is done. */
export function canReply(suggestion: Suggestion): boolean {
  return suggestion.state === 'open' && suggestion.run?.status === 'done';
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
          },
        }
      : s,
  );
}
