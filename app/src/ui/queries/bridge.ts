import type { ConstructAgentApi } from '../../agent-status';

/** The preload surface is private to this adapter. A new invoke must be classified.
 * Vault status and vault commands share one channel. Events return disposers. */
export const unavailable = { ok: false, error: 'unreachable' } as const;
export const readMethods = [
  'memoryVault',
  'getNeedsMove',
  'getUserName',
  'getStatus',
  'getSettings',
  'checkClaudeCode',
  'getBrowserChat',
  'hasNpx',
  'getMemoryProfile',
  'getMemoryVersion',
  'getMemoryNode',
  'matchMemoryNames',
  'getErasing',
  'getMemoryClient',
  'getDashboardDocument',
  'getDashboardNumbers',
  'getDashboardSummary',
  'getDashboardSessions',
  'getDashboardSetup',
  'getSetupEstimate',
  'getRecommendations',
  'getSuggestions',
  'getSuggestionProgress',
  'previewSuggestion',
  'canContinueSuggestion',
  'listConversations',
  'getConversation',
  'getPhonePairingStatus',
  'listPhones',
  'getFeedbackDraft',
  'getFeedbackContext',
  'getFeedbackPicture',
  'getUpdateState',
  'getBrowser',
  'getLinkPanel',
] as const satisfies readonly (keyof ConstructAgentApi)[];
type Reads = Pick<ConstructAgentApi, (typeof readMethods)[number]>;
type Events = Pick<ConstructAgentApi, Extract<keyof ConstructAgentApi, `on${string}`>>;
type Commands = Omit<ConstructAgentApi, keyof Reads | keyof Events> &
  Pick<ConstructAgentApi, 'memoryVault'>;

export function reads(api = window.constructAgent): Reads {
  return api;
}
export function events(api = window.constructAgent): Events {
  return api;
}
export function actions(api = window.constructAgent): Commands {
  return api;
}
