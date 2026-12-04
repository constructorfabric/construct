import { isRecord, parseLine, replyError } from './agent-json';

/** A JSON value, as a fact's value may hold it. */
export type JsonValue =
  | string
  | number
  | boolean
  | null
  | readonly JsonValue[]
  | { readonly [key: string]: JsonValue };

/** A node's fields, as the gear holds them: the object of the node's kind. */
export type NodeFields = { readonly [key: string]: JsonValue };

/**
 * One node of the person's profile, with the gear's own names: a fact whose `property` is its kind and
 * whose `value` is the object of its fields. Who it came from and when its source asserted it are not
 * shown, so they are not kept.
 */
export interface ProfileNodeFact {
  /** The node's kind by its registered name, such as `project` or `commitment`. */
  readonly entity_kind: string;
  readonly fact_id: string;
  readonly property: string;
  readonly value: NodeFields;
  /** The id of the node that owns this one; an entry (a commitment, a decision) has one. */
  readonly owner?: string;
  /** When the gear stored the node (RFC 3339). */
  readonly stored_at: string;
}

/** The nodes of one kind. */
export interface ProfileCategory {
  readonly entity_kind: string;
  readonly facts: readonly ProfileNodeFact[];
}

export type ProfileResult =
  | { readonly ok: true; readonly categories: readonly ProfileCategory[] }
  | { readonly ok: false; readonly error: string };

/** A node one link away: which way the link goes, its fields, and the node. */
export interface Neighbour {
  /** `out` when the link starts at the node read, `in` when it ends there. */
  readonly direction: string;
  readonly fields: NodeFields;
  readonly node: ProfileNodeFact;
}

/** The neighbours of a node by one link kind, such as `works_on`. */
export interface NeighbourGroup {
  readonly link: string;
  readonly neighbours: readonly Neighbour[];
}

/** A tool and how many times it taught the profile what a node holds. */
export interface ToolCount {
  readonly tool: string;
  readonly count: number;
}

/** One node with what it owns, what it links to and where it was learned. */
export interface ProfileNode {
  readonly node: ProfileNodeFact;
  readonly owned: readonly ProfileNodeFact[];
  readonly neighbours: readonly NeighbourGroup[];
  readonly learned_from: readonly ToolCount[];
}

export type NodeResult =
  | { readonly ok: true; readonly node: ProfileNode }
  /** The gear has no such node (any more): forgotten here or elsewhere. */
  | { readonly ok: false; readonly missing: true }
  | { readonly ok: false; readonly missing?: false; readonly error: string };

export type VersionResult =
  | { readonly ok: true; readonly version: number | null }
  | { readonly ok: false; readonly error: string };

/** The line that has the agent erase the person; it takes no argument. */
export const eraseLine = 'memory-erase';

/**
 * Turns a `memory-erase` reply into a result. `started` and `running` are both an erasure that
 * the gear carries on; an error holds the agent's own fixed reason.
 */
export function parseEraseReply(line: string): EraseResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (reply.erasure !== 'started' && reply.erasure !== 'running') {
    throw new Error('the agent reply says nothing of an erasure');
  }
  return { ok: true, running: reply.erasure === 'running' };
}

/** The kinds whose names the Time tracker gives, which `memory-match` takes. */
export const matchKinds = ['project', 'activity', 'product'] as const;
export type MatchKind = (typeof matchKinds)[number];

/** An entry of the profile a name of the Time tracker may stand for. */
export interface MatchCandidate {
  readonly id: string;
  readonly name: string;
  readonly summary: string;
}

/** The names of one kind Memory could not match itself, and the profile's entries no name took. */
export interface MatchKindRequest {
  readonly kind: MatchKind;
  readonly names: readonly string[];
  readonly candidates: readonly MatchCandidate[];
}

export interface MatchRequest {
  readonly kinds: readonly MatchKindRequest[];
}

/** A name of the Time tracker the model matched to an entry of the profile. */
export interface NameMatch {
  readonly kind: MatchKind;
  readonly name: string;
  readonly id: string;
}

/**
 * What the agent answers: the matches it keeps for the request (`done`), or none yet while it asks
 * the model (`working`), when the model failed (`unavailable`) or with collection off (`off`).
 */
/** How the agent's matching of a request stands. */
export type MatchState = 'done' | 'working' | 'unavailable' | 'off';

export type MatchResult =
  | {
      readonly ok: true;
      readonly state: MatchState;
      readonly matches: readonly NameMatch[];
    }
  | { readonly ok: false; readonly error: string };

/** The most names, and the most entries, of one kind a request takes. */
export const maxMatchItems = 200;
const maxMatchText = 200;
const maxMatchSummary = 300;

function isMatchText(value: unknown): value is string {
  return typeof value === 'string' && value.trim() !== '' && value.length <= maxMatchText;
}

function isMatchKind(value: unknown): value is MatchKind {
  return matchKinds.some((kind) => kind === value);
}

