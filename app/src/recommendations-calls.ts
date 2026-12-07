import { callAgent, failureText } from './agent-socket';
import type { CallLimits, Where } from './agent-socket';
import {
  parseRecommendationsInput,
  parseRecommendationsReply,
  recommendationsLine,
} from './recommendations-protocol';
import type { RecommendationsResult } from './recommendations-protocol';

/**
 * `recommendations` counts the last 30 days like `dashboard-numbers` and answers at once, with
 * `working` while the person's model is asked; at most three cards are a few kilobytes.
 */
export const recommendationsLimits: CallLimits = { deadlineMs: 10_000, maxReplyChars: 64 * 1024 };

const invalidInput = 'the window sent a recommendations request in a form the app does not accept';

export interface RecommendationsHandlers {
  readonly get: (value: unknown) => Promise<RecommendationsResult>;
}

/** What the recommendations channel does. The window's input is checked here: the window is not trusted. */
export function createRecommendationsHandlers(where: Where): RecommendationsHandlers {
  return {
    get: async (value) => {
      const input = parseRecommendationsInput(value);
      if (input === null) {
        return { ok: false, error: invalidInput };
      }
      try {
        return parseRecommendationsReply(
          await callAgent(
            where.env,
            where.platform,
            recommendationsLine(input),
            recommendationsLimits,
          ),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
  };
}
