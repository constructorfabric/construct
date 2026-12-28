import { VAULT_CHANNEL, VAULT_CHANGED } from './vault-protocol';
import type { VaultStatus } from './vault-protocol';
import { contextBridge, ipcRenderer } from 'electron';
import type { IpcRendererEvent } from 'electron';
import {
  SETTINGS_CLAUDE_CODE_CHANNEL,
  SETTINGS_ANSWER_CHANNEL,
  SETTINGS_COLLECTION_CHANNEL,
  TRAY_LISTENING_CHANNEL,
  TRAY_SHOW_CHANNEL,
  SETTINGS_COLLECTION_CHANGED_CHANNEL,
  SETTINGS_FLOW_MODEL_CHANNEL,
  SETTINGS_SPEND_CAP_CHANNEL,
  SETTINGS_READS_CHANNEL,
  SETTINGS_GET_CHANNEL,
  SETTINGS_HARNESS_CHANNEL,
  SETTINGS_REMOVE_KEY_CHANNEL,
  SETTINGS_SAVE_CHANNEL,
  SETTINGS_TEST_CHANNEL,
  SETTINGS_TEST_PROGRESS_CHANNEL,
} from './agent-settings';
import {
  MEMORY_CHECK_CANCEL_CHANNEL,
  MEMORY_CHECK_CHANNEL,
  MEMORY_CHECK_PROGRESS_CHANNEL,
} from './memory-check-protocol';
import type { MemoryCheckProgress, MemoryCheckResult } from './memory-check-protocol';
import type { ModelTestResult, SettingsResult, TestProgress, TrayTarget } from './agent-settings';
import {
  BROWSER_CHAT_GET_CHANNEL,
  BROWSER_CHAT_NPX_CHANNEL,
  BROWSER_CHAT_SET_CHANNEL,
} from './browser-chat-protocol';
import type { ClaudeCodeCheck } from './claude-code-protocol';
import {
  DASHBOARD_DOCUMENT_CHANNEL,
  DASHBOARD_NUMBERS_CHANNEL,
  DASHBOARD_FORGET_ACTIVITY_CHANNEL,
  DASHBOARD_PROJECT_CHANNEL,
  DASHBOARD_SESSIONS_CHANNEL,
  DASHBOARD_SUMMARY_CHANNEL,
} from './dashboard-protocol';
import type {
  DashboardResult,
  DocumentResult,
  ForgetActivityResult,
  SessionsResult,
  SummaryResult,
} from './dashboard-protocol';
import { RECOMMENDATIONS_CHANNEL } from './recommendations-protocol';
import type { RecommendationsResult } from './recommendations-protocol';
import {
  SUGGESTIONS_CAN_CONTINUE_CHANNEL,
  SUGGESTIONS_CHOOSE_CHANNEL,
  SUGGESTIONS_CLOSE_CHANNEL,
  SUGGESTIONS_CONTINUE_CHANNEL,
  SUGGESTIONS_DISMISS_CHANNEL,
  SUGGESTIONS_INSTRUCT_CHANNEL,
  SUGGESTIONS_LIST_CHANNEL,
  SUGGESTIONS_PREVIEW_CHANNEL,
  SUGGESTIONS_PROGRESS_CHANNEL,
  SUGGESTIONS_REPLY_CHANNEL,
  SUGGESTIONS_TIME_CARD_CHANNEL,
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
import {
  SETUP_CANCEL_CHANNEL,
  SETUP_START_CHANNEL,
  SETUP_STATUS_CHANNEL,
} from './dashboard-setup-protocol';
import type { SetupResult } from './dashboard-setup-protocol';
import { FIRST_READ_COST_CHANNEL } from './first-read-cost-protocol';
import type { FirstReadCostResult } from './first-read-cost-protocol';
import {
  MEMORY_CLIENT_CONNECT_CHANNEL,
  MEMORY_CLIENT_DISCONNECT_CHANNEL,
  MEMORY_CLIENT_GET_CHANNEL,
} from './memory-client-protocol';
import type { MemoryClientResult } from './memory-client-protocol';
import { COPY_TEXT_CHANNEL, OPEN_LINK_CHANNEL, OPEN_PANE_CHANNEL } from './external';
import {
  GLASSHOUSE_CLOSE_TAB_CHANNEL,
  GLASSHOUSE_GO_CHANNEL,
  GLASSHOUSE_HIDE_CHANNEL,
  GLASSHOUSE_SELECT_TAB_CHANNEL,
  GLASSHOUSE_SHOW_CHANNEL,
  GLASSHOUSE_STATE_CHANNEL,
  GLASSHOUSE_STEP_CHANNEL,
} from './glasshouse';
import type { Bounds, GlasshouseState, GoResult } from './glasshouse';
import {
  LINK_PANEL_CLOSE_CHANNEL,
  LINK_PANEL_GET_CHANNEL,
  LINK_PANEL_HIDE_CHANNEL,
  LINK_PANEL_OPEN_CHANNEL,
  LINK_PANEL_SHOW_CHANNEL,
  LINK_PANEL_STATE_CHANNEL,
  LINK_PANEL_STEP_CHANNEL,
} from './link-panel';
import type { LinkPanelState } from './link-panel';
import {
  WEB_BROWSER_BOOKMARK_CHANNEL,
  WEB_BROWSER_CLOSE_TAB_CHANNEL,
  WEB_BROWSER_GET_CHANNEL,
  WEB_BROWSER_GO_CHANNEL,
  WEB_BROWSER_HIDE_CHANNEL,
  WEB_BROWSER_LISTENING_CHANNEL,
  WEB_BROWSER_NEW_TAB_CHANNEL,
  WEB_BROWSER_OPEN_CHANNEL,
  WEB_BROWSER_SELECT_TAB_CHANNEL,
  WEB_BROWSER_SHOW_CHANNEL,
  WEB_BROWSER_OPENED_CHANNEL,
  WEB_BROWSER_STATE_CHANNEL,
  WEB_BROWSER_STEP_CHANNEL,
} from './web-browser';
import type { WebBrowserState } from './web-browser';
import {
  MEMORY_DELETE_CHANNEL,
  MEMORY_ERASE_CHANNEL,
  MEMORY_ERASING_CHANNEL,
  MEMORY_MATCH_CHANNEL,
  MEMORY_NODE_CHANNEL,
  MEMORY_PROFILE_CHANNEL,
  MEMORY_VERSION_CHANNEL,
} from './memory-protocol';
import type {
  EraseResult,
  ErasingResult,
  MatchResult,
  FactDeleteResult,
  NodeResult,
  ProfileResult,
  VersionResult,
} from './memory-protocol';
import {
  FEEDBACK_CLOSE_CHANNEL,
  FEEDBACK_CONTEXT_CHANNEL,
  FEEDBACK_DRAFT_CHANNEL,
  FEEDBACK_DRAFT_SAVE_CHANNEL,
  FEEDBACK_OPEN_CHANNEL,
  FEEDBACK_PAGE_CHANNEL,
  FEEDBACK_PICTURE_CHANNEL,
  FEEDBACK_SEND_CHANNEL,
  FEEDBACK_SIZE_CHANNEL,
} from './feedback-protocol';
import type {
  FeedbackContext,
  FeedbackDraft,
  FeedbackPicture,
  FeedbackResult,
} from './feedback-protocol';
import {
  UPDATE_CHANGED_CHANNEL,
  UPDATE_CHECK_CHANNEL,
  UPDATE_INSTALL_CHANNEL,
  UPDATE_STATE_CHANNEL,
} from './app-update-protocol';
import type { UpdateState } from './app-update-protocol';
import { NEEDS_MOVE_CHANNEL, STATUS_CHANNEL, USER_NAME_CHANNEL } from './agent-status';
import type { AgentStatus, ConstructAgentApi } from './agent-status';
import {
  PHONE_OPEN_CHANNEL,
  PHONE_CLOSE_CHANNEL,
  PHONE_LIST_CHANNEL,
  PHONE_STATUS_CHANNEL,
  PHONE_UNPAIR_CHANNEL,
} from './phone-protocol';
import type {
  PairingResult,
  PairingStatus,
  PhoneActionResult,
  PhonesResult,
} from './phone-protocol';
import {
  CHAT_DELETE_CHANNEL,
  CHAT_EVENT_CHANNEL,
  CHAT_GET_CHANNEL,
  CHAT_LIST_CHANNEL,
  CHAT_SEND_CHANNEL,
  CHAT_STOP_ALL_CHANNEL,
  CHAT_STOP_CHANNEL,
} from './chat-protocol';
import type { ChatEvent, DeleteResult, GetResult, ListResult, SendResult } from './chat-protocol';

const api: ConstructAgentApi = {
  memoryVault: (input) => ipcRenderer.invoke(VAULT_CHANNEL, input) as Promise<VaultStatus | null>,
  onVaultChanged: (notify) => {
    const handler = (_event: IpcRendererEvent, status: VaultStatus): void => notify(status);
    ipcRenderer.on(VAULT_CHANGED, handler);
    return () => {
      ipcRenderer.removeListener(VAULT_CHANGED, handler);
    };
  },
  openPhonePairing: () => ipcRenderer.invoke(PHONE_OPEN_CHANNEL) as Promise<PairingResult>,
  closePhonePairing: () => ipcRenderer.invoke(PHONE_CLOSE_CHANNEL) as Promise<PhoneActionResult>,
  getPhonePairingStatus: () => ipcRenderer.invoke(PHONE_STATUS_CHANNEL) as Promise<PairingStatus>,
  listPhones: (after: string | null) =>
    ipcRenderer.invoke(PHONE_LIST_CHANNEL, after) as Promise<PhonesResult>,
  unpairPhone: (id) => ipcRenderer.invoke(PHONE_UNPAIR_CHANNEL, id) as Promise<PhoneActionResult>,
  openFeedback: () => ipcRenderer.invoke(FEEDBACK_OPEN_CHANNEL) as Promise<void>,
  sendFeedback: (input) =>
    ipcRenderer.invoke(FEEDBACK_SEND_CHANNEL, input) as Promise<FeedbackResult>,
  getFeedbackPicture: () =>
    ipcRenderer.invoke(FEEDBACK_PICTURE_CHANNEL) as Promise<FeedbackPicture | null>,
  getFeedbackContext: () =>
    ipcRenderer.invoke(FEEDBACK_CONTEXT_CHANNEL) as Promise<FeedbackContext | null>,
  getFeedbackDraft: () =>
    ipcRenderer.invoke(FEEDBACK_DRAFT_CHANNEL) as Promise<FeedbackDraft | null>,
  saveFeedbackDraft: (draft) =>
    ipcRenderer.invoke(FEEDBACK_DRAFT_SAVE_CHANNEL, draft) as Promise<void>,
  sizeFeedback: (layout) => ipcRenderer.invoke(FEEDBACK_SIZE_CHANNEL, layout) as Promise<void>,
  closeFeedback: () => ipcRenderer.invoke(FEEDBACK_CLOSE_CHANNEL) as Promise<void>,
  setFeedbackPage: (page) => ipcRenderer.invoke(FEEDBACK_PAGE_CHANNEL, page) as Promise<void>,
  getUpdateState: () => ipcRenderer.invoke(UPDATE_STATE_CHANNEL) as Promise<UpdateState>,
  checkForUpdate: () => ipcRenderer.invoke(UPDATE_CHECK_CHANNEL) as Promise<void>,
  installUpdate: () => ipcRenderer.invoke(UPDATE_INSTALL_CHANNEL) as Promise<void>,
  onUpdateState: (listener) => {
    const handler = (_event: IpcRendererEvent, state: UpdateState): void => {
      listener(state);
    };
    ipcRenderer.on(UPDATE_CHANGED_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(UPDATE_CHANGED_CHANNEL, handler);
    };
  },
  getStatus: () => ipcRenderer.invoke(STATUS_CHANNEL) as Promise<AgentStatus>,
  getNeedsMove: () => ipcRenderer.invoke(NEEDS_MOVE_CHANNEL) as Promise<boolean>,
  getUserName: () => ipcRenderer.invoke(USER_NAME_CHANNEL) as Promise<string>,
  getSettings: () => ipcRenderer.invoke(SETTINGS_GET_CHANNEL) as Promise<SettingsResult>,
  saveModel: (input) => ipcRenderer.invoke(SETTINGS_SAVE_CHANNEL, input) as Promise<SettingsResult>,
  testModel: (input) =>
    ipcRenderer.invoke(SETTINGS_TEST_CHANNEL, input) as Promise<ModelTestResult>,
  onTestProgress: (listener) => {
    // Only the progress goes through, never Electron's own event object.
    const handler = (_event: IpcRendererEvent, progress: TestProgress): void => {
      listener(progress);
    };
    ipcRenderer.on(SETTINGS_TEST_PROGRESS_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(SETTINGS_TEST_PROGRESS_CHANNEL, handler);
    };
  },
  runMemoryCheck: () => ipcRenderer.invoke(MEMORY_CHECK_CHANNEL) as Promise<MemoryCheckResult>,
  cancelMemoryCheck: () => ipcRenderer.invoke(MEMORY_CHECK_CANCEL_CHANNEL) as Promise<void>,
  onMemoryCheckProgress: (listener) => {
    const handler = (_event: IpcRendererEvent, progress: MemoryCheckProgress): void => {
      listener(progress);
    };
    ipcRenderer.on(MEMORY_CHECK_PROGRESS_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(MEMORY_CHECK_PROGRESS_CHANNEL, handler);
    };
  },
  removeKey: () => ipcRenderer.invoke(SETTINGS_REMOVE_KEY_CHANNEL) as Promise<SettingsResult>,
  listConversations: () => ipcRenderer.invoke(CHAT_LIST_CHANNEL) as Promise<ListResult>,
  getConversation: (conversation) =>
    ipcRenderer.invoke(CHAT_GET_CHANNEL, conversation) as Promise<GetResult>,
  deleteConversation: (which) =>
    ipcRenderer.invoke(CHAT_DELETE_CHANNEL, which) as Promise<DeleteResult>,
  sendMessage: (input) => ipcRenderer.invoke(CHAT_SEND_CHANNEL, input) as Promise<SendResult>,
  stopAnswer: (call) => ipcRenderer.invoke(CHAT_STOP_CHANNEL, call) as Promise<void>,
  stopAllAnswers: () => ipcRenderer.invoke(CHAT_STOP_ALL_CHANNEL) as Promise<void>,
  getDashboardNumbers: (input) =>
    ipcRenderer.invoke(DASHBOARD_NUMBERS_CHANNEL, input) as Promise<DashboardResult>,
  getDashboardDocument: () =>
    ipcRenderer.invoke(DASHBOARD_DOCUMENT_CHANNEL) as Promise<DocumentResult>,
  changeDashboardProject: (change) =>
    ipcRenderer.invoke(DASHBOARD_PROJECT_CHANNEL, change) as Promise<DocumentResult>,
  forgetDashboardActivity: (activity) =>
    ipcRenderer.invoke(
      DASHBOARD_FORGET_ACTIVITY_CHANNEL,
      activity,
    ) as Promise<ForgetActivityResult>,
  getDashboardSessions: (input) =>
    ipcRenderer.invoke(DASHBOARD_SESSIONS_CHANNEL, input) as Promise<SessionsResult>,
  getDashboardSummary: (input) =>
    ipcRenderer.invoke(DASHBOARD_SUMMARY_CHANNEL, input) as Promise<SummaryResult>,
  getRecommendations: (input) =>
    ipcRenderer.invoke(RECOMMENDATIONS_CHANNEL, input) as Promise<RecommendationsResult>,
  getMemoryProfile: () => ipcRenderer.invoke(MEMORY_PROFILE_CHANNEL) as Promise<ProfileResult>,
  getMemoryNode: (factId: string) =>
    ipcRenderer.invoke(MEMORY_NODE_CHANNEL, factId) as Promise<NodeResult>,
  getMemoryVersion: () => ipcRenderer.invoke(MEMORY_VERSION_CHANNEL) as Promise<VersionResult>,
  deleteMemoryFact: (factId: string) =>
    ipcRenderer.invoke(MEMORY_DELETE_CHANNEL, factId) as Promise<FactDeleteResult>,
  eraseEverything: () => ipcRenderer.invoke(MEMORY_ERASE_CHANNEL) as Promise<EraseResult>,
  getErasing: () => ipcRenderer.invoke(MEMORY_ERASING_CHANNEL) as Promise<ErasingResult>,
  getSuggestions: () => ipcRenderer.invoke(SUGGESTIONS_LIST_CHANNEL) as Promise<SuggestionsResult>,
  makeTimeCard: () => ipcRenderer.invoke(SUGGESTIONS_TIME_CARD_CHANNEL) as Promise<TimeCardResult>,
  dismissSuggestion: (id) =>
    ipcRenderer.invoke(SUGGESTIONS_DISMISS_CHANNEL, id) as Promise<SuggestionDismissResult>,
  closeSuggestion: (id) =>
    ipcRenderer.invoke(SUGGESTIONS_CLOSE_CHANNEL, id) as Promise<SuggestionCloseResult>,
  replyToSuggestion: (id, reply) =>
    ipcRenderer.invoke(SUGGESTIONS_REPLY_CHANNEL, id, reply) as Promise<SuggestionReplyResult>,
  previewSuggestion: (id, option, instruction) =>
    ipcRenderer.invoke(
      SUGGESTIONS_PREVIEW_CHANNEL,
      id,
      option,
      instruction,
    ) as Promise<SuggestionPreviewResult>,
  chooseSuggestion: (id, option) =>
    ipcRenderer.invoke(SUGGESTIONS_CHOOSE_CHANNEL, id, option) as Promise<SuggestionChooseResult>,
  getSuggestionProgress: (id, after) =>
    ipcRenderer.invoke(
      SUGGESTIONS_PROGRESS_CHANNEL,
      id,
      after,
    ) as Promise<SuggestionProgressResult>,
  canContinueSuggestion: (id) =>
    ipcRenderer.invoke(SUGGESTIONS_CAN_CONTINUE_CHANNEL, id) as Promise<SuggestionContinueCheck>,
  continueSuggestion: (id) =>
    ipcRenderer.invoke(SUGGESTIONS_CONTINUE_CHANNEL, id) as Promise<SuggestionContinueResult>,
  instructSuggestion: (id, instruction) =>
    ipcRenderer.invoke(
      SUGGESTIONS_INSTRUCT_CHANNEL,
      id,
      instruction,
    ) as Promise<SuggestionInstructResult>,
  matchMemoryNames: (request) =>
    ipcRenderer.invoke(MEMORY_MATCH_CHANNEL, request) as Promise<MatchResult>,
  startDashboardSetup: () => ipcRenderer.invoke(SETUP_START_CHANNEL) as Promise<SetupResult>,
  getDashboardSetup: () => ipcRenderer.invoke(SETUP_STATUS_CHANNEL) as Promise<SetupResult>,
  cancelDashboardSetup: () => ipcRenderer.invoke(SETUP_CANCEL_CHANNEL) as Promise<SetupResult>,
  getFirstReadCost: () =>
    ipcRenderer.invoke(FIRST_READ_COST_CHANNEL) as Promise<FirstReadCostResult>,
  getMemoryClient: (target) =>
    ipcRenderer.invoke(MEMORY_CLIENT_GET_CHANNEL, target) as Promise<MemoryClientResult>,
  connectMemoryClient: (target) =>
    ipcRenderer.invoke(MEMORY_CLIENT_CONNECT_CHANNEL, target) as Promise<MemoryClientResult>,
  disconnectMemoryClient: (target) =>
    ipcRenderer.invoke(MEMORY_CLIENT_DISCONNECT_CHANNEL, target) as Promise<MemoryClientResult>,
  getBrowserChat: () => ipcRenderer.invoke(BROWSER_CHAT_GET_CHANNEL) as Promise<boolean>,
  setBrowserChat: (enabled) =>
    ipcRenderer.invoke(BROWSER_CHAT_SET_CHANNEL, enabled) as Promise<boolean>,
  hasNpx: () => ipcRenderer.invoke(BROWSER_CHAT_NPX_CHANNEL) as Promise<boolean>,
  openLink: (url) => ipcRenderer.invoke(OPEN_LINK_CHANNEL, url) as Promise<boolean>,
  openPane: (pane) => ipcRenderer.invoke(OPEN_PANE_CHANNEL, pane) as Promise<boolean>,
  copyText: (text) => ipcRenderer.invoke(COPY_TEXT_CHANNEL, text) as Promise<boolean>,
  showGlasshouse: (bounds: Bounds) =>
    ipcRenderer.invoke(GLASSHOUSE_SHOW_CHANNEL, bounds) as Promise<GlasshouseState>,
  hideGlasshouse: () => ipcRenderer.invoke(GLASSHOUSE_HIDE_CHANNEL) as Promise<void>,
  goGlasshouse: (address: string) =>
    ipcRenderer.invoke(GLASSHOUSE_GO_CHANNEL, address) as Promise<GoResult>,
  stepGlasshouse: (step) => ipcRenderer.invoke(GLASSHOUSE_STEP_CHANNEL, step) as Promise<void>,
  selectGlasshouseTab: (id) =>
    ipcRenderer.invoke(GLASSHOUSE_SELECT_TAB_CHANNEL, id) as Promise<void>,
  closeGlasshouseTab: (id) => ipcRenderer.invoke(GLASSHOUSE_CLOSE_TAB_CHANNEL, id) as Promise<void>,
  onGlasshouseState: (listener) => {
    // Only the state goes through, never Electron's own event object.
    const handler = (_event: IpcRendererEvent, state: GlasshouseState): void => {
      listener(state);
    };
    ipcRenderer.on(GLASSHOUSE_STATE_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(GLASSHOUSE_STATE_CHANNEL, handler);
    };
  },
  showBrowser: (bounds: Bounds) =>
    ipcRenderer.invoke(WEB_BROWSER_SHOW_CHANNEL, bounds) as Promise<WebBrowserState>,
  hideBrowser: () => ipcRenderer.invoke(WEB_BROWSER_HIDE_CHANNEL) as Promise<void>,
  goBrowser: (address: string) =>
    ipcRenderer.invoke(WEB_BROWSER_GO_CHANNEL, address) as Promise<GoResult>,
  toggleBookmark: (address: string) =>
    ipcRenderer.invoke(WEB_BROWSER_BOOKMARK_CHANNEL, address) as Promise<void>,
  openInBrowser: (address: string) =>
    ipcRenderer.invoke(WEB_BROWSER_OPEN_CHANNEL, address) as Promise<boolean>,
  stepBrowser: (step) => ipcRenderer.invoke(WEB_BROWSER_STEP_CHANNEL, step) as Promise<void>,
  newBrowserTab: () => ipcRenderer.invoke(WEB_BROWSER_NEW_TAB_CHANNEL) as Promise<void>,
  selectBrowserTab: (id) => ipcRenderer.invoke(WEB_BROWSER_SELECT_TAB_CHANNEL, id) as Promise<void>,
  closeBrowserTab: (id) => ipcRenderer.invoke(WEB_BROWSER_CLOSE_TAB_CHANNEL, id) as Promise<void>,
  getBrowser: () => ipcRenderer.invoke(WEB_BROWSER_GET_CHANNEL) as Promise<WebBrowserState>,
  onBrowserState: (listener) => {
    // Only the state goes through, never Electron's own event object.
    const handler = (_event: IpcRendererEvent, state: WebBrowserState): void => {
      listener(state);
    };
    ipcRenderer.on(WEB_BROWSER_STATE_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(WEB_BROWSER_STATE_CHANNEL, handler);
    };
  },
  onBrowserOpened: (listener) => {
    const handler = (): void => {
      listener();
    };
    ipcRenderer.on(WEB_BROWSER_OPENED_CHANNEL, handler);
    // Only now can the main process hand off URLs received before unlock.
    ipcRenderer.send(WEB_BROWSER_LISTENING_CHANNEL);
    return () => {
      ipcRenderer.removeListener(WEB_BROWSER_OPENED_CHANNEL, handler);
    };
  },
  openInPanel: (url) => ipcRenderer.invoke(LINK_PANEL_OPEN_CHANNEL, url) as Promise<boolean>,
  showLinkPanel: (bounds: Bounds) =>
    ipcRenderer.invoke(LINK_PANEL_SHOW_CHANNEL, bounds) as Promise<LinkPanelState>,
  hideLinkPanel: () => ipcRenderer.invoke(LINK_PANEL_HIDE_CHANNEL) as Promise<void>,
  stepLinkPanel: (step) => ipcRenderer.invoke(LINK_PANEL_STEP_CHANNEL, step) as Promise<void>,
  closeLinkPanel: () => ipcRenderer.invoke(LINK_PANEL_CLOSE_CHANNEL) as Promise<void>,
  getLinkPanel: () => ipcRenderer.invoke(LINK_PANEL_GET_CHANNEL) as Promise<LinkPanelState>,
  onLinkPanelState: (listener) => {
    // Only the state goes through, never Electron's own event object.
    const handler = (_event: IpcRendererEvent, state: LinkPanelState): void => {
      listener(state);
    };
    ipcRenderer.on(LINK_PANEL_STATE_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(LINK_PANEL_STATE_CHANNEL, handler);
    };
  },
  onChatEvent: (listener) => {
    // Only the event goes through, never Electron's own event object.
    const handler = (_event: IpcRendererEvent, chatEvent: ChatEvent): void => {
      listener(chatEvent);
    };
    ipcRenderer.on(CHAT_EVENT_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(CHAT_EVENT_CHANNEL, handler);
    };
  },
  saveHarness: (harness) =>
    ipcRenderer.invoke(SETTINGS_HARNESS_CHANNEL, harness) as Promise<SettingsResult>,
  saveFlowModel: (input) =>
    ipcRenderer.invoke(SETTINGS_FLOW_MODEL_CHANNEL, input) as Promise<SettingsResult>,
  saveSpendCap: (dollars) =>
    ipcRenderer.invoke(SETTINGS_SPEND_CAP_CHANNEL, dollars) as Promise<SettingsResult>,
  checkClaudeCode: () =>
    ipcRenderer.invoke(SETTINGS_CLAUDE_CODE_CHANNEL) as Promise<ClaudeCodeCheck>,
  saveCollection: (input) =>
    ipcRenderer.invoke(SETTINGS_COLLECTION_CHANNEL, input) as Promise<SettingsResult>,
  saveReads: (input) =>
    ipcRenderer.invoke(SETTINGS_READS_CHANNEL, input) as Promise<SettingsResult>,
  answerCollection: (answer) =>
    ipcRenderer.invoke(SETTINGS_ANSWER_CHANNEL, answer) as Promise<SettingsResult>,
  onCollectionChanged: (listener) => {
    const handler = (): void => {
      listener();
    };
    ipcRenderer.on(SETTINGS_COLLECTION_CHANGED_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(SETTINGS_COLLECTION_CHANGED_CHANNEL, handler);
    };
  },
  trayListening: () => ipcRenderer.invoke(TRAY_LISTENING_CHANNEL) as Promise<TrayTarget | null>,
  onTrayShow: (listener) => {
    const handler = (_event: unknown, target: TrayTarget): void => {
      listener(target);
    };
    ipcRenderer.on(TRAY_SHOW_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(TRAY_SHOW_CHANNEL, handler);
    };
  },
};

contextBridge.exposeInMainWorld('constructAgent', api);
