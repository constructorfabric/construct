import { isRecord, parseLine, replyError } from './agent-json';

/** Where a suggestion stands, as the agent names it: `open` is new, `running` has a run going. */
export type SuggestionState = 'open' | 'running' | 'closed' | 'dismissed';

const states: readonly SuggestionState[] = ['open', 'running', 'closed', 'dismissed'];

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
  readonly state: SuggestionState;
}

export type SuggestionsResult =
  | { readonly ok: true; readonly suggestions: readonly Suggestion[] }
  | { readonly ok: false; readonly error: string };

export type SuggestionDismissResult =
  | { readonly ok: true }
  | { readonly ok: false; readonly error: string };

export interface SuggestionsApi {
  readonly getSuggestions: () => Promise<SuggestionsResult>;
  readonly dismissSuggestion: (id: string) => Promise<SuggestionDismissResult>;
}

export const SUGGESTIONS_LIST_CHANNEL = 'suggestions:list';
export const SUGGESTIONS_DISMISS_CHANNEL = 'suggestions:dismiss';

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
    state: value.state as SuggestionState,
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

/** Turns the reply of `suggestion-dismiss` into a result. */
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

/** The groups of the page, in the order they show. */
export const stateOrder: readonly SuggestionState[] = ['open', 'running', 'closed', 'dismissed'];

/** The suggestions of each state, in the order the agent gave them (newest first). */
export function groupByState(
  suggestions: readonly Suggestion[],
): readonly { readonly state: SuggestionState; readonly items: readonly Suggestion[] }[] {
  return stateOrder
    .map((state) => ({ state, items: suggestions.filter((s) => s.state === state) }))
    .filter((group) => group.items.length > 0);
}

/** The options of a suggestion with Dismiss last. */
export function orderedChoices(choices: readonly SuggestionChoice[]): readonly SuggestionChoice[] {
  return [
    ...choices.filter((c) => c.id !== 'dismiss'),
    ...choices.filter((c) => c.id === 'dismiss'),
  ];
}
