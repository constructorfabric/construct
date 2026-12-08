import { callAgent, failureText, settingsLimits } from './agent-socket';
import type { Where } from './agent-socket';
import { continueLink } from './claude-desktop';
import {
  chooseLine,
  closeLine,
  dismissLine,
  instructLine,
  maxWordsText,
  replyLine,
  ADD_ITEM_OPTION,
  INSTRUCT_OPTION,
  isOptionId,
  isSuggestionId,
  parseInstructReply,
  parseTimeCardReply,
  parsePreviewReply,
  parseProgressReply,
  parseSessionReply,
  previewLine,
  progressLine,
  parseDismissReply,
  parseSuggestionsReply,
  sessionLine,
  suggestionsListLine,
  timeCardLine,
} from './suggestions-protocol';
import type {
  SuggestionChooseResult,
  SuggestionCloseResult,
  SuggestionContinueCheck,
  SuggestionContinueResult,
  SuggestionDismissResult,
  SuggestionInstructResult,
  SuggestionPreviewResult,
  SuggestionProgressResult,
  SuggestionReplyResult,
  SuggestionsResult,
  TimeCardResult,
} from './suggestions-protocol';

export interface SuggestionsHandlers {
  readonly list: () => Promise<SuggestionsResult>;
  /** The id comes from the window, so it is checked here before it is put in a command. */
  readonly dismiss: (id: unknown) => Promise<SuggestionDismissResult>;
  readonly close: (id: unknown) => Promise<SuggestionCloseResult>;
  /** Answers when the run the reply started has ended, which takes as long as the work does. */
  readonly reply: (id: unknown, reply: unknown) => Promise<SuggestionReplyResult>;
  /**
   * Answers when the run the option started has ended; Add as my item answers when the host has
   * kept the commitment, about 30 seconds at most when the host is well and about a minute and a
   * half when its first call fails.
   */
  readonly choose: (id: unknown, option: unknown) => Promise<SuggestionChooseResult>;
  /** Answers when the run of the typed words has ended, which takes as long as the work does. */
  readonly instruct: (id: unknown, instruction: unknown) => Promise<SuggestionInstructResult>;
  /** The skills and preferences the run of the option would use. Answers at once. */
  readonly preview: (
    id: unknown,
    option: unknown,
    instruction?: unknown,
  ) => Promise<SuggestionPreviewResult>;
  /**
   * What the run has done after the entry numbered `after`. Answers at once; an agent that does
   * not know the command answers with its error.
   */
  readonly progress: (id: unknown, after: unknown) => Promise<SuggestionProgressResult>;
  /** Whether the run can be continued in the Claude desktop app now. Answers at once. */
  readonly canContinue: (id: unknown) => Promise<SuggestionContinueCheck>;
  /** Opens the run in the Claude desktop app, by a link made here from what the agent says of it. */
  readonly continueIn: (id: unknown) => Promise<SuggestionContinueResult>;
  /** Makes Log my time when there is time to log; answers at once and runs nothing. */
  readonly timeCard: () => Promise<TimeCardResult>;
}

/** What the handlers need of the person's computer to continue a run in the Claude desktop app. */
export interface DesktopHost {
  /** Whether the Claude desktop app is installed. */
  readonly installed: () => boolean;
  /** Opens a `claude://` link, which the desktop app takes. */
  readonly open: (link: string) => Promise<void>;
}

/** The suggestions: up to 500 of them, each a few hundred characters, so a list is under 1 MiB. */
const limits = { ...settingsLimits, maxReplyChars: 2 * 1024 * 1024 };

/** A reply goes to a run that works unattended; the agent answers when it has ended. */
const replyLimits = { ...limits, deadlineMs: 2 * 60 * 60 * 1000 };

/**
 * Add as my item waits for the host, which plans the commitment with the person's model: a call of
 * the agent to the host takes up to 27 seconds, the agent makes a second one when the first fails,
 * waits for the call in progress before them, and reads the profile before and after. The deadline
 * is past all of that, so the app never gives up before the host does.
 */
export const addItemLimits = { ...limits, deadlineMs: 2 * 60 * 1000 };

