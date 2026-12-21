import { existsSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import {
  app,
  BrowserWindow,
  clipboard,
  dialog,
  ipcMain,
  Menu,
  powerMonitor,
  shell,
  systemPreferences,
} from 'electron';
import { t } from './translation';
import { Vault, callVault } from './vault';
import { VAULT_CHANNEL, VAULT_CHANGED } from './vault-protocol';
import started from 'electron-squirrel-startup';
import {
  agentBinaryPath,
  ensureAgentService,
  isInstalledDiskPath,
  registrationDecision,
} from './agent-service';
import {
  SETTINGS_CLAUDE_CODE_CHANNEL,
  SETTINGS_ANSWER_CHANNEL,
  SETTINGS_COLLECTION_CHANNEL,
  TRAY_LISTENING_CHANNEL,
  TRAY_SHOW_CHANNEL,
  SETTINGS_COLLECTION_CHANGED_CHANNEL,
  SETTINGS_FLOW_MODEL_CHANNEL,
  SETTINGS_READS_CHANNEL,
  SETTINGS_GET_CHANNEL,
  SETTINGS_HARNESS_CHANNEL,
  SETTINGS_REMOVE_KEY_CHANNEL,
  SETTINGS_SAVE_CHANNEL,
  SETTINGS_TEST_CHANNEL,
  SETTINGS_TEST_PROGRESS_CHANNEL,
} from './agent-settings';
import type { TrayTarget } from './agent-settings';
import { readAgentStatus } from './agent-socket';
import { TrayShow } from './tray-show';
import { trayWanted } from './collection-tray';
import { startCollectionTray } from './collection-tray-view';
import { appMenuTemplate } from './app-menu';
import { appWebPreferences, loadAppPage, lockNavigation } from './app-window';
import { createFeedbackHandler, feedbackAddress } from './feedback-calls';
import {
  FEEDBACK_CLOSE_CHANNEL,
  FEEDBACK_MARKUP_CHANNEL,
  FEEDBACK_MARKUP_END_CHANNEL,
  FEEDBACK_OPEN_CHANNEL,
  FEEDBACK_PICTURE_CHANNEL,
  FEEDBACK_SEND_CHANNEL,
} from './feedback-protocol';
import {
  endFeedbackMarkUp,
  feedbackPicture,
  markUpFeedbackPicture,
  openFeedbackWindow,
} from './feedback-window';
import { todayTracked } from './today-tracked';
import { readFullName, readUserName } from './user-name';
import { NEEDS_MOVE_CHANNEL, STATUS_CHANNEL, USER_NAME_CHANNEL } from './agent-status';
import {
  BROWSER_CHAT_GET_CHANNEL,
  BROWSER_CHAT_NPX_CHANNEL,
  BROWSER_CHAT_SET_CHANNEL,
} from './browser-chat-protocol';
import { startBrowserEndpoint, openBrowserChatPort } from './browser-chat';
import { endpointPath } from './browser-endpoint';
import { BROWSER_CHAT_FILE, FileBrowserChat } from './browser-chat-switch';
import { findNpx } from './npx-lookup';
import { applyChromiumFeatures } from './chromium-features';
import { createChatHandlers } from './chat-calls';
import type { ChatHandlers } from './chat-calls';
import {
  CHAT_DELETE_CHANNEL,
  CHAT_EVENT_CHANNEL,
  CHAT_GET_CHANNEL,
  CHAT_LIST_CHANNEL,
  CHAT_SEND_CHANNEL,
  CHAT_STOP_ALL_CHANNEL,
  CHAT_STOP_CHANNEL,
} from './chat-protocol';
import { createDashboardHandlers } from './dashboard-calls';
import { createRecommendationsHandlers } from './recommendations-calls';
import { RECOMMENDATIONS_CHANNEL } from './recommendations-protocol';
import {
  DASHBOARD_DOCUMENT_CHANNEL,
  DASHBOARD_NUMBERS_CHANNEL,
  DASHBOARD_FORGET_ACTIVITY_CHANNEL,
  DASHBOARD_PROJECT_CHANNEL,
  DASHBOARD_SESSIONS_CHANNEL,
  DASHBOARD_SUMMARY_CHANNEL,
} from './dashboard-protocol';
import { claudeDesktopInstalled } from './claude-desktop';
import { createSuggestionsHandlers } from './suggestions-calls';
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
import { createMemoryClientHandlers } from './memory-client-calls';
import {
  MEMORY_CLIENT_CONNECT_CHANNEL,
  MEMORY_CLIENT_DISCONNECT_CHANNEL,
  MEMORY_CLIENT_GET_CHANNEL,
} from './memory-client-protocol';
import { createDashboardSetupHandlers } from './dashboard-setup-calls';
import {
  SETUP_CANCEL_CHANNEL,
  SETUP_START_CHANNEL,
  SETUP_STATUS_CHANNEL,
} from './dashboard-setup-protocol';
import { createCopyHandler, createLinkHandler, createPaneHandler } from './external-calls';
import {
  COPY_TEXT_CHANNEL,
  OPEN_LINK_CHANNEL,
  OPEN_PANE_CHANNEL,
  systemPaneAddress,
} from './external';
import { createWebLinkHandoff, webAddressOfArguments } from './web-link-handoff';
import {
  CAPTURE_USER_DEFAULT,
  GLASSHOUSE_CLOSE_TAB_CHANNEL,
  GLASSHOUSE_GO_CHANNEL,
  GLASSHOUSE_HIDE_CHANNEL,
  GLASSHOUSE_SELECT_TAB_CHANNEL,
  GLASSHOUSE_SHOW_CHANNEL,
  GLASSHOUSE_STEP_CHANNEL,
  captureAllowedBy,
  demoBuild,
} from './glasshouse';
import { Glasshouse } from './glasshouse-view';
import {
  LINK_PANEL_CLOSE_CHANNEL,
  LINK_PANEL_GET_CHANNEL,
  LINK_PANEL_HIDE_CHANNEL,
  LINK_PANEL_OPEN_CHANNEL,
  LINK_PANEL_SHOW_CHANNEL,
  LINK_PANEL_STEP_CHANNEL,
} from './link-panel';
import { LinkPanel } from './link-panel-view';
import {
  WEB_BROWSER_BOOKMARK_CHANNEL,
  WEB_BROWSER_CLOSE_TAB_CHANNEL,
  WEB_BROWSER_GET_CHANNEL,
  WEB_BROWSER_GO_CHANNEL,
  WEB_BROWSER_HIDE_CHANNEL,
  WEB_BROWSER_NEW_TAB_CHANNEL,
  WEB_BROWSER_OPEN_CHANNEL,
  WEB_BROWSER_OPENED_CHANNEL,
  WEB_BROWSER_SELECT_TAB_CHANNEL,
  WEB_BROWSER_SHOW_CHANNEL,
  WEB_BROWSER_STEP_CHANNEL,
  browserStartAddress,
} from './web-browser';
import { WebBrowser } from './web-browser-view';
import { FileBookmarks } from './bookmarks';
import { createMemoryHandlers } from './memory-calls';
import {
  MEMORY_DELETE_CHANNEL,
  MEMORY_ERASE_CHANNEL,
  MEMORY_ERASING_CHANNEL,
  MEMORY_MATCH_CHANNEL,
  MEMORY_NODE_CHANNEL,
  MEMORY_PROFILE_CHANNEL,
  MEMORY_VERSION_CHANNEL,
} from './memory-protocol';
import { offerMoveToApplications } from './move-to-applications';
import { startNativePasskeys } from './native-passkeys';
import {
  MEMORY_CHECK_CANCEL_CHANNEL,
  MEMORY_CHECK_CHANNEL,
  MEMORY_CHECK_PROGRESS_CHANNEL,
} from './memory-check-protocol';
import { createSettingsHandlers } from './settings-calls';
import { createPhoneHandlers } from './phone-calls';
import {
  PHONE_OPEN_CHANNEL,
  PHONE_CLOSE_CHANNEL,
  PHONE_LIST_CHANNEL,
  PHONE_STATUS_CHANNEL,
  PHONE_UNPAIR_CHANNEL,
} from './phone-protocol';

let mainWindow: BrowserWindow | null = null;
let vault: Vault | null = null;
let memoryGeneration = 0;
const useVault =
  process.platform === 'darwin' &&
  (process.env.CONSTRUCT_TEST_RUN !== '1' || process.env.CONSTRUCT_TEST_VAULT === '1');
// Kept here: a tray that is garbage-collected leaves the menu bar.
let collectionTray: ReturnType<typeof startCollectionTray> | null = null;
let chatHandlers: ChatHandlers | null = null;
const phone = createPhoneHandlers({ env: process.env, platform: process.platform });
let phoneShutdown: Promise<void> | null = null;
let closing: Promise<void> | null = null;
let memoryMayBeOpen = false;
let rendererReplacing = false;
let quitting = false;
let quitReady = false;

function finishPhonePairing(): Promise<void> {
  phoneShutdown ??= phone.close().then((result) => {
    if (!result.ok) console.warn('Could not confirm that phone pairing closed.');
  });
  return phoneShutdown;
}

/** Keep the old renderer's cleanup ahead of any pairing from its replacement. */
function retirePhoneRenderer(): void {
  if (quitting || closing || (!phone.needsClose() && phoneShutdown === null)) return;
  const cleanup = finishPhonePairing();
  void cleanup.then(() => {
    if (!quitting && !closing && phoneShutdown === cleanup) phoneShutdown = null;
  });
}

function needsCleanup(): boolean {
  return closing !== null || vault !== null || phoneShutdown !== null || phone.needsClose();
}

// Closing and quitting can overlap. Hide the windows immediately and share the work,
// keeping Electron alive until both the pairing offer and the memory session are closed.
function closeInBackground(): void {
  if (closing) return;
  if (quitting) BrowserWindow.getAllWindows().forEach((window) => window.hide());
  else {
    mainWindow?.getChildWindows().forEach((child) => child.hide());
    mainWindow?.hide();
  }
  const pairing = phoneShutdown !== null || phone.needsClose() ? finishPhonePairing() : null;
  closing = Promise.all([vault?.run({ action: 'lock' }), pairing]).then(([result]) => {
    // A missing agent on first launch must still let the app quit. After opening
    // memory, a lost reply means we cannot confirm it is safe to exit.
    const failed = result && result.state !== 'locked' && (result.error || memoryMayBeOpen);
    if (!quitting || failed) mainWindow?.destroy();
    closing = null;
    phoneShutdown = null;
    if (failed) {
      quitting = false;
      showWindow();
      dialog.showErrorBox(t('Vault.Unavailable'), t('Vault.EjectFailed'));
    } else if (quitting) {
      quitReady = true;
      app.quit();
    }
  });
}

let needsMove = false;
// Whether the chat may use the Browser page (browser-chat.ts); the debugging port is opened, or not, at the start.
const browserChatSwitch = new FileBrowserChat(
  path.join(app.getPath('userData'), BROWSER_CHAT_FILE),
);
let browserChatPort = false;
// A second launch has nothing to open until the first one has finished starting.
let startupDone = false;
// The web addresses that the system hands to the app (see web-link-handoff.ts).
const webLinks = createWebLinkHandoff();

const moveDeclinedMarker = () => path.join(app.getPath('userData'), 'move-declined');

// A packaged app outside Applications asks whether to move itself there. Electron's own call
// shows no dialog, so the question is ours. Returns `true` when the app is moving and this run
// must stop.
const moveToApplications = (): Promise<boolean> => {
  return offerMoveToApplications({
    isEligible: () =>
      process.platform === 'darwin' &&
      app.isPackaged &&
      !app.isInApplicationsFolder() &&
      !isInstalledDiskPath(process.resourcesPath),
    isDeclined: () => existsSync(moveDeclinedMarker()),
    markDeclined: () => {
      writeFileSync(moveDeclinedMarker(), '');
    },
    ask: async () => {
      const { response } = await dialog.showMessageBox({
        type: 'question',
        message: 'Move Construct Browser to the Applications folder?',
        detail: 'The agent starts at login only when the app is installed in Applications.',
        buttons: ['Move to Applications', 'Not now'],
        defaultId: 0,
        cancelId: 1,
      });
      return response === 0;
    },
    move: (conflictHandler) => app.moveToApplicationsFolder({ conflictHandler }),
  });
};

// On first start the agent registers itself as a login service. A failure leaves the window
// on `stopped`, so it is logged and the app goes on. From a place macOS removes later, nothing
// is registered and the window tells the user to move the app.
const registerAgent = async () => {
  const binary = agentBinaryPath({
    packaged: app.isPackaged,
    resourcesPath: process.resourcesPath,
    appPath: app.getAppPath(),
  });
  const decision = registrationDecision(app.isPackaged, process.env, binary, process.platform);
  if (decision === 'skip-development') {
    console.info('agent registration skipped: development run');
    return;
  }
  if (decision === 'skip-transient-path') {
    needsMove = true;
    console.warn(
      `agent registration skipped: the app runs from ${binary}; move it to Applications`,
    );
    return;
  }
  try {
    console.info(await ensureAgentService(binary, process.env));
  } catch (error) {
    console.error(error);
  }
};

// The Glasshouse page's web page is drawn above the window, and no window opens over it.
let glasshouseShown = false;

/** Opens the feedback window, from the menu or the sidebar, unless the Glasshouse page is shown. */
const openFeedback = async (): Promise<void> => {
  if (closing || quitting) return;
  const generation = memoryGeneration;
  await openFeedbackWindow(
    mainWindow,
    () => !closing && !quitting && !glasshouseShown && generation === memoryGeneration,
  );
};

const refreshMenu = (): void => {
  Menu.setApplicationMenu(
    Menu.buildFromTemplate(
      appMenuTemplate({
        platform: process.platform,
        appName: app.name,
        feedbackEnabled: !glasshouseShown,
        sendFeedback: () => {
          void openFeedback();
        },
      }),
    ),
  );
};

const setGlasshouseShown = (shown: boolean): void => {
  if (shown !== glasshouseShown) {
    glasshouseShown = shown;
    refreshMenu();
  }
};

const createWindow = () => {
  const window = new BrowserWindow({
    show: process.platform !== 'darwin',
    width: 960,
    height: 640,
    minWidth: 720,
    minHeight: 480,
    // Windows shows the menu bar only while Alt is held; its shortcuts work all the time.
    autoHideMenuBar: process.platform === 'win32',
    webPreferences: appWebPreferences,
  });
  if (process.platform === 'darwin') {
    window.once('ready-to-show', () => {
      if (!closing && !quitting && window === mainWindow) window.show();
    });
  }
  lockNavigation(window);
  // The page of a new window does not listen to the menu bar icon yet, and a target kept for a
  // window that closed before it listened is dropped.
  traysShow.newWindow();
  window.webContents.on('did-start-loading', () => {
    traysShow.reset();
    rendererReplacing = true;
    retirePhoneRenderer();
  });
  window.webContents.on('did-stop-loading', () => {
    rendererReplacing = window.webContents.isCrashed();
  });
  window.webContents.on('render-process-gone', () => {
    if (!closing && !quitting) void vault?.run({ action: 'lock' });
    rendererReplacing = true;
    retirePhoneRenderer();
  });
  window.on('close', (event) => {
    if (quitReady || !needsCleanup()) return;
    event.preventDefault();
    closeInBackground();
  });
  window.on('closed', () => {
    mainWindow = null;
    // A forced window destruction can skip the close event.
    if (!quitting && needsCleanup()) closeInBackground();
    setGlasshouseShown(false);
    // The window is gone, and so is the one who wanted the answer.
    chatHandlers?.close();
  });

  loadAppPage(window);
  mainWindow = window;
  return window;
};

const traysShow = new TrayShow({
  hasWindow: () => mainWindow !== null && !mainWindow.isDestroyed(),
  send: (target) => {
    mainWindow?.webContents.send(TRAY_SHOW_CHANNEL, target);
  },
});

// Brings the window to the front, or opens one: on macOS the app stays alive without a window.
function showWindow(whenOpen?: (window: BrowserWindow) => void): void {
  if (quitting) return;
  if (closing) {
    void closing.then(() => showWindow(whenOpen));
    return;
  }
  const window = mainWindow ?? createWindow();
  if (window.isMinimized()) window.restore();
  if (window.isVisible()) window.focus();
  whenOpen?.(window);
}

function showFromTray(target?: TrayTarget): void {
  showWindow(() => {
    // A click in the menu bar does not make the app the active one on macOS.
    if (process.platform === 'darwin') app.focus({ steal: true });
    if (target !== undefined) traysShow.show(target);
  });
}

// A second launch focuses the window of the first one (or opens one, on macOS, where the app
// can stay alive without a window) and quits.
function startApp(): void {
  app.on('second-instance', (_event, argv) => {
    if (!startupDone || quitting) {
      return;
    }
    // A link opened with the app on Windows and Linux comes as an argument of the second launch.
    const handedOver = webAddressOfArguments(argv.slice(1));
    if (handedOver !== null) {
      webLinks.receive(handedOver);
      return;
    }
    showWindow();
  });

  void app.whenReady().then(async () => {
    // Touch ID passkeys, and the system's with Apple's browser entitlement, as far as the signature of this
    // build allows; first, so that the sessions of the pages made later have the chooser (native-passkeys.ts).
    void startNativePasskeys({ window: () => mainWindow });
    app.on('before-quit', (event) => {
      quitting = true;
      if (quitReady || !needsCleanup()) return;
      event.preventDefault();
      closeInBackground();
    });
    ipcMain.handle(PHONE_OPEN_CHANNEL, ({ sender }) => {
      if (
        sender !== mainWindow?.webContents ||
        closing ||
        rendererReplacing ||
        quitting ||
        phoneShutdown !== null
      ) {
        return { ok: false, error: 'The pairing window is closing.' };
      }
      return phone.open();
    });
    ipcMain.handle(PHONE_CLOSE_CHANNEL, () => phone.close());
    ipcMain.handle(PHONE_STATUS_CHANNEL, () => phone.status());
    ipcMain.handle(PHONE_LIST_CHANNEL, (_event, after: unknown) => phone.list(after));
    ipcMain.handle(PHONE_UNPAIR_CHANNEL, (_event, id: unknown) => phone.unpair(id));
    ipcMain.handle(NEEDS_MOVE_CHANNEL, () => needsMove);
    // The feedback is posted from here: the window's content security policy has no `connect-src`.
    const sendFeedback = createFeedbackHandler({
      address: feedbackAddress(process.env),
      readName: readFullName,
    });
    ipcMain.handle(FEEDBACK_OPEN_CHANNEL, () => openFeedback());
    ipcMain.handle(FEEDBACK_SEND_CHANNEL, (_event, input: unknown) => sendFeedback(input));
    ipcMain.handle(FEEDBACK_PICTURE_CHANNEL, () => feedbackPicture());
    ipcMain.handle(FEEDBACK_MARKUP_CHANNEL, ({ sender }, png: unknown) =>
      markUpFeedbackPicture(sender, png),
    );
    ipcMain.handle(FEEDBACK_MARKUP_END_CHANNEL, ({ sender }) => {
      endFeedbackMarkUp(sender);
    });
    ipcMain.handle(FEEDBACK_CLOSE_CHANNEL, ({ sender }) => {
      BrowserWindow.fromWebContents(sender)?.close();
    });
    ipcMain.handle(USER_NAME_CHANNEL, () => readUserName(process.platform));
    ipcMain.handle(STATUS_CHANNEL, () => readAgentStatus(process.env, process.platform));
    const settings = createSettingsHandlers(
      { env: process.env, platform: process.platform },
      (progress) => {
        if (mainWindow !== null && !mainWindow.isDestroyed()) {
          mainWindow.webContents.send(SETTINGS_TEST_PROGRESS_CHANNEL, progress);
        }
      },
      // The menu bar icon shows what the window reads and saves.
      (result) => {
        collectionTray?.seen(result);
      },
      (progress) => {
        if (mainWindow !== null && !mainWindow.isDestroyed()) {
          mainWindow.webContents.send(MEMORY_CHECK_PROGRESS_CHANNEL, progress);
        }
      },
    );
    // Only the main window's page shows the target: the feedback window has the same preload.
    ipcMain.handle(TRAY_LISTENING_CHANNEL, (event) =>
      mainWindow !== null && event.sender === mainWindow.webContents ? traysShow.listening() : null,
    );
    ipcMain.handle(SETTINGS_GET_CHANNEL, () => settings.get());
    ipcMain.handle(SETTINGS_SAVE_CHANNEL, (_event, input: unknown) => settings.save(input));
    ipcMain.handle(SETTINGS_TEST_CHANNEL, (_event, input: unknown) => settings.test(input));
    ipcMain.handle(SETTINGS_REMOVE_KEY_CHANNEL, () => settings.removeKey());
    ipcMain.handle(MEMORY_CHECK_CHANNEL, () => settings.memoryCheck());
    ipcMain.handle(MEMORY_CHECK_CANCEL_CHANNEL, () => {
      settings.cancelMemoryCheck();
    });
    // The answer's events go to the window that is open; with no window there is no one to tell.
    const chat = createChatHandlers({ env: process.env, platform: process.platform }, (event) => {
      if (mainWindow !== null && !mainWindow.isDestroyed()) {
        mainWindow.webContents.send(CHAT_EVENT_CHANNEL, event);
      }
    });
    chatHandlers = chat;
    ipcMain.handle(CHAT_LIST_CHANNEL, () => chat.list());
    ipcMain.handle(CHAT_GET_CHANNEL, (_event, conversation: unknown) => chat.get(conversation));
    ipcMain.handle(CHAT_DELETE_CHANNEL, (_event, which: unknown) => chat.remove(which));
    ipcMain.handle(CHAT_SEND_CHANNEL, (_event, input: unknown) => chat.send(input));
    ipcMain.handle(CHAT_STOP_CHANNEL, (_event, call: unknown) => chat.stop(call));
    ipcMain.handle(CHAT_STOP_ALL_CHANNEL, () => chat.stopAll());
    app.on('before-quit', chat.close);
    const dashboard = createDashboardHandlers({ env: process.env, platform: process.platform });
    ipcMain.handle(DASHBOARD_NUMBERS_CHANNEL, (_event, input: unknown) => dashboard.numbers(input));
    ipcMain.handle(DASHBOARD_SESSIONS_CHANNEL, (_event, input: unknown) =>
      dashboard.sessions(input),
    );
    ipcMain.handle(DASHBOARD_SUMMARY_CHANNEL, (_event, input: unknown) => dashboard.summary(input));
    ipcMain.handle(DASHBOARD_DOCUMENT_CHANNEL, () => dashboard.document());
    ipcMain.handle(DASHBOARD_PROJECT_CHANNEL, (_event, change: unknown) =>
      dashboard.project(change),
    );
    ipcMain.handle(DASHBOARD_FORGET_ACTIVITY_CHANNEL, (_event, activity: unknown) =>
      dashboard.forgetActivity(activity),
    );
    const recommendations = createRecommendationsHandlers({
      env: process.env,
      platform: process.platform,
    });
    ipcMain.handle(RECOMMENDATIONS_CHANNEL, (_event, input: unknown) => recommendations.get(input));
    const memory = createMemoryHandlers({ env: process.env, platform: process.platform });
    ipcMain.handle(MEMORY_PROFILE_CHANNEL, () => memory.profile());
    ipcMain.handle(MEMORY_NODE_CHANNEL, (_event, factId: unknown) => memory.node(factId));
    ipcMain.handle(MEMORY_VERSION_CHANNEL, () => memory.version());
    ipcMain.handle(MEMORY_DELETE_CHANNEL, (_event, factId: unknown) => memory.remove(factId));
    ipcMain.handle(MEMORY_ERASE_CHANNEL, () => memory.erase());
    ipcMain.handle(MEMORY_ERASING_CHANNEL, () => memory.erasing());
    ipcMain.handle(MEMORY_MATCH_CHANNEL, (_event, request: unknown) => memory.match(request));
    const setup = createDashboardSetupHandlers({ env: process.env, platform: process.platform });
    const memoryClients = createMemoryClientHandlers({
      env: process.env,
      platform: process.platform,
    });
    ipcMain.handle(MEMORY_CLIENT_GET_CHANNEL, (_event, target: unknown) =>
      memoryClients.get(target),
    );
    ipcMain.handle(MEMORY_CLIENT_CONNECT_CHANNEL, (_event, target: unknown) =>
      memoryClients.connect(target),
    );
    ipcMain.handle(MEMORY_CLIENT_DISCONNECT_CHANNEL, (_event, target: unknown) =>
      memoryClients.disconnect(target),
    );
    const suggestions = createSuggestionsHandlers(
      { env: process.env, platform: process.platform },
      {
        installed: () => claudeDesktopInstalled(process.env.HOME, existsSync),
        open: (link) => shell.openExternal(link),
      },
    );
    ipcMain.handle(SUGGESTIONS_LIST_CHANNEL, () => suggestions.list());
    ipcMain.handle(SUGGESTIONS_TIME_CARD_CHANNEL, () => suggestions.timeCard());
    ipcMain.handle(SUGGESTIONS_DISMISS_CHANNEL, (_event, id: unknown) => suggestions.dismiss(id));
    ipcMain.handle(SUGGESTIONS_CLOSE_CHANNEL, (_event, id: unknown) => suggestions.close(id));
    ipcMain.handle(SUGGESTIONS_CHOOSE_CHANNEL, (_event, id: unknown, option: unknown) =>
      suggestions.choose(id, option),
    );
    ipcMain.handle(SUGGESTIONS_INSTRUCT_CHANNEL, (_event, id: unknown, instruction: unknown) =>
      suggestions.instruct(id, instruction),
    );
    ipcMain.handle(
      SUGGESTIONS_PREVIEW_CHANNEL,
      (_event, id: unknown, option: unknown, instruction: unknown) =>
        suggestions.preview(id, option, instruction),
    );
    ipcMain.handle(SUGGESTIONS_REPLY_CHANNEL, (_event, id: unknown, reply: unknown) =>
      suggestions.reply(id, reply),
    );
    ipcMain.handle(SUGGESTIONS_PROGRESS_CHANNEL, (_event, id: unknown, after: unknown) =>
      suggestions.progress(id, after),
    );
    ipcMain.handle(SUGGESTIONS_CAN_CONTINUE_CHANNEL, (_event, id: unknown) =>
      suggestions.canContinue(id),
    );
    ipcMain.handle(SUGGESTIONS_CONTINUE_CHANNEL, (_event, id: unknown) =>
      suggestions.continueIn(id),
    );
    ipcMain.handle(SETUP_START_CHANNEL, () => setup.start());
    ipcMain.handle(SETUP_STATUS_CHANNEL, () => setup.status());
    ipcMain.handle(SETUP_CANCEL_CHANNEL, () => setup.cancel());
    // The window never opens a page itself: a link of an answer comes here, and only a web address
    // goes on to the system browser.
    const openLink = createLinkHandler((address) => shell.openExternal(address));
    ipcMain.handle(OPEN_LINK_CHANNEL, (_event, url: unknown) => openLink(url));
    // A pane of System Settings is asked for by name; the address is made here, from a fixed list.
    const openPane = createPaneHandler((address) => shell.openExternal(address));
    ipcMain.handle(OPEN_PANE_CHANNEL, (_event, pane: unknown) => openPane(pane));
    // The window never touches the clipboard itself: the main process writes plain text for it.
    const copyText = createCopyHandler((text) => {
      clipboard.writeText(text);
    });
    ipcMain.handle(COPY_TEXT_CHANNEL, (_event, text: unknown) => copyText(text));
    ipcMain.handle(SETTINGS_HARNESS_CHANNEL, (_event, harness: unknown) =>
      settings.saveHarness(harness),
    );
    ipcMain.handle(SETTINGS_FLOW_MODEL_CHANNEL, (_event, input: unknown) =>
      settings.saveFlowModel(input),
    );
    ipcMain.handle(SETTINGS_CLAUDE_CODE_CHANNEL, () => settings.checkClaudeCode());
    ipcMain.handle(SETTINGS_COLLECTION_CHANNEL, (_event, input: unknown) =>
      settings.saveCollection(input),
    );
    ipcMain.handle(SETTINGS_READS_CHANNEL, (_event, input: unknown) => settings.saveReads(input));
    ipcMain.handle(SETTINGS_ANSWER_CHANNEL, (_event, answer: unknown) =>
      settings.answerCollection(answer),
    );
    // The web page of the Glasshouse page is made when the page is first opened, and stays.
    const glasshouse = new Glasshouse(
      () => mainWindow,
      process.env,
      process.platform,
      process.platform === 'darwin' &&
        captureAllowedBy(demoBuild, () =>
          systemPreferences.getUserDefault(CAPTURE_USER_DEFAULT, 'boolean'),
        ),
    );
    ipcMain.handle(GLASSHOUSE_SHOW_CHANNEL, (_event, bounds: unknown) => {
      const state = glasshouse.show(bounds);
      setGlasshouseShown(true);
      return state;
    });
    ipcMain.handle(GLASSHOUSE_HIDE_CHANNEL, () => {
      glasshouse.hide();
      setGlasshouseShown(false);
    });
    ipcMain.handle(GLASSHOUSE_GO_CHANNEL, (_event, address: unknown) => glasshouse.go(address));
    ipcMain.handle(GLASSHOUSE_STEP_CHANNEL, (_event, step: unknown) => {
      glasshouse.step(step);
    });
    ipcMain.handle(GLASSHOUSE_SELECT_TAB_CHANNEL, (_event, id: unknown) => {
      glasshouse.selectTab(id);
    });
    ipcMain.handle(GLASSHOUSE_CLOSE_TAB_CHANNEL, (_event, id: unknown) => {
      glasshouse.closeTab(id);
    });
    // A link of a chat answer opens beside the chat; the page is made by the first link, and goes
    // when the person closes the panel.
    const linkPanel = new LinkPanel(() => mainWindow);
    ipcMain.handle(LINK_PANEL_OPEN_CHANNEL, (_event, url: unknown) => linkPanel.open(url));
    ipcMain.handle(LINK_PANEL_SHOW_CHANNEL, (_event, bounds: unknown) => linkPanel.show(bounds));
    ipcMain.handle(LINK_PANEL_HIDE_CHANNEL, () => {
      linkPanel.hide();
    });
    ipcMain.handle(LINK_PANEL_STEP_CHANNEL, (_event, step: unknown) => {
      linkPanel.step(step);
    });
    ipcMain.handle(LINK_PANEL_CLOSE_CHANNEL, () => {
      linkPanel.close();
    });
    ipcMain.handle(LINK_PANEL_GET_CHANNEL, () => linkPanel.state());
    // The Browser page is the app's own browser: its pages are made when an address first opens in a
    // tab, and they keep running while another page of the app is open. Its first tab opens the
    // start address when the page is first shown; a tab added after that has no page.
    const webBrowser = new WebBrowser(
      () => mainWindow,
      new FileBookmarks(path.join(app.getPath('userData'), 'browser-bookmarks.json')),
      browserStartAddress(process.env),
      browserChatPort,
    );
    ipcMain.handle(WEB_BROWSER_SHOW_CHANNEL, (_event, bounds: unknown) => webBrowser.show(bounds));
    ipcMain.handle(WEB_BROWSER_HIDE_CHANNEL, () => {
      webBrowser.hide();
    });
    ipcMain.handle(WEB_BROWSER_GO_CHANNEL, (_event, address: unknown) => webBrowser.go(address));
    ipcMain.handle(WEB_BROWSER_OPEN_CHANNEL, (_event, address: unknown) =>
      webBrowser.open(address),
    );
    ipcMain.handle(WEB_BROWSER_BOOKMARK_CHANNEL, (_event, address: unknown) => {
      webBrowser.toggleBookmark(address);
    });
    ipcMain.handle(WEB_BROWSER_STEP_CHANNEL, (_event, step: unknown) => {
      webBrowser.step(step);
    });
    ipcMain.handle(WEB_BROWSER_NEW_TAB_CHANNEL, () => {
      webBrowser.newTab();
    });
    ipcMain.handle(WEB_BROWSER_SELECT_TAB_CHANNEL, (_event, id: unknown) => {
      webBrowser.selectTab(id);
    });
    ipcMain.handle(WEB_BROWSER_CLOSE_TAB_CHANNEL, (_event, id: unknown) => {
      webBrowser.closeTab(id);
    });
    ipcMain.handle(WEB_BROWSER_GET_CHANNEL, () => webBrowser.state());
    // The chat reaches the tabs through the debugging port; the agent finds it in a file that follows the active tab.
    const endpoint = startBrowserEndpoint({
      browser: webBrowser,
      file: endpointPath(process.env, process.platform),
      userData: app.getPath('userData'),
      opened: browserChatPort,
    });
    browserChatSwitch.listen((enabled) => endpoint?.setPaused(!enabled));
    app.once('will-quit', () => endpoint?.remove());
    ipcMain.handle(BROWSER_CHAT_GET_CHANNEL, () => browserChatSwitch.enabled());
    ipcMain.handle(BROWSER_CHAT_SET_CHANNEL, (_event, enabled: unknown) =>
      browserChatSwitch.set(enabled),
    );
    // The chat runs its browser tool with `npx`, found where the agent looks for it.
    ipcMain.handle(
      BROWSER_CHAT_NPX_CHANNEL,
      () => findNpx(process.env, process.platform, app.getPath('home')) !== null,
    );
    refreshMenu();
    // The handlers come first: a second launch can open a window while the dialog is up.
    if (await moveToApplications()) {
      return;
    }
    function startTray(): void {
      if (!trayWanted(process.env) || collectionTray !== null) return;
      // The icon's own calls, which it does not hear back as the window's.
      const traySettings = createSettingsHandlers({ env: process.env, platform: process.platform });
      const traySetup = createDashboardSetupHandlers({
        env: process.env,
        platform: process.platform,
      });
      const trayDashboard = createDashboardHandlers({
        env: process.env,
        platform: process.platform,
      });
      collectionTray = startCollectionTray(process.platform, {
        initialState: vault?.current.state ?? 'unlocked',
        read: () => traySettings.get(),
        save: (input) => traySettings.saveCollection(input),
        readStatus: () => readAgentStatus(process.env, process.platform),
        readSetup: () => traySetup.status(),
        readToday: () => todayTracked(trayDashboard, new Date()),
        openPane: (grant) => {
          const address = systemPaneAddress(grant);
          if (address !== null) {
            void shell.openExternal(address);
          }
        },
        openPage: (page) => {
          showFromTray(page);
        },
        changed: () => {
          if (mainWindow !== null && !mainWindow.isDestroyed()) {
            mainWindow.webContents.send(SETTINGS_COLLECTION_CHANGED_CHANNEL);
          }
        },
        open: () => {
          showFromTray();
        },
        choose: () => {
          // The question is in the chat; a window that is open may show another page. A window
          // opened just now asks it on its own.
          showFromTray('question');
        },
        quit: () => {
          app.quit();
        },
      });
      app.once('will-quit', () => {
        collectionTray?.stop();
        collectionTray = null;
      });
    }
    if (useVault) {
      const control = new Vault(callVault, (next, previous) => {
        if (next.state === 'unlocked' || next.state === 'unlocking') memoryMayBeOpen = true;
        if (next.state === 'locked') memoryMayBeOpen = false;
        if (mainWindow && !mainWindow.isDestroyed())
          mainWindow.webContents.send(VAULT_CHANGED, next);
        if (previous.state === 'unlocked' && next.state !== 'unlocked') {
          // The auxiliary windows and native web views outlive a React tree.
          memoryGeneration += 1;
          chat.close();
          retirePhoneRenderer();
          mainWindow?.getChildWindows().forEach((child) => child.destroy());
          linkPanel.close();
          webBrowser.closeAll();
          glasshouse.clearTabs();
          setGlasshouseShown(false);
        }
        collectionTray?.setState(next.state);
      });
      vault = control;
      const lock = (): void => {
        if (!quitting && !closing) void control.run({ action: 'lock' });
      };
      powerMonitor.on('lock-screen', lock);
      powerMonitor.on('suspend', lock);
      powerMonitor.on('user-did-resign-active', lock);
      // A browser tab or a child window may own keyboard focus.
      app.on('web-contents-created', (_event, contents) => {
        contents.on('before-input-event', (event, input) => {
          if (
            input.type === 'keyDown' &&
            input.meta &&
            input.shift &&
            !input.alt &&
            !input.control &&
            input.key.toLowerCase() === 'l' &&
            control.current.state === 'unlocked' &&
            control.current.privacy?.enabled !== false
          ) {
            event.preventDefault();
            lock();
          }
        });
      });
      let awaySince: number | undefined;
      app.on('browser-window-blur', () => {
        awaySince ??= Date.now();
      });
      const idle = (): boolean => {
        const { privacy, state } = control.current;
        if (state !== 'unlocked' || privacy?.enabled === false) return false;
        const seconds = (privacy?.minutes ?? 10) * 60;
        return (
          powerMonitor.getSystemIdleTime() >= seconds ||
          (awaySince !== undefined && Date.now() - awaySince >= seconds * 1000)
        );
      };
      app.on('browser-window-focus', () => {
        if (idle()) lock();
        awaySince = undefined;
      });
      const timer = setInterval(() => {
        if (quitting || closing) return;
        if (idle()) lock();
        else void control.poll();
      }, 1000);
      app.once('will-quit', () => clearInterval(timer));
    }
    ipcMain.handle(VAULT_CHANNEL, (event, input: unknown) => {
      if (vault === null) return null;
      if (
        event.sender !== mainWindow?.webContents ||
        event.senderFrame !== event.sender.mainFrame ||
        closing ||
        quitting
      )
        throw new Error('vault unavailable');
      return vault.run(input);
    });
    void registerAgent().then(() => vault?.poll());
    createWindow();
    startTray();
    startupDone = true;
    // An address of the system opens in the Browser page, with its window up front; the page is
    // shown by the window, which is told so when it is on another page.
    webLinks.ready((address) => {
      showWindow((window) => {
        if (webBrowser.open(address)) window.webContents.send(WEB_BROWSER_OPENED_CHANNEL);
      });
    });

    app.on('activate', () => {
      if (closing || BrowserWindow.getAllWindows().length === 0) showWindow();
    });
  });
}

// macOS hands a link to the app that the person chose for it, which can come before the app is up.
// Only a web address is ever taken, and the app does not make itself the default browser.
app.on('open-url', (event, url) => {
  event.preventDefault();
  webLinks.receive(url);
});

// A Chromium switch counts only before the app is ready.
applyChromiumFeatures(app.commandLine, process.platform);

// Squirrel runs the app only to create or remove shortcuts on Windows; it must not start a window.
if (started || !app.requestSingleInstanceLock()) {
  app.quit();
} else {
  browserChatPort = openBrowserChatPort(
    app.commandLine,
    browserChatSwitch.enabled(),
    process.env,
    process.platform,
  );
  startApp();
}

// The agent is its own process and keeps running when the app quits.
app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') {
    app.quit();
  }
});
