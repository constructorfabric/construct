import type { MenuItemConstructorOptions } from 'electron';
import { t } from './translation';

const SEND_FEEDBACK_ITEM = 'send-feedback';

/**
 * The app's menu bar. On macOS the app's own menu carries Send Feedback; elsewhere it is in Help.
 * The item is off while `feedbackEnabled` is false: the Glasshouse page does not open windows.
 */
export function appMenuTemplate(options: {
  readonly platform: string;
  readonly appName: string;
  readonly feedbackEnabled: boolean;
  readonly sendFeedback: () => void;
}): MenuItemConstructorOptions[] {
  const feedback: MenuItemConstructorOptions = {
    id: SEND_FEEDBACK_ITEM,
    label: t('Feedback.MenuItem'),
    enabled: options.feedbackEnabled,
    click: options.sendFeedback,
  };
  if (options.platform === 'darwin') {
    return [
      {
        label: options.appName,
        submenu: [
          { role: 'about' },
          { type: 'separator' },
          feedback,
          { type: 'separator' },
          { role: 'services' },
          { type: 'separator' },
          { role: 'hide' },
          { role: 'hideOthers' },
          { role: 'unhide' },
          { type: 'separator' },
          { role: 'quit' },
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
    { role: 'help', submenu: [feedback] },
  ];
}
