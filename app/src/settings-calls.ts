import {
  answerSetLine,
  collectionSetLine,
  flowModelSetLine,
  harnessSetLine,
  parseFlowModelInput,
  parseHarness,
  parseSpendCapInput,
  parseCollectionAnswer,
  parseCollectionInput,
  parseModelInput,
  parseReadsInput,
  readsSetLine,
  parseSettingsReply,
  parseTestLine,
  removeKeyLine,
  settingsGetLine,
  settingsSetLine,
  settingsTestLine,
  spendCapSetLine,
} from './agent-settings';
import { memoryCheckLine, parseMemoryCheckLine } from './memory-check-protocol';
import type {
  MemoryCheckProgress,
  MemoryCheckResult,
  MemoryCheckRow,
} from './memory-check-protocol';
import { ended, memoryRowsAfter } from './memory-check-protocol';
import { claudeCodeCheckLine, parseClaudeCodeReply } from './claude-code-protocol';
import type { ClaudeCodeCheck } from './claude-code-protocol';
import type {
  LoadedSettings,
  ModelInput,
  ModelTestResult,
  SettingsResult,
  TestProgress,
} from './agent-settings';
import {
  agentSocketPath,
  callAgent,
  failureText,
  settingsLimits,
  settingsReadLimits,
  streamAgent,
} from './agent-socket';
import type { CallLimits, StreamLimits, Where } from './agent-socket';

/** The agent gives `claude` 8 s for its version and 8 s for its sign-in; the app waits a little longer. */
const claudeCodeLimits: CallLimits = { ...settingsLimits, deadlineMs: 20_000 };
const keyForAnotherAddress =
  'the saved key belongs to the saved address: type the key again to use another address';
const testAlreadyRunning = 'a Test is already running';
const invalidInput = 'the window sent settings in a form the app does not accept';

async function settingsCall(where: Where, line: string): Promise<SettingsResult> {
  try {
    return parseSettingsReply(await callAgent(where.env, where.platform, line, settingsReadLimits));
  } catch (error) {
    return { ok: false, error: failureText(error) };
  }
}

/**
 * The agent gives each check of a Test 15 s, and the checks run one after the other; the app
 * waits a little longer for the next line, so the agent's own answer wins.
 */
export const testStreamLimits: StreamLimits = {
  idleMs: 20_000,
  maxLineChars: 4096,
  maxTotalChars: 64 * 1024,
};

/**
 * One Test: each line the agent sends goes to `onProgress` while it is a check line, and the last
 * line is the result. A failed result carries no checks.
 */
function testCall(
  where: Where,
  line: string,
  onProgress: (progress: TestProgress) => void,
): Promise<ModelTestResult> {
  return new Promise((resolve) => {
    let path: string;
    try {
      path = agentSocketPath(where.env, where.platform);
    } catch (error) {
      resolve({ result: 'failed', error: failureText(error), checks: [] });
      return;
    }
    let result: ModelTestResult | null = null;
    const stream = streamAgent(
      path,
      line,
      testStreamLimits,
      (reply) => {
        if (result !== null) {
          return;
        }
        try {
          const parsed = parseTestLine(reply);
          if (parsed.kind === 'progress') {
            onProgress(parsed.progress);
          } else {
            result = parsed.result;
          }
        } catch (error) {
          stream.close();
          resolve({ result: 'failed', error: failureText(error), checks: [] });
        }
      },
      (error) => {
        if (result !== null) {
          resolve(result);
        } else {
          resolve({
            result: 'failed',
            error:
              error === null ? 'the agent closed the socket without an answer' : failureText(error),
            checks: [],
          });
        }
      },
    );
  });
}

/**
 * A memory check runs many model calls, and the agent says nothing while one case runs, which can
 * take minutes (it waits up to 15 minutes for one). The app waits a little longer than that, so the
 * agent's own reason wins; the lines are short and few.
 */
export const memoryCheckStreamLimits: StreamLimits = {
  idleMs: 20 * 60_000,
  maxLineChars: 4096,
  maxTotalChars: 64 * 1024,
};

const memoryCheckAlreadyRunning = 'a memory check is already running';

/** One run: each line goes to `onProgress` while it is a progress line, the last is the result. */
function memoryCheckCall(
  where: Where,
  onProgress: (progress: MemoryCheckProgress) => void,
  started: (stop: () => void) => void,
): Promise<MemoryCheckResult> {
  return new Promise((resolve) => {
    let path: string;
    try {
      path = agentSocketPath(where.env, where.platform);
    } catch (error) {
      resolve({ result: 'failed', error: failureText(error), checks: [] });
      return;
    }
    let rows: readonly MemoryCheckRow[] = [];
    let result: MemoryCheckResult | null = null;
    const stream = streamAgent(
      path,
      memoryCheckLine,
      memoryCheckStreamLimits,
      (reply) => {
        if (result !== null) {
          return;
        }
        try {
          const parsed = parseMemoryCheckLine(reply, rows);
          if (parsed.kind === 'progress') {
            rows = memoryRowsAfter(rows, parsed.progress);
            onProgress(parsed.progress);
          } else {
            result = parsed.result;
          }
        } catch (error) {
          stream.close();
          resolve({ result: 'failed', error: failureText(error), checks: ended(rows) });
        }
      },
      (error) => {
        if (result !== null) {
          resolve(result);
        } else {
          resolve({
            result: 'failed',
            error:
              error === null ? 'the agent closed the socket without an answer' : failureText(error),
            checks: ended(rows),
          });
        }
      },
    );
    started(() => {
      stream.close();
      resolve({ result: 'cancelled', checks: ended(rows) });
    });
  });
}

