import { Menu, nativeImage, Tray } from 'electron';
import type { MenuItemConstructorOptions, NativeImage } from 'electron';
import onTemplate from '../assets/tray/onTemplate.png?inline';
import onTemplate2x from '../assets/tray/onTemplate@2x.png?inline';
import pausedTemplate from '../assets/tray/pausedTemplate.png?inline';
import pausedTemplate2x from '../assets/tray/pausedTemplate@2x.png?inline';
import onColour from '../assets/tray/on.png?inline';
import onColour2x from '../assets/tray/on@2x.png?inline';
import pausedColour from '../assets/tray/paused.png?inline';
import pausedColour2x from '../assets/tray/paused@2x.png?inline';
import { TrayModel } from './collection-tray';
import { startPoller } from './status-poller';
import type { TrayAction, TrayItem, TrayModelDeps, TrayView } from './collection-tray';

/** How often the icon asks the agent, so a change made elsewhere (an erasure, say) shows. */
const refreshMs = 5000;

function icon(x1: string, x2: string, template: boolean): NativeImage {
  const image = nativeImage.createEmpty();
  image.addRepresentation({ scaleFactor: 1, dataURL: x1 });
  image.addRepresentation({ scaleFactor: 2, dataURL: x2 });
  image.setTemplateImage(template);
  return image;
}

/**
 * The menu bar icon (the tray on Linux and Windows), with a menu that pauses and resumes all
 * collection. macOS draws the black template icons in the colours of its menu bar; elsewhere the
 * bar may be light or dark, so the icons are blue.
 */
export function startCollectionTray(
  platform: NodeJS.Platform,
  deps: Omit<TrayModelDeps, 'render' | 'readStatus' | 'readSetup' | 'readToday'> & {
    /** Opens the window and brings it to the front. */
    readonly open: () => void;
    /** Opens the window at the first-start question, where what to collect is chosen. */
    readonly choose: () => void;
    readonly quit: () => void;
  },
): { readonly model: TrayModel; readonly stop: () => void } {
  const mac = platform === 'darwin';
  const icons = {
    on: mac ? icon(onTemplate, onTemplate2x, true) : icon(onColour, onColour2x, false),
    paused: mac
      ? icon(pausedTemplate, pausedTemplate2x, true)
      : icon(pausedColour, pausedColour2x, false),
  };
  const tray = new Tray(icons.paused);
  const run = (action: TrayAction): void => {
    switch (action) {
      case 'pause-hour':
        void model.pause('hour');
        return;
      case 'pause-tomorrow':
        void model.pause('tomorrow');
        return;
      case 'pause':
        void model.pause('indefinitely');
        return;
      case 'resume':
        void model.resume();
        return;
      case 'quit':
        deps.quit();
        return;
      case 'choose':
        deps.choose();
        return;
      case 'open':
      case 'open-status':
      case 'open-settings':
      case 'open-tracker':
      case 'allow-accessibility':
      case 'allow-automation':
      case 'allow-screen_recording':
      case 'allow-input_monitoring':
        deps.open();
        return;
    }
  };
  const menu = (items: readonly TrayItem[]): MenuItemConstructorOptions[] =>
    items.map((item): MenuItemConstructorOptions => {
      switch (item.kind) {
        case 'separator':
          return { type: 'separator' };
        case 'text':
          return { label: item.label, enabled: false };
        case 'action':
          return { label: item.label, enabled: item.enabled, click: () => run(item.action) };
        case 'submenu':
          return { label: item.label, submenu: menu(item.items) };
      }
    });
  const render = (view: TrayView): void => {
    tray.setImage(view.paused ? icons.paused : icons.on);
    tray.setToolTip(view.tooltip);
    tray.setContextMenu(Menu.buildFromTemplate(menu(view.items)));
  };
  // Task 8 wires the reads of the status, the setup and today; until then they say nothing is wrong.
  const model = new TrayModel({
    ...deps,
    render,
    readStatus: () =>
      Promise.resolve({ state: 'running', version: '', pid: 0, startAtLogin: 'unknown' }),
    readSetup: () => Promise.resolve({ ok: false, error: '' }),
    readToday: () => Promise.resolve(null),
  });
  const poller = startPoller(
    () => model.refresh(),
    () => undefined,
    refreshMs,
  );
  return {
    model,
    stop: () => {
      poller.stop();
      tray.destroy();
    },
  };
}