/** A request of the window, which is not trusted: `null` unless every part has its shape. */
export function parseMatchRequest(value: unknown): MatchRequest | null {
  if (!isRecord(value) || !Array.isArray(value.kinds) || value.kinds.length > matchKinds.length) {
    return null;
  }
  const kinds: MatchKindRequest[] = [];
  for (const entry of value.kinds as unknown[]) {
    if (
      !isRecord(entry) ||
      !isMatchKind(entry.kind) ||
      kinds.some((one) => one.kind === entry.kind) ||
      !Array.isArray(entry.names) ||
      !Array.isArray(entry.candidates) ||
      entry.names.length > maxMatchItems ||
      entry.candidates.length > maxMatchItems
    ) {
      return null;
    }
    const names = entry.names as unknown[];
    const candidates = entry.candidates as unknown[];
    if (
      !names.every(isMatchText) ||
      !candidates.every(
        (candidate) =>
          isRecord(candidate) &&
          isMatchText(candidate.id) &&
          isMatchText(candidate.name) &&
          typeof candidate.summary === 'string',
      )
    ) {
      return null;
    }
    kinds.push({
      kind: entry.kind,
      names: names as string[],
      candidates: (candidates as MatchCandidate[]).map((candidate) => ({
        id: candidate.id,
        name: candidate.name,
        summary: candidate.summary.slice(0, maxMatchSummary),
      })),
    });
  }
  return { kinds };
}

/** `memory-match {...}`. */
export function matchLine(request: MatchRequest): string {
  return `memory-match ${JSON.stringify(request)}`;
}

/** Turns the reply to `memory-match` into a result. */
export function parseMatchReply(line: string): MatchResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  const { state, matches } = reply;
  if (
    reply.ok !== true ||
    (state !== 'done' && state !== 'working' && state !== 'unavailable' && state !== 'off') ||
    !Array.isArray(matches) ||
    !(matches as unknown[]).every(
      (one) =>
        isRecord(one) && isMatchKind(one.kind) && isMatchText(one.name) && isMatchText(one.id),
    )
  ) {
    throw new Error('the agent reply is not the matches of the names');
  }
  return {
    ok: true,
    state,
    matches: (matches as NameMatch[]).map(({ kind, name, id }) => ({ kind, name, id })),
  };
}

/** The gear's settings of the person, as far as the page needs them. */
export function parseErasing(body: unknown): boolean | null {
  return isRecord(body) && typeof body.erasure_in_progress === 'boolean'
    ? body.erasure_in_progress
    : null;
}

const factIdShape = /^[\w.~:-]{1,128}$/;

/**
 * Whether an id may go into a route: a short text of letters, digits and a few marks, and not a
 * dot segment. The page offers Delete only for such an id.
 */
export function isDeletableFactId(factId: string): boolean {
  return factIdShape.test(factId) && factId !== '.' && factId !== '..';
}

/** Whether a node is gone: it was forgotten, or it was already not there. */
export type FactDeleteResult =
  | { readonly ok: true }
  | { readonly ok: false; readonly error: string };

/**
 * The answer to "delete everything": the agent switched collection off and the gear has started
 * to erase, or was already erasing. Either way the page then waits for the gear to finish.
 */
export type EraseResult =
  /** `running`: an erasure was already on, and this request changed nothing. */
  { readonly ok: true; readonly running: boolean } | { readonly ok: false; readonly error: string };

/** Whether the gear is still erasing the person, read from its settings route. */
export type ErasingResult =
  | { readonly ok: true; readonly erasing: boolean }
  | { readonly ok: false; readonly error: string };

export interface MemoryApi {
  /** The person's profile: its nodes by kind. */
  readonly getMemoryProfile: () => Promise<ProfileResult>;
  /** One node with what it owns, what it links to and where it was learned. */
  readonly getMemoryNode: (factId: string) => Promise<NodeResult>;
  /** Only the profile's version, from a page of one fact. */
  readonly getMemoryVersion: () => Promise<VersionResult>;
  /**
   * Forgets one node by its id, with the nodes it owns and its links; the nodes it links to stay.
   * Sending it again after a failure is safe.
   */
  readonly deleteMemoryFact: (factId: string) => Promise<FactDeleteResult>;
  /** Asks the agent to erase everything about the person; it does not wait for the end. */
  readonly eraseEverything: () => Promise<EraseResult>;
  /** Whether the gear still reports an erasure that runs. */
  readonly getErasing: () => Promise<ErasingResult>;
  /**
   * Asks the agent which profile entry each name of the Time tracker Memory could not match itself
   * stands for; it never waits for the model.
   */
  readonly matchMemoryNames: (request: MatchRequest) => Promise<MatchResult>;
}

export const MEMORY_PROFILE_CHANNEL = 'memory:profile';
export const MEMORY_NODE_CHANNEL = 'memory:node';
export const MEMORY_VERSION_CHANNEL = 'memory:version';
export const MEMORY_DELETE_CHANNEL = 'memory:delete';
export const MEMORY_ERASE_CHANNEL = 'memory:erase';
export const MEMORY_ERASING_CHANNEL = 'memory:erasing';
export const MEMORY_MATCH_CHANNEL = 'memory:match';

