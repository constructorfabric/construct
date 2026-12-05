import { callAgent, failureText, settingsLimits } from './agent-socket';
import type { Where } from './agent-socket';
import {
  dismissLine,
  isSuggestionId,
  parseDismissReply,
  parseSuggestionsReply,
  suggestionsListLine,
} from './suggestions-protocol';
import type { SuggestionDismissResult, SuggestionsResult } from './suggestions-protocol';

export interface SuggestionsHandlers {
  readonly list: () => Promise<SuggestionsResult>;
  /** The id comes from the window, so it is checked here before it is put in a command. */
  readonly dismiss: (id: unknown) => Promise<SuggestionDismissResult>;
}

/** The suggestions: up to 500 of them, each a few hundred characters, so a list is under 1 MiB. */
const limits = { ...settingsLimits, maxReplyChars: 2 * 1024 * 1024 };

export function createSuggestionsHandlers(where: Where): SuggestionsHandlers {
  const call = async <T extends { ok: boolean }>(
    line: string,
    parse: (reply: string) => T,
  ): Promise<T | { ok: false; error: string }> => {
    try {
      return parse(await callAgent(where.env, where.platform, line, limits));
    } catch (error) {
      return { ok: false, error: failureText(error) };
    }
  };
  return {
    list: () => call(suggestionsListLine, parseSuggestionsReply) as Promise<SuggestionsResult>,
    dismiss: (id) =>
      isSuggestionId(id)
        ? (call(dismissLine(id), parseDismissReply) as Promise<SuggestionDismissResult>)
        : Promise.resolve({ ok: false, error: 'not a suggestion id' }),
  };
}
