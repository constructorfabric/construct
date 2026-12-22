import type { MenuItemConstructorOptions } from 'electron';
import { t } from './translation';

const SEND_FEEDBACK_ITEM = 'send-feedback';
const CHECK_UPDATES_ITEM = 'check-for-updates';

/**
 * The app's menu bar. On macOS the app's own menu carries Send Feedback; elsewhere it is in Help.
 * The item is off while `feedbackEnabled` is false: the Glasshouse page does not open windows.
 */
export function appMenuTemplate(options: {
  readonly platform: string;
  readonly appName: string;
  readonly feedbackEnabled: boolean;
  readonly sendFeedback: () => void;
  /** Null when the build has no update address: the item is left out. */
  readonly checkForUpdates: (() => void) | null;
}): MenuItemConstructorOptions[] {
  const feedback: MenuItemConstructorOptions = {
    id: SEND_FEEDBACK_ITEM,
    label: t('Feedback.MenuItem'),
    enabled: options.feedbackEnabled,
    click: options.sendFeedback,
  };
  const updates: MenuItemConstructorOptions[] =
    options.checkForUpdates === null
      ? []
      : [{ id: CHECK_UPDATES_ITEM, label: t('Update.MenuItem'), click: options.checkForUpdates }];
  if (options.platform === 'darwin') {
    return [
      {
        label: options.appName,
        submenu: [
          { role: 'about', label: t('Menu.About', { name: options.appName }) },
          ...updates,
          { type: 'separator' },
          feedback,
          { type: 'separator' },
          { role: 'services' },
          { type: 'separator' },
          { role: 'hide', label: t('Menu.Hide', { name: options.appName }) },
          { role: 'hideOthers' },
          { role: 'unhide' },
          { type: 'separator' },
          { role: 'quit', label: t('Menu.Quit', { name: options.appName }) },
        ],
      },
      { role: 'fileMenu' },
      { role: 'editMenu' },
      { role: 'viewMenu' },
      { role: 'windowMenu' },
    ];
  }
  return [
    { role: 'fileMenu' },
    { role: 'editMenu' },
    { role: 'viewMenu' },
    { role: 'windowMenu' },
    { role: 'help', submenu: [feedback, ...updates] },
  ];
}
