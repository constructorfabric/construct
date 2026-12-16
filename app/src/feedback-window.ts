import { BrowserWindow } from 'electron';
import { appWebPreferences, loadAppPage, lockNavigation } from './app-window';
import { FEEDBACK_HASH } from './feedback-protocol';
import { t } from './translation';

let feedbackWindow: BrowserWindow | null = null;

/**
 * Opens the feedback window, or brings the open one up. It is a window of its own, modal to the
 * app's window: the web pages the app draws above its window would cover anything inside it.
 * Its page is the app's page with `#feedback`, which shows the form.
 */
export function openFeedbackWindow(parent: BrowserWindow | null): void {
  if (feedbackWindow !== null && !feedbackWindow.isDestroyed()) {
    feedbackWindow.focus();
    return;
  }
  const modalTo = parent !== null && !parent.isDestroyed() ? parent : undefined;
  const window = new BrowserWindow({
    width: 460,
    height: 540,
    title: t('Feedback.Title'),
    parent: modalTo,
    modal: modalTo !== undefined,
    resizable: false,
    minimizable: false,
    maximizable: false,
    fullscreenable: false,
    webPreferences: appWebPreferences,
  });
  feedbackWindow = window;
  window.setMenuBarVisibility(false);
  lockNavigation(window);
  window.on('closed', () => {
    feedbackWindow = null;
  });
  loadAppPage(window, FEEDBACK_HASH);
}