export function createSuggestionsHandlers(where: Where, desktop: DesktopHost): SuggestionsHandlers {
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
  /** How the run of the suggestion goes on in the desktop app: the link, or why there is none. */
  const continueWay = async (
    id: unknown,
  ): Promise<
    | { ok: true; link: string | null; mode: 'resume' | 'new'; reason: string }
    | { ok: false; error: string }
  > => {
    if (!isSuggestionId(id)) {
      return { ok: false, error: 'not a suggestion id' };
    }
    if (!desktop.installed()) {
      return {
        ok: true,
        link: null,
        mode: 'resume',
        reason: 'The Claude desktop app is not installed',
      };
    }
    const info = await call(sessionLine(id), parseSessionReply);
    if (!info.ok) {
      return info;
    }
    const way = continueLink(info);
    return way === null
      ? { ok: true, link: null, mode: 'resume', reason: 'The run has no session to continue' }
      : { ok: true, link: way.link, mode: way.mode, reason: '' };
  };
  return {
    list: () => call(suggestionsListLine, parseSuggestionsReply) as Promise<SuggestionsResult>,
    timeCard: () => call(timeCardLine, parseTimeCardReply) as Promise<TimeCardResult>,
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
      if (typeof reply !== 'string' || reply.trim() === '' || reply.length > maxWordsText) {
        return Promise.resolve({
          ok: false,
          error: `a reply is needed, of up to ${maxWordsText} characters`,
        });
      }
      return call(
        replyLine(id, reply),
        parseDismissReply,
        replyLimits,
      ) as Promise<SuggestionReplyResult>;
    },
    instruct: (id, instruction) => {
      if (!isSuggestionId(id)) {
        return Promise.resolve({ ok: false, error: 'not a suggestion id' });
      }
      if (
        typeof instruction !== 'string' ||
        instruction.trim() === '' ||
        instruction.length > maxWordsText
      ) {
        return Promise.resolve({
          ok: false,
          error: `an instruction is needed, of up to ${maxWordsText} characters`,
        });
      }
      return call(
        instructLine(id, instruction),
        parseInstructReply,
        replyLimits,
      ) as Promise<SuggestionInstructResult>;
    },
    preview: (id, option, instruction) => {
      const refused = Promise.resolve<SuggestionPreviewResult>({
        ok: false,
        error: 'not a suggestion option',
      });
      if (!isSuggestionId(id) || !isOptionId(option) || option === ADD_ITEM_OPTION) {
        return refused;
      }
      if (instruction === undefined) {
        return call(previewLine(id, option), parsePreviewReply) as Promise<SuggestionPreviewResult>;
      }
      // The words typed so far go with the option instruct and with no other.
      return option === INSTRUCT_OPTION &&
        typeof instruction === 'string' &&
        instruction.length <= maxWordsText
        ? (call(
            previewLine(id, option, instruction),
            parsePreviewReply,
          ) as Promise<SuggestionPreviewResult>)
        : refused;
    },
    progress: (id, after) =>
      isSuggestionId(id) && typeof after === 'number' && Number.isSafeInteger(after) && after >= 0
        ? (call(progressLine(id, after), parseProgressReply) as Promise<SuggestionProgressResult>)
        : Promise.resolve({ ok: false, error: 'not a suggestion id' }),
    canContinue: async (id) => {
      const way = await continueWay(id);
      return way.ok
        ? { ok: true, available: way.link !== null, reason: way.reason, mode: way.mode }
        : way;
    },
    continueIn: async (id) => {
      const way = await continueWay(id);
      if (!way.ok) {
        return way;
      }
      if (way.link === null) {
        return { ok: false, error: way.reason };
      }
      try {
        await desktop.open(way.link);
        return { ok: true };
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
    choose: (id, option) => {
      if (!isSuggestionId(id) || !isOptionId(option)) {
        return Promise.resolve({ ok: false, error: 'not a suggestion option' });
      }
      return call(
        chooseLine(id, option),
        parseDismissReply,
        option === ADD_ITEM_OPTION ? addItemLimits : replyLimits,
      ) as Promise<SuggestionChooseResult>;
    },
  };
}
