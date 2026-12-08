import { app, desktopCapturer, ipcMain, screen, shell, systemPreferences } from 'electron';
import type { BrowserWindow, IpcMainEvent, IpcMainInvokeEvent, WebContents } from 'electron';
import * as native from '@constructor/proctor-native-checks';
import * as channels from './proctor';

/** Identity, not the media-origin allowlist, grants native privileges. Subframes are denied. */
export function authorizeProctor(
  event: IpcMainEvent | IpcMainInvokeEvent,
  contents: WebContents | null,
): void {
  if (
    contents === null ||
    contents.isDestroyed() ||
    event.sender.id !== contents.id ||
    event.senderFrame === null ||
    event.senderFrame !== contents.mainFrame
  ) {
    throw new Error('Native IPC requires the current Proctor main frame');
  }
}

export function registerProctorNative(
  contents: () => WebContents | null,
  host: () => BrowserWindow | null,
): void {
  const handle = (channel: string, action: (...args: unknown[]) => unknown): void => {
    ipcMain.handle(channel, (event, ...args: unknown[]) => {
      authorizeProctor(event, contents());
      return action(...args);
    });
  };
  const window = (): BrowserWindow => {
    const value = host();
    if (value === null || value.isDestroyed()) throw new Error('Proctor host is unavailable');
    return value;
  };
  const settings = async (pane: string): Promise<void> => {
    if (process.platform !== 'darwin')
      throw new Error('macOS privacy settings are unavailable on this platform');
    await shell.openExternal(`x-apple.systempreferences:com.apple.preference.security?${pane}`);
  };
  const hotkeyStub = (name: string): (() => void) => {
    let warned = false;
    return () => {
      if (!warned) {
        console.warn(`${name} is a stub: OS hotkey suppression is NOT implemented.`);
        warned = true;
      }
    };
  };
  handle(channels.PROCTOR_NATIVE_GET_OS_CHANNEL, () => process.platform);
  ipcMain.on(channels.PROCTOR_NATIVE_GET_OS_SYNC_CHANNEL, (event) => {
    // A denied sync call must reply rather than leave the renderer blocked.
    try {
      authorizeProctor(event, contents());
      event.returnValue = process.platform;
    } catch {
      event.returnValue = null;
    }
  });
  handle(channels.PROCTOR_NATIVE_GET_OS_ARCHITECTURE_CHANNEL, () => process.arch);
  handle(channels.PROCTOR_NATIVE_GET_DESKTOP_APP_VERSION_CHANNEL, () => app.getVersion());
  handle(channels.PROCTOR_NATIVE_GET_APP_TYPE_CHANNEL, () => 'simple');
  handle(
    channels.PROCTOR_NATIVE_IS_ONE_DISPLAY_CHANNEL,
    () => screen.getAllDisplays().length === 1,
  );
  handle(channels.PROCTOR_NATIVE_GET_SOURCES_FOR_DESKTOP_MEDIA_CHANNEL, () =>
    desktopCapturer.getSources({ types: ['screen', 'window'] }),
  );
  // CAPTURE_USER_DEFAULT controls our screenshot protection, not OS recording consent.
  // Linux has no corresponding Electron permission-status API; do not claim consent.
  handle(channels.PROCTOR_NATIVE_GET_SCREEN_RECORDING_PERMISSION_CHANNEL, () =>
    process.platform === 'linux' ? 'unknown' : systemPreferences.getMediaAccessStatus('screen'),
  );
  handle(channels.PROCTOR_NATIVE_OPEN_SCREEN_RECORDING_SETTINGS_CHANNEL, () =>
    settings('Privacy_ScreenCapture'),
  );
  handle(channels.PROCTOR_NATIVE_OPEN_ACCESSIBILITY_SETTINGS_CHANNEL, () =>
    settings('Privacy_Accessibility'),
  );
  handle(channels.PROCTOR_NATIVE_OPEN_PRIVACY_SETTINGS_CHANNEL, () => settings('Privacy'));
  handle(
    channels.PROCTOR_NATIVE_IS_ACCESSIBILITY_PERMISSIONS_GAINED_CHANNEL,
    () => process.platform === 'darwin' && systemPreferences.isTrustedAccessibilityClient(false),
  );
  handle(channels.PROCTOR_NATIVE_DETECT_VIRTUAL_ENVIRONMENT_CHANNEL, () =>
    native.detectVirtualEnvironment(),
  );
  handle(channels.PROCTOR_NATIVE_GET_USB_DEVICES_CHANNEL, () => native.getUsbDevices());
  handle(channels.PROCTOR_NATIVE_GET_FORBIDDEN_PROCESSES_CHANNEL, (names) => {
    if (!Array.isArray(names) || !names.every((name): name is string => typeof name === 'string')) {
      throw new TypeError('Expected process names');
    }
    return native.getForbiddenProcesses(names);
  });
  handle(channels.PROCTOR_NATIVE_KILL_PROCESSES_CHANNEL, (processes) => {
    if (
      !Array.isArray(processes) ||
      !processes.every(
        (value): value is [string, string] =>
          Array.isArray(value) &&
          value.length === 2 &&
          value.every((part) => typeof part === 'string'),
      )
    ) {
      throw new TypeError('Expected [pid, name] pairs');
    }
    return native.killProcesses(processes);
  });
  handle(channels.PROCTOR_NATIVE_DISABLE_HOTKEYS_CHANNEL, hotkeyStub('disableHotkeys'));
  handle(channels.PROCTOR_NATIVE_ENABLE_HOTKEYS_CHANNEL, hotkeyStub('enableHotkeys'));
  handle(channels.PROCTOR_NATIVE_APPLY_HIGH_SECURITY_SCREEN_FEATURES_CHANNEL, (level) => {
    const levels = [
      'normal',
      'floating',
      'torn-off-menu',
      'modal-panel',
      'main-menu',
      'status',
      'pop-up-menu',
      'screen-saver',
    ] as const;
    const selected = level ?? 'screen-saver';
    const valid = levels.find((value) => value === selected);
    if (valid === undefined) throw new TypeError('Invalid always-on-top level');
    const target = window();
    // The shared host includes Chat and Glasshouse: the entire app UI is kiosk-locked.
    target.setAlwaysOnTop(true, valid);
    target.setKiosk(true);
    return true;
  });
  handle(channels.PROCTOR_NATIVE_DISABLE_HIGH_SECURITY_SCREEN_FEATURES_CHANNEL, () => {
    const target = window();
    target.setKiosk(false);
    target.setAlwaysOnTop(false);
  });
  // Basic environment checks only. Kiosk does not provide full high-security parity,
  // especially while OS hotkey suppression remains unimplemented.
  handle(channels.PROCTOR_NATIVE_IS_SECURITY_LEVEL_SUPPORTED_CHANNEL, (level) => level === 'basic');
}