/**
 * Whether `input` would send the saved key to an address other than the saved one: no key typed,
 * a key saved, and an address that differs. The window is not trusted, so a script in it must not
 * be able to walk the saved key to an address of its choice; a new address needs the key typed.
 */
async function sendsSavedKeyElsewhere(where: Where, input: ModelInput): Promise<boolean> {
  if ((input.apiKey ?? '') !== '' || input.baseUrl === '') {
    return false;
  }
  const saved = await settingsCall(where, settingsGetLine);
  // When the saved settings cannot be read the call is refused too: it cannot be shown safe.
  return !saved.ok || (saved.model.apiKeySet && saved.model.baseUrl !== input.baseUrl);
}

export interface SettingsHandlers {
  readonly get: () => Promise<SettingsResult>;
  readonly save: (value: unknown) => Promise<SettingsResult>;
  readonly test: (value: unknown) => Promise<ModelTestResult>;
  readonly removeKey: () => Promise<SettingsResult>;
  readonly saveCollection: (value: unknown) => Promise<SettingsResult>;
  readonly saveReads: (value: unknown) => Promise<SettingsResult>;
  readonly saveHarness: (value: unknown) => Promise<SettingsResult>;
  readonly saveFlowModel: (value: unknown) => Promise<SettingsResult>;
  readonly saveSpendCap: (value: unknown) => Promise<SettingsResult>;
  readonly checkClaudeCode: () => Promise<ClaudeCodeCheck>;
  readonly memoryCheck: () => Promise<MemoryCheckResult>;
  readonly cancelMemoryCheck: () => void;
  readonly answerCollection: (value: unknown) => Promise<SettingsResult>;
}

/**
 * What the six settings channels do. The window's input is checked here, since the window is
 * not trusted, and nothing in these handlers logs it: a handler that throws would put its
 * message in the console, so each one answers failures as values.
 */
export function createSettingsHandlers(
  where: Where,
  onTestProgress: (progress: TestProgress) => void = () => undefined,
  /** Hears the settings of each read, collection switch and first-start answer that worked. */
  onCollection: (settings: LoadedSettings) => void = () => undefined,
  onMemoryCheckProgress: (progress: MemoryCheckProgress) => void = () => undefined,
): SettingsHandlers {
  // Progress events carry no run id either, so only one memory check runs at a time.
  let stopMemoryCheck: (() => void) | null = null;
  // Progress events carry no run id, so only one Test runs at a time.
  let testing = false;
  const told = (settings: SettingsResult): SettingsResult => {
    if (settings.ok) {
      onCollection(settings);
    }
    return settings;
  };
  return {
    get: async () => told(await settingsCall(where, settingsGetLine)),
    save: async (value) => {
      const input = parseModelInput(value);
      if (input === null) {
        return { ok: false, error: invalidInput };
      }
      if (await sendsSavedKeyElsewhere(where, input)) {
        return { ok: false, error: keyForAnotherAddress };
      }
      return settingsCall(where, settingsSetLine(input));
    },
    test: async (value) => {
      const input = parseModelInput(value);
      if (input === null) {
        return { result: 'failed', error: invalidInput, checks: [] };
      }
      if (await sendsSavedKeyElsewhere(where, input)) {
        return { result: 'failed', error: keyForAnotherAddress, checks: [] };
      }
      if (testing) {
        return { result: 'failed', error: testAlreadyRunning, checks: [] };
      }
      testing = true;
      try {
        return await testCall(where, settingsTestLine(input), onTestProgress);
      } finally {
        testing = false;
      }
    },
    removeKey: () => settingsCall(where, removeKeyLine),
    memoryCheck: async () => {
      if (stopMemoryCheck !== null) {
        return { result: 'failed', error: memoryCheckAlreadyRunning, checks: [] };
      }
      try {
        return await memoryCheckCall(where, onMemoryCheckProgress, (stop) => {
          stopMemoryCheck = stop;
        });
      } finally {
        stopMemoryCheck = null;
      }
    },
    cancelMemoryCheck: () => {
      stopMemoryCheck?.();
    },
    saveHarness: async (value) => {
      const harness = parseHarness(value);
      if (harness === null) {
        return { ok: false, error: invalidInput };
      }
      return settingsCall(where, harnessSetLine(harness));
    },
    saveFlowModel: async (value) => {
      const input = parseFlowModelInput(value);
      if (input === null) {
        return { ok: false, error: invalidInput };
      }
      return settingsCall(where, flowModelSetLine(input));
    },
    saveSpendCap: async (value) => {
      const dollars = parseSpendCapInput(value);
      if (dollars === null) {
        return { ok: false, error: invalidInput };
      }
      return settingsCall(where, spendCapSetLine(dollars));
    },
    checkClaudeCode: async () => {
      try {
        return parseClaudeCodeReply(
          await callAgent(where.env, where.platform, claudeCodeCheckLine, claudeCodeLimits),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
    saveCollection: async (value) => {
      const input = parseCollectionInput(value);
      if (input === null) {
        return { ok: false, error: invalidInput };
      }
      return told(await settingsCall(where, collectionSetLine(input)));
    },
    saveReads: async (value) => {
      const input = parseReadsInput(value);
      if (input === null) {
        return { ok: false, error: invalidInput };
      }
      return settingsCall(where, readsSetLine(input));
    },
    answerCollection: async (value) => {
      const answer = parseCollectionAnswer(value);
      if (answer === null) {
        return { ok: false, error: invalidInput };
      }
      return told(await settingsCall(where, answerSetLine(answer)));
    },
  };
}