/** What the app says when it cannot reach the gear; fixed texts that never hold an answer. */
export const reasonAgentNotRunning = 'the agent is not running';
export const reasonNotReady = 'Construct is not ready';

/**
 * Deepest nesting the page draws. What lies deeper is kept as its JSON text, so one fact with a
 * deep value is still listed with the rest.
 */
const maxDepth = 8;

function limitDepth(value: unknown, depth: number): JsonValue {
  if (value === null || ['string', 'number', 'boolean'].includes(typeof value)) {
    return value as JsonValue;
  }
  if (depth >= maxDepth) {
    return JSON.stringify(value);
  }
  if (Array.isArray(value)) {
    return value.map((item) => limitDepth(item, depth + 1));
  }
  return Object.fromEntries(
    Object.entries(value as Record<string, unknown>).map(([key, item]) => [
      key,
      limitDepth(item, depth + 1),
    ]),
  );
}

const kindShape = /^[a-z][a-z0-9_]{0,63}$/;

function parseKind(value: unknown): string | null {
  return typeof value === 'string' && kindShape.test(value) ? value : null;
}

function parseFields(value: unknown): NodeFields | null {
  // The gear stores the object of a node's fields; nothing else is a node the page can draw.
  return isRecord(value) && !Array.isArray(value) ? (limitDepth(value, 0) as NodeFields) : null;
}

function parseNodeFact(value: unknown, kind: string | null): ProfileNodeFact | null {
  if (!isRecord(value)) {
    return null;
  }
  const { fact_id, property, value: fields, owner, stored_at } = value;
  const entityKind = kind ?? parseKind(value.entity_kind);
  const parsed = parseFields(fields);
  if (
    entityKind === null ||
    typeof fact_id !== 'string' ||
    typeof property !== 'string' ||
    property === '' ||
    typeof stored_at !== 'string' ||
    Number.isNaN(Date.parse(stored_at)) ||
    (owner !== undefined && owner !== null && typeof owner !== 'string') ||
    parsed === null
  ) {
    return null;
  }
  return {
    entity_kind: entityKind,
    fact_id,
    property,
    value: parsed,
    ...(typeof owner === 'string' ? { owner } : {}),
    stored_at,
  };
}

function parseAll<T>(items: unknown, parse: (item: unknown) => T | null): T[] | null {
  if (!Array.isArray(items)) {
    return null;
  }
  const parsed: T[] = [];
  for (const item of items) {
    const one = parse(item);
    if (one === null) {
      return null;
    }
    parsed.push(one);
  }
  return parsed;
}

/** The profile read, or `null` when its answer is not of the shape the gear documents. */
export function parseProfile(body: unknown): readonly ProfileCategory[] | null {
  if (!isRecord(body)) {
    return null;
  }
  return parseAll(body.categories, (category) => {
    if (!isRecord(category)) {
      return null;
    }
    const kind = parseKind(category.entity_kind);
    const facts =
      kind === null ? null : parseAll(category.facts, (fact) => parseNodeFact(fact, kind));
    return kind === null || facts === null ? null : { entity_kind: kind, facts };
  });
}

function parseNeighbour(value: unknown): Neighbour | null {
  if (!isRecord(value) || typeof value.direction !== 'string') {
    return null;
  }
  const fields = parseFields(value.fields ?? {});
  const node = parseNodeFact(value.node, null);
  return fields === null || node === null ? null : { direction: value.direction, fields, node };
}

function parseToolCount(value: unknown): ToolCount | null {
  return isRecord(value) &&
    typeof value.tool === 'string' &&
    typeof value.count === 'number' &&
    Number.isSafeInteger(value.count) &&
    value.count >= 0
    ? { tool: value.tool, count: value.count }
    : null;
}

/** The read of one node, or `null` when its answer is not of the shape the gear documents. */
export function parseProfileNode(body: unknown): ProfileNode | null {
  if (!isRecord(body)) {
    return null;
  }
  const node = parseNodeFact(body.node, null);
  const owned = parseAll(body.owned, (item) => parseNodeFact(item, null));
  const neighbours = parseAll(body.neighbours, (group) => {
    if (!isRecord(group) || typeof group.link !== 'string') {
      return null;
    }
    const list = parseAll(group.neighbours, parseNeighbour);
    return list === null ? null : { link: group.link, neighbours: list };
  });
  const learned = parseAll(body.learned_from, parseToolCount);
  return node === null || owned === null || neighbours === null || learned === null
    ? null
    : { node, owned, neighbours, learned_from: learned };
}

/**
 * The profile's version from a page of the facts list: the page's own facts and its cursor are not
 * read, only the shape of the page and its `version`. `undefined` when the answer is not of the shape the gear
 * documents; `null` for a person without a profile.
 */
export function parseVersionPage(body: unknown): number | null | undefined {
  if (!isRecord(body) || !Array.isArray(body.items) || !isRecord(body.page_info)) {
    return undefined;
  }
  const { version } = body;
  if (version === undefined || version === null) {
    return null;
  }
  return typeof version === 'number' && Number.isSafeInteger(version) && version >= 0
    ? version
    : undefined;
}
