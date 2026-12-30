import { existsSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import {
  app,
  autoUpdater,
  BrowserWindow,
  clipboard,
  dialog,
  ipcMain,
  Menu,
  powerMonitor,
  powerSaveBlocker,
  shell,
  systemPreferences,
} from 'electron';
import { Return, ScreenOn } from './away';
import type { Absence } from './away';
import { desktopProfile } from './desktop-profile';
import { t } from './translation';
import { Vault, callVault, vaultRequired } from './vault';
import { VAULT_CHANNEL, VAULT_CHANGED } from './vault-protocol';
import { handleSquirrelEvent, squirrelEvent } from './squirrel-startup';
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
  SETTINGS_SPEND_CAP_CHANNEL,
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
import { createAppUpdater, feedAddress, updateAddress } from './app-update';
import type { AppUpdater, Squirrel } from './app-update';
import {
  UPDATE_CHANGED_CHANNEL,
  UPDATE_CHECK_CHANNEL,
  UPDATE_INSTALL_CHANNEL,
  UPDATE_STATE_CHANNEL,
} from './app-update-protocol';
import { appWebPreferences, loadAppPage, lockNavigation } from './app-window';
import { createFeedbackHandler, feedbackAddress } from './feedback-calls';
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
import type { FeedbackContext } from './feedback-protocol';
import {
  feedbackContext,
  feedbackDraft,
  feedbackPicture,
  openFeedbackWindow,
  saveFeedbackDraft,
  sizeFeedbackWindow,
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
import { createFirstReadCostHandler } from './first-read-cost-calls';
import {
  SETUP_CANCEL_CHANNEL,
  SETUP_ESTIMATE_CHANNEL,
  SETUP_START_CHANNEL,
  SETUP_STATUS_CHANNEL,
  isRunning,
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
  WEB_BROWSER_LISTENING_CHANNEL,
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

// Configure both paths before opening any sessions or taking the single-instance lock.
if (!app.commandLine.hasSwitch('user-data-dir')) {
  const profile = desktopProfile(app.getPath('appData'));
  app.setPath('userData', profile);
  app.setPath('sessionData', profile);
}

let mainWindow: BrowserWindow | null = null;
let vault: Vault | null = null;
let memoryGeneration = 0;
const useVault = vaultRequired(process.platform, app.isPackaged, process.env);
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

// The gate mounts before the workspace. Do not let a late renderer message
// reopen a private view or reach the worker once locking has started.
function workspaceOpen(): boolean {
  return !closing && !quitting && (!useVault || vault?.current.state === 'unlocked');
}

function handleWorkspace(
  channel: string,
  handle: (event: Electron.IpcMainInvokeEvent, ...args: unknown[]) => unknown,
): void {
  ipcMain.handle(channel, async (event, ...args: unknown[]) => {
    if (
      useVault &&
      (!workspaceOpen() ||
        event.sender !== mainWindow?.webContents ||
        event.senderFrame !== event.sender.mainFrame)
    )
      throw new Error('Construct is locked');
    const generation = memoryGeneration;
    const result = await handle(event, ...args);
    if (generation !== memoryGeneration) throw new Error('Construct is locked');
    return result;
  });
}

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
  webLinks.pause();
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
const webLinks = createWebLinkHandoff(() => {
  if (startupDone) showWindow();
});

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
        message: 'Move Construct to the Applications folder?',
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

// The page the app's window shows, as its page tells it, for the feedback's context.
let shownPage = '';

const systemNames: Readonly<Record<string, string>> = {
  darwin: 'macOS',
  win32: 'Windows',
  linux: 'Linux',
};

/** The app's version, the system with its version, and the page shown now. */
const feedbackContextNow = (): FeedbackContext => ({
  appVersion: app.getVersion(),
  system: `${systemNames[process.platform] ?? process.platform} ${process.getSystemVersion()}`,
  page: shownPage,
});

/** Opens the feedback window, from the menu or the sidebar, unless the Glasshouse page is shown. */
const openFeedback = async (): Promise<void> => {
  if (!workspaceOpen() || glasshouseShown) return;
  const generation = memoryGeneration;
  await openFeedbackWindow(
    mainWindow,
    () => workspaceOpen() && !glasshouseShown && generation === memoryGeneration,
    feedbackContextNow,
  );
};

let appUpdater: AppUpdater | null = null;

const updateCheckEveryMs = 4 * 60 * 60 * 1000;

const squirrel: Squirrel = {
  setFeedURL: (options) => {
    autoUpdater.setFeedURL(options);
  },
  checkForUpdates: () => {
    autoUpdater.checkForUpdates();
  },
  quitAndInstall: () => {
    autoUpdater.quitAndInstall();
  },
  onDownloaded: (listener) => {
    autoUpdater.on('update-downloaded', listener);
  },
  onNotAvailable: (listener) => {
    autoUpdater.on('update-not-available', listener);
  },
  onError: (listener) => {
    autoUpdater.on('error', listener);
  },
};

const refreshMenu = (): void => {
  Menu.setApplicationMenu(
    Menu.buildFromTemplate(
      appMenuTemplate({
        platform: process.platform,
        appName: app.name,
        feedbackEnabled: workspaceOpen() && !glasshouseShown,
        sendFeedback: () => {
          void openFeedback();
        },
        checkForUpdates:
          appUpdater === null || appUpdater.state().kind === 'off'
            ? null
            : () => {
                void appUpdater?.check();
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
    webLinks.pause();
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
    webLinks.pause();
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
        !workspaceOpen() ||
        rendererReplacing ||
        phoneShutdown !== null
      ) {
        return { ok: false, error: 'The pairing window is closing.' };
      }
      return phone.open();
    });
    ipcMain.handle(PHONE_CLOSE_CHANNEL, () => phone.close());
    handleWorkspace(PHONE_STATUS_CHANNEL, () => phone.status());
    handleWorkspace(PHONE_LIST_CHANNEL, (_event, after: unknown) => phone.list(after));
    handleWorkspace(PHONE_UNPAIR_CHANNEL, (_event, id: unknown) => phone.unpair(id));
    ipcMain.handle(NEEDS_MOVE_CHANNEL, () => needsMove);
    // The feedback is posted from here: the window's content security policy has no `connect-src`.
    const sendFeedback = createFeedbackHandler({
      address: feedbackAddress(process.env),
      readName: readFullName,
      context: feedbackContext,
    });
    ipcMain.handle(FEEDBACK_OPEN_CHANNEL, () => openFeedback());
    const updates = updateAddress(process.env);
    const updater = createAppUpdater({
      feed: updates === null ? null : feedAddress(updates, process.platform, process.arch),
      currentVersion: app.getVersion(),
      // Squirrel.Mac installs only into a packaged app; elsewhere the app says a version is out.
      squirrel: process.platform === 'darwin' && app.isPackaged ? squirrel : null,
      publish: (state) => {
        if (mainWindow !== null && !mainWindow.isDestroyed()) {
          mainWindow.webContents.send(UPDATE_CHANGED_CHANNEL, state);
        }
      },
    });
    appUpdater = updater;
    ipcMain.handle(UPDATE_STATE_CHANNEL, () => updater.state());
    ipcMain.handle(UPDATE_CHECK_CHANNEL, () => updater.check());
    ipcMain.handle(UPDATE_INSTALL_CHANNEL, () => {
      updater.install();
    });
    ipcMain.handle(FEEDBACK_SEND_CHANNEL, (_event, input: unknown) => {
      if (!workspaceOpen()) throw new Error('Construct is locked');
      return sendFeedback(input);
    });
    ipcMain.handle(FEEDBACK_PICTURE_CHANNEL, () => (workspaceOpen() ? feedbackPicture() : null));
    ipcMain.handle(FEEDBACK_CONTEXT_CHANNEL, () => (workspaceOpen() ? feedbackContext() : null));
    ipcMain.handle(FEEDBACK_DRAFT_CHANNEL, () => (workspaceOpen() ? feedbackDraft() : null));
    ipcMain.handle(FEEDBACK_DRAFT_SAVE_CHANNEL, ({ sender }, draft: unknown) => {
      if (workspaceOpen()) saveFeedbackDraft(sender, draft);
    });
    ipcMain.handle(FEEDBACK_SIZE_CHANNEL, ({ sender }, layout: unknown) => {
      if (workspaceOpen()) sizeFeedbackWindow(sender, layout);
    });
    ipcMain.handle(FEEDBACK_PAGE_CHANNEL, ({ sender }, page: unknown) => {
      if (workspaceOpen() && sender === mainWindow?.webContents && typeof page === 'string') {
        shownPage = page.slice(0, 100);
      }
    });
    ipcMain.handle(FEEDBACK_CLOSE_CHANNEL, ({ sender }) => {
      BrowserWindow.fromWebContents(sender)?.close();
    });
    handleWorkspace(USER_NAME_CHANNEL, () => readUserName(process.platform));
    handleWorkspace(STATUS_CHANNEL, () => readAgentStatus(process.env, process.platform));
    const settings = createSettingsHandlers(
      { env: process.env, platform: process.platform },
      (progress) => {
        if (workspaceOpen() && mainWindow !== null && !mainWindow.isDestroyed()) {
          mainWindow.webContents.send(SETTINGS_TEST_PROGRESS_CHANNEL, progress);
        }
      },
      // The menu bar icon shows what the window reads and saves.
      (result) => {
        collectionTray?.seen(result);
      },
      (progress) => {
        if (workspaceOpen() && mainWindow !== null && !mainWindow.isDestroyed()) {
          mainWindow.webContents.send(MEMORY_CHECK_PROGRESS_CHANNEL, progress);
        }
      },
    );
    // Only the main window's page shows the target: the feedback window has the same preload.
    ipcMain.handle(TRAY_LISTENING_CHANNEL, (event) =>
      workspaceOpen() && mainWindow !== null && event.sender === mainWindow.webContents
        ? traysShow.listening()
        : null,
    );
    handleWorkspace(SETTINGS_GET_CHANNEL, () => settings.get());
    handleWorkspace(SETTINGS_SAVE_CHANNEL, (_event, input: unknown) => settings.save(input));
    handleWorkspace(SETTINGS_TEST_CHANNEL, (_event, input: unknown) => settings.test(input));
    handleWorkspace(SETTINGS_REMOVE_KEY_CHANNEL, () => settings.removeKey());
    handleWorkspace(MEMORY_CHECK_CHANNEL, () => settings.memoryCheck());
    ipcMain.handle(MEMORY_CHECK_CANCEL_CHANNEL, () => {
      settings.cancelMemoryCheck();
    });
    // The answer's events go to the window that is open; with no window there is no one to tell.
    const chat = createChatHandlers({ env: process.env, platform: process.platform }, (event) => {
      if (workspaceOpen() && mainWindow !== null && !mainWindow.isDestroyed()) {
        mainWindow.webContents.send(CHAT_EVENT_CHANNEL, event);
      }
    });
    chatHandlers = chat;
    handleWorkspace(CHAT_LIST_CHANNEL, () => chat.list());
    handleWorkspace(CHAT_GET_CHANNEL, (_event, conversation: unknown) => chat.get(conversation));
    handleWorkspace(CHAT_DELETE_CHANNEL, (_event, which: unknown) => chat.remove(which));
    handleWorkspace(CHAT_SEND_CHANNEL, (_event, input: unknown) => chat.send(input));
    ipcMain.handle(CHAT_STOP_CHANNEL, (_event, call: unknown) => chat.stop(call));
    ipcMain.handle(CHAT_STOP_ALL_CHANNEL, () => chat.stopAll());
    app.on('before-quit', chat.close);
    const dashboard = createDashboardHandlers({ env: process.env, platform: process.platform });
    handleWorkspace(DASHBOARD_NUMBERS_CHANNEL, (_event, input: unknown) =>
      dashboard.numbers(input),
    );
    handleWorkspace(DASHBOARD_SESSIONS_CHANNEL, (_event, input: unknown) =>
      dashboard.sessions(input),
    );
    handleWorkspace(DASHBOARD_SUMMARY_CHANNEL, (_event, input: unknown) =>
      dashboard.summary(input),
    );
    handleWorkspace(DASHBOARD_DOCUMENT_CHANNEL, () => dashboard.document());
    handleWorkspace(DASHBOARD_PROJECT_CHANNEL, (_event, change: unknown) =>
      dashboard.project(change),
    );
    handleWorkspace(DASHBOARD_FORGET_ACTIVITY_CHANNEL, (_event, activity: unknown) =>
      dashboard.forgetActivity(activity),
    );
    const recommendations = createRecommendationsHandlers({
      env: process.env,
      platform: process.platform,
    });
    handleWorkspace(RECOMMENDATIONS_CHANNEL, (_event, input: unknown) =>
      recommendations.get(input),
    );
    const memory = createMemoryHandlers({ env: process.env, platform: process.platform });
    handleWorkspace(MEMORY_PROFILE_CHANNEL, () => memory.profile());
    handleWorkspace(MEMORY_NODE_CHANNEL, (_event, factId: unknown) => memory.node(factId));
    handleWorkspace(MEMORY_VERSION_CHANNEL, () => memory.version());
    handleWorkspace(MEMORY_DELETE_CHANNEL, (_event, factId: unknown) => memory.remove(factId));
    handleWorkspace(MEMORY_ERASE_CHANNEL, () => memory.erase());
    handleWorkspace(MEMORY_ERASING_CHANNEL, () => memory.erasing());
    handleWorkspace(MEMORY_MATCH_CHANNEL, (_event, request: unknown) => memory.match(request));
    const setup = createDashboardSetupHandlers({ env: process.env, platform: process.platform });
    const memoryClients = createMemoryClientHandlers({
      env: process.env,
      platform: process.platform,
    });
    handleWorkspace(MEMORY_CLIENT_GET_CHANNEL, (_event, target: unknown) =>
      memoryClients.get(target),
    );
    handleWorkspace(MEMORY_CLIENT_CONNECT_CHANNEL, (_event, target: unknown) =>
      memoryClients.connect(target),
    );
    handleWorkspace(MEMORY_CLIENT_DISCONNECT_CHANNEL, (_event, target: unknown) =>
      memoryClients.disconnect(target),
    );
    const suggestions = createSuggestionsHandlers(
      { env: process.env, platform: process.platform },
      {
        installed: () => claudeDesktopInstalled(process.env.HOME, existsSync),
        open: (link) => shell.openExternal(link),
      },
    );
    handleWorkspace(SUGGESTIONS_LIST_CHANNEL, () => suggestions.list());
    handleWorkspace(SUGGESTIONS_TIME_CARD_CHANNEL, () => suggestions.timeCard());
    handleWorkspace(SUGGESTIONS_DISMISS_CHANNEL, (_event, id: unknown) => suggestions.dismiss(id));
    handleWorkspace(SUGGESTIONS_CLOSE_CHANNEL, (_event, id: unknown) => suggestions.close(id));
    handleWorkspace(SUGGESTIONS_CHOOSE_CHANNEL, (_event, id: unknown, option: unknown) =>
      suggestions.choose(id, option),
    );
    handleWorkspace(SUGGESTIONS_INSTRUCT_CHANNEL, (_event, id: unknown, instruction: unknown) =>
      suggestions.instruct(id, instruction),
    );
    handleWorkspace(
      SUGGESTIONS_PREVIEW_CHANNEL,
      (_event, id: unknown, option: unknown, instruction: unknown) =>
        suggestions.preview(id, option, instruction),
    );
    handleWorkspace(SUGGESTIONS_REPLY_CHANNEL, (_event, id: unknown, reply: unknown) =>
      suggestions.reply(id, reply),
    );
    handleWorkspace(SUGGESTIONS_PROGRESS_CHANNEL, (_event, id: unknown, after: unknown) =>
      suggestions.progress(id, after),
    );
    handleWorkspace(SUGGESTIONS_CAN_CONTINUE_CHANNEL, (_event, id: unknown) =>
      suggestions.canContinue(id),
    );
    handleWorkspace(SUGGESTIONS_CONTINUE_CHANNEL, (_event, id: unknown) =>
      suggestions.continueIn(id),
    );
    handleWorkspace(SETUP_START_CHANNEL, () => setup.start());
    handleWorkspace(SETUP_STATUS_CHANNEL, () => setup.status());
    handleWorkspace(SETUP_CANCEL_CHANNEL, () => setup.cancel());
    handleWorkspace(SETUP_ESTIMATE_CHANNEL, () => setup.estimate());
    // The window never opens a page itself: a link of an answer comes here, and only a web address
    // goes on to the system browser.
    const openLink = createLinkHandler((address) => shell.openExternal(address));
    handleWorkspace(OPEN_LINK_CHANNEL, (_event, url: unknown) => openLink(url));
    // A pane of System Settings is asked for by name; the address is made here, from a fixed list.
    const openPane = createPaneHandler((address) => shell.openExternal(address));
    handleWorkspace(OPEN_PANE_CHANNEL, (_event, pane: unknown) => openPane(pane));
    // The window never touches the clipboard itself: the main process writes plain text for it.
    const copyText = createCopyHandler((text) => {
      clipboard.writeText(text);
    });
    handleWorkspace(COPY_TEXT_CHANNEL, (_event, text: unknown) => copyText(text));
    handleWorkspace(SETTINGS_HARNESS_CHANNEL, (_event, harness: unknown) =>
      settings.saveHarness(harness),
    );
    handleWorkspace(SETTINGS_FLOW_MODEL_CHANNEL, (_event, input: unknown) =>
      settings.saveFlowModel(input),
    );
    handleWorkspace(SETTINGS_SPEND_CAP_CHANNEL, (_event, dollars: unknown) =>
      settings.saveSpendCap(dollars),
    );
    handleWorkspace(SETTINGS_CLAUDE_CODE_CHANNEL, () => settings.checkClaudeCode());
    handleWorkspace(SETTINGS_COLLECTION_CHANNEL, (_event, input: unknown) =>
      settings.saveCollection(input),
    );
    handleWorkspace(SETTINGS_READS_CHANNEL, (_event, input: unknown) => settings.saveReads(input));
    handleWorkspace(SETTINGS_ANSWER_CHANNEL, (_event, answer: unknown) =>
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
    handleWorkspace(GLASSHOUSE_SHOW_CHANNEL, (_event, bounds: unknown) => {
      const state = glasshouse.show(bounds);
      setGlasshouseShown(true);
      return state;
    });
    ipcMain.handle(GLASSHOUSE_HIDE_CHANNEL, () => {
      glasshouse.hide();
      setGlasshouseShown(false);
    });
    handleWorkspace(GLASSHOUSE_GO_CHANNEL, (_event, address: unknown) => glasshouse.go(address));
    handleWorkspace(GLASSHOUSE_STEP_CHANNEL, (_event, step: unknown) => {
      glasshouse.step(step);
    });
    handleWorkspace(GLASSHOUSE_SELECT_TAB_CHANNEL, (_event, id: unknown) => {
      glasshouse.selectTab(id);
    });
    handleWorkspace(GLASSHOUSE_CLOSE_TAB_CHANNEL, (_event, id: unknown) => {
      glasshouse.closeTab(id);
    });
    // A link of a chat answer opens beside the chat; the page is made by the first link, and goes
    // when the person closes the panel.
    const linkPanel = new LinkPanel(() => mainWindow);
    handleWorkspace(LINK_PANEL_OPEN_CHANNEL, (_event, url: unknown) => linkPanel.open(url));
    handleWorkspace(LINK_PANEL_SHOW_CHANNEL, (_event, bounds: unknown) => linkPanel.show(bounds));
    ipcMain.handle(LINK_PANEL_HIDE_CHANNEL, () => {
      linkPanel.hide();
    });
    handleWorkspace(LINK_PANEL_STEP_CHANNEL, (_event, step: unknown) => {
      linkPanel.step(step);
    });
    ipcMain.handle(LINK_PANEL_CLOSE_CHANNEL, () => {
      linkPanel.close();
    });
    handleWorkspace(LINK_PANEL_GET_CHANNEL, () => linkPanel.state());
    // The Browser page is the app's own browser: its pages are made when an address first opens in a
    // tab, and they keep running while another page of the app is open. Its first tab opens the
    // start address when the page is first shown; a tab added after that has no page.
    const webBrowser = new WebBrowser(
      () => mainWindow,
      new FileBookmarks(path.join(app.getPath('userData'), 'browser-bookmarks.json')),
      browserStartAddress(process.env),
      browserChatPort,
    );
    ipcMain.on(WEB_BROWSER_LISTENING_CHANNEL, (event) => {
      const window = mainWindow;
      if (
        !workspaceOpen() ||
        !window ||
        event.sender !== window.webContents ||
        event.senderFrame !== event.sender.mainFrame
      )
        return;
      webLinks.ready((address) => {
        if (webBrowser.open(address)) window.webContents.send(WEB_BROWSER_OPENED_CHANNEL);
      });
    });
    handleWorkspace(WEB_BROWSER_SHOW_CHANNEL, (_event, bounds: unknown) => webBrowser.show(bounds));
    ipcMain.handle(WEB_BROWSER_HIDE_CHANNEL, () => {
      webBrowser.hide();
    });
    handleWorkspace(WEB_BROWSER_GO_CHANNEL, (_event, address: unknown) => webBrowser.go(address));
    handleWorkspace(WEB_BROWSER_OPEN_CHANNEL, (_event, address: unknown) =>
      webBrowser.open(address),
    );
    handleWorkspace(WEB_BROWSER_BOOKMARK_CHANNEL, (_event, address: unknown) => {
      webBrowser.toggleBookmark(address);
    });
    handleWorkspace(WEB_BROWSER_STEP_CHANNEL, (_event, step: unknown) => {
      webBrowser.step(step);
    });
    handleWorkspace(WEB_BROWSER_NEW_TAB_CHANNEL, () => {
      webBrowser.newTab();
    });
    handleWorkspace(WEB_BROWSER_SELECT_TAB_CHANNEL, (_event, id: unknown) => {
      webBrowser.selectTab(id);
    });
    handleWorkspace(WEB_BROWSER_CLOSE_TAB_CHANNEL, (_event, id: unknown) => {
      webBrowser.closeTab(id);
    });
    handleWorkspace(WEB_BROWSER_GET_CHANNEL, () => webBrowser.state());
    // The chat reaches the tabs through the debugging port; the agent finds it in a file that follows the active tab.
    const endpoint = startBrowserEndpoint({
      browser: webBrowser,
      file: endpointPath(process.env, process.platform),
      userData: app.getPath('userData'),
      opened: browserChatPort,
    });
    const updateEndpoint = (): void => {
      endpoint?.setPaused(!workspaceOpen() || !browserChatSwitch.enabled());
    };
    updateEndpoint();
    browserChatSwitch.listen(updateEndpoint);
    app.once('will-quit', () => endpoint?.remove());
    handleWorkspace(BROWSER_CHAT_GET_CHANNEL, () => browserChatSwitch.enabled());
    handleWorkspace(BROWSER_CHAT_SET_CHANNEL, (_event, enabled: unknown) =>
      browserChatSwitch.set(enabled),
    );
    // The chat runs its browser tool with `npx`, found where the agent looks for it.
    handleWorkspace(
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
        readFirstReadCost: createFirstReadCostHandler({
          env: process.env,
          platform: process.platform,
        }),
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
          shownPage = '';
          webLinks.pause();
          traysShow.reset();
          settings.cancelMemoryCheck();
          chat.close();
          retirePhoneRenderer();
          mainWindow?.getChildWindows().forEach((child) => child.destroy());
          linkPanel.close();
          webBrowser.hide();
          webBrowser.closeAll();
          glasshouse.clearTabs();
          setGlasshouseShown(false);
        }
        if ((previous.state === 'unlocked') !== (next.state === 'unlocked')) {
          refreshMenu();
          updateEndpoint();
        }
        collectionTray?.setState(next.state);
      });
      vault = control;
      const lock = (): void => {
        if (!quitting && !closing) void control.run({ action: 'lock' });
      };
      const back = new Return();
      const leave = (why: Absence) => (): void => {
        back.left(why);
        lock();
      };
      powerMonitor.on('lock-screen', leave('screen'));
      powerMonitor.on('unlock-screen', () => back.returned('screen'));
      powerMonitor.on('suspend', leave('sleep'));
      powerMonitor.on('resume', () => back.returned('sleep'));
      powerMonitor.on('user-did-resign-active', leave('switched'));
      powerMonitor.on('user-did-become-active', () => back.returned('switched'));
      const setup = createDashboardSetupHandlers({ env: process.env, platform: process.platform });
      const screenOn = new ScreenOn({
        running: async () => {
          const answer = await setup.status();
          return answer.ok ? isRunning(answer.status.state) : null;
        },
        hold: () => powerSaveBlocker.start('prevent-display-sleep'),
        release: (id) => powerSaveBlocker.stop(id),
      });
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
      let seconds = 0;
      const timer = setInterval(() => {
        if (quitting || closing) {
          screenOn.stop();
          return;
        }
        if (idle()) lock();
        else if (back.look(control.current, powerMonitor.getSystemIdleTime()))
          void control.run({ action: 'unlock' });
        else void control.poll();
        seconds += 1;
        if (control.current.state !== 'unlocked' || seconds % 5 === 0)
          void screenOn.look(control.current);
      }, 1000);
      app.once('will-quit', () => {
        clearInterval(timer);
        screenOn.stop();
      });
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
    void updater.check();
    setInterval(() => {
      void updater.check();
    }, updateCheckEveryMs).unref();
    startTray();
    startupDone = true;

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
const installerEvent = squirrelEvent(process.platform, process.argv, process.execPath);
if (installerEvent !== null) {
  handleSquirrelEvent(installerEvent, process.execPath, () => app.quit());
} else if (!app.requestSingleInstanceLock()) {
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
