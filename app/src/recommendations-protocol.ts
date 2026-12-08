import { isCount, isRecord, parseLine, replyError } from './agent-json';
import { parseDays, readingHistoryError } from './dashboard-protocol';
import type { DayBounds } from './dashboard-protocol';

/** What a recommendation changes about the work, as the agent names it. */
export const categories = ['Automate', 'Consolidate', 'Focus'] as const;
export type Category = (typeof categories)[number];

/** The most recommendations the agent gives. */
export const maxRecommendations = 3;

/** The days the recommendations are counted from: the last 30. */
export const recommendationDays = 30;

const maxText = 600;

/** One recommendation to save time, as a card shows it. */
export interface Recommendation {
  readonly category: Category;
  /** The activity of the common list the recommendation is for. */
  readonly activity: string;
  readonly title: string;
  /** The saving in whole minutes a week, from the low end to the high one. */
  readonly low: number;
  readonly high: number;
  /** The reason, with the assumptions the saving rests on. */
  readonly why: string;
}

export interface RecommendationsInput {
  /** The days the recommendations are counted from, as `dashboard-numbers` takes them. */
  readonly days: readonly DayBounds[];
}

/**
 * What the agent knows of the recommendations: the cards (`done`, an empty list when too little
 * recurs), or that it is asking the person's model (`working`).
 */
export type RecommendationsResult =
  | {
      readonly ok: true;
      readonly state: 'done' | 'working';
      readonly recommendations: readonly Recommendation[];
    }
  | { readonly ok: false; readonly error: string; readonly reading?: true };

export interface RecommendationsApi {
  readonly getRecommendations: (input: RecommendationsInput) => Promise<RecommendationsResult>;
}

export const RECOMMENDATIONS_CHANNEL = 'recommendations:get';

/** The input of a bridge call, which comes from the window and so is checked. */
export function parseRecommendationsInput(value: unknown): RecommendationsInput | null {
  if (!isRecord(value) || Object.keys(value).length !== 1) {
    return null;
  }
  const days = parseDays(value.days);
  return days === null ? null : { days };
}

/** `recommendations {...}`: the days to count from, and nothing else. */
export function recommendationsLine(input: RecommendationsInput): string {
  return `recommendations ${JSON.stringify({ days: input.days })}`;
}

function isText(value: unknown): value is string {
  return typeof value === 'string' && value.trim() !== '' && value.length <= maxText;
}

function isCategory(value: unknown): value is Category {
  return categories.some((category) => category === value);
}

function parseRecommendation(value: unknown): Recommendation {
  if (!isRecord(value)) {
    throw new Error('the agent reply has a recommendation that is not an object');
  }
  const { category, activity, title, why } = value;
  const saving = value.minutes_per_week;
  if (
    !isCategory(category) ||
    !isText(activity) ||
    !isText(title) ||
    !isText(why) ||
    !isRecord(saving) ||
    !isCount(saving.low) ||
    !isCount(saving.high) ||
    saving.low > saving.high
  ) {
    throw new Error('the agent reply has a recommendation that is not in the form agreed');
  }
  // An agent that still sends a caption is read as before: the page does not draw it.
  return { category, activity, title, low: saving.low, high: saving.high, why };
}

/** Turns a `recommendations` reply into a result. */
export function parseRecommendationsReply(line: string): RecommendationsResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return error === readingHistoryError
      ? { ok: false, error, reading: true }
      : { ok: false, error };
  }
  const { state } = reply;
  const list: unknown = reply.recommendations;
  if (
    (state !== 'done' && state !== 'working') ||
    !Array.isArray(list) ||
    list.length > maxRecommendations
  ) {
    throw new Error('the agent reply has no recommendations');
  }
  const recommendations = (list as unknown[]).map(parseRecommendation);
  return { ok: true, state, recommendations };
}
