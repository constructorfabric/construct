import type { LoadedSettings, SettingsResult } from '../src/agent-settings';

/**
 * The settings of an agent with collection `enabled` or not, the first-start question `answered`
 * or not, a model saved and Claude Code and Codex on.
 */
export function settingsResult(enabled: boolean, answered = true): LoadedSettings {
  return {
    ok: true,
    harness: 'model',
    flowModels: [],
    spendCapUsdPerHour: 0,
    model: { baseUrl: 'https://x/v1', model: 'm', apiKeySet: true, keyHeader: '' },
    collection: {
      enabled,
      claudeCode: true,
      codex: true,
      chatgpt: false,
      claudeApp: false,
      screen: false,
    },
    supportsScreen: true,
    reads: { apps: [], hosts: [] },
    notice: null,
    resumeRefused: null,
    answered,
    sources: ['claude_code', 'codex'],
  };
}

/** A call the agent did not answer. */
export const refusedSettings: SettingsResult = { ok: false, error: 'the agent is not running' };
