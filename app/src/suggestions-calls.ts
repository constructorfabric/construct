import { callAgent, failureText, settingsLimits } from './agent-socket';
import type { Where } from './agent-socket';
import {
  chooseLine,
  closeLine,
  dismissLine,
  maxReplyText,
  replyLine,
  ADD_ITEM_OPTION,
  isOptionId,
  isSuggestionId,
  parsePreviewReply,
  previewLine,
  parseDismissReply,
  parseSuggestionsReply,
  suggestionsListLine,
} from './suggestions-protocol';
import type {
  SuggestionChooseResult,
  SuggestionCloseResult,
  SuggestionDismissResult,
  SuggestionPreviewResult,
  SuggestionReplyResult,
  SuggestionsResult,
} from './suggestions-protocol';

export interface SuggestionsHandlers {
  readonly list: () => Promise<SuggestionsResult>;
  /** The id comes from the window, so it is checked here before it is put in a command. */
  readonly dismiss: (id: unknown) => Promise<SuggestionDismissResult>;
  readonly close: (id: unknown) => Promise<SuggestionCloseResult>;
  /** Answers when the run the reply started has ended, which takes as long as the work does. */
  readonly reply: (id: unknown, reply: unknown) => Promise<SuggestionReplyResult>;
  /** Answers when the run the option started has ended; Add as my item answers at once. */
  readonly choose: (id: unknown, option: unknown) => Promise<SuggestionChooseResult>;
  /** The skills and preferences the run of the option would use. Answers at once. */
  readonly preview: (id: unknown, option: unknown) => Promise<SuggestionPreviewResult>;
}

/** The suggestions: up to 500 of them, each a few hundred characters, so a list is under 1 MiB. */
const limits = { ...settingsLimits, maxReplyChars: 2 * 1024 * 1024 };

/** A reply goes to a run that works unattended; the agent answers when it has ended. */
const replyLimits = { ...limits, deadlineMs: 2 * 60 * 60 * 1000 };

export function createSuggestionsHandlers(where: Where): SuggestionsHandlers {
  const call = async <T extends { ok: boolean }>(
    line: string,
    parse: (reply: string) => T,
    use = limits,
  ): Promise<T | { ok: false; error: string }> => {
    try {
      return parse(await callAgent(where.env, where.platform, line, use));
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
    close: (id) =>
      isSuggestionId(id)
        ? (call(closeLine(id), parseDismissReply) as Promise<SuggestionCloseResult>)
        : Promise.resolve({ ok: false, error: 'not a suggestion id' }),
    reply: (id, reply) => {
      if (!isSuggestionId(id)) {
        return Promise.resolve({ ok: false, error: 'not a suggestion id' });
      }
      if (typeof reply !== 'string' || reply.trim() === '' || reply.length > maxReplyText) {
        return Promise.resolve({
          ok: false,
          error: `a reply is needed, of up to ${maxReplyText} characters`,
        });
      }
      return call(
        replyLine(id, reply),
        parseDismissReply,
        replyLimits,
      ) as Promise<SuggestionReplyResult>;
    },
    preview: (id, option) =>
      isSuggestionId(id) && isOptionId(option) && option !== ADD_ITEM_OPTION
        ? (call(previewLine(id, option), parsePreviewReply) as Promise<SuggestionPreviewResult>)
        : Promise.resolve({ ok: false, error: 'not a suggestion option' }),
    choose: (id, option) => {
      if (!isSuggestionId(id) || !isOptionId(option)) {
        return Promise.resolve({ ok: false, error: 'not a suggestion option' });
      }
      return call(
        chooseLine(id, option),
        parseDismissReply,
        option === ADD_ITEM_OPTION ? limits : replyLimits,
      ) as Promise<SuggestionChooseResult>;
    },
  };
}
