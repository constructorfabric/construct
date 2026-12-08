import { beforeEach, expect, it, vi } from 'vitest';
import type { BrowserWindow, IpcMainInvokeEvent, WebContents } from 'electron';

const mocks = vi.hoisted(() => ({
  handlers: new Map<string, (...args: unknown[]) => unknown>(),
  sync: new Map<string, (...args: unknown[]) => unknown>(),
  usb: vi.fn(),
  kill: vi.fn(),
  forbidden: vi.fn(),
}));
vi.mock('electron', () => ({
  ipcMain: {
    handle: (name: string, handler: (...args: unknown[]) => unknown) =>
      mocks.handlers.set(name, handler),
    on: (name: string, handler: (...args: unknown[]) => unknown) => mocks.sync.set(name, handler),
  },
  app: { getVersion: () => '1.2.3' },
  screen: { getAllDisplays: () => [{}] },
  desktopCapturer: { getSources: vi.fn() },
  shell: { openExternal: vi.fn() },
  systemPreferences: {},
}));
vi.mock('@constructor/proctor-native-checks', () => ({
  getUsbDevices: mocks.usb,
  killProcesses: mocks.kill,
  getForbiddenProcesses: mocks.forbidden,
  detectVirtualEnvironment: vi.fn(),
}));
import { registerProctorNative } from '../src/proctor-native';
import * as channels from '../src/proctor';

const frame = {};
const page = { id: 42, isDestroyed: () => false, mainFrame: frame } as WebContents;
const event = { sender: page, senderFrame: frame } as IpcMainInvokeEvent;
const host = { isDestroyed: () => false, setKiosk: vi.fn(), setAlwaysOnTop: vi.fn() };
let current: WebContents | null;
beforeEach(() => {
  vi.clearAllMocks();
  mocks.handlers.clear();
  mocks.sync.clear();
  current = page;
  registerProctorNative(
    () => current,
    () => host as unknown as BrowserWindow,
  );
});

it('rejects other contents, child frames, missing frames and stale pages on every async channel', () => {
  for (const handler of mocks.handlers.values()) {
    for (const bad of [
      { sender: { id: 99 }, senderFrame: frame },
      { sender: page, senderFrame: {} },
      { sender: page, senderFrame: null },
    ])
      expect(() => handler(bad)).toThrow('current Proctor main frame');
    current = null;
    expect(() => handler(event)).toThrow();
    current = { ...page, isDestroyed: () => true } as WebContents;
    expect(() => handler(event)).toThrow();
    current = page;
  }
  expect(mocks.kill).not.toHaveBeenCalled();
  expect(mocks.usb).not.toHaveBeenCalled();
  expect(host.setKiosk).not.toHaveBeenCalled();
});

it('authorizes sync OS requests and replies safely to rejected callers', () => {
  const handler = mocks.sync.get(channels.PROCTOR_NATIVE_GET_OS_SYNC_CHANNEL)!;
  const allowed = { ...event, returnValue: undefined };
  handler(allowed);
  expect(allowed.returnValue).toBe(process.platform);
  const denied = { ...event, senderFrame: {}, returnValue: undefined };
  handler(denied);
  expect(denied.returnValue).toBeNull();
});

it('delegates valid tuples and refuses malformed process requests', () => {
  const kill = mocks.handlers.get(channels.PROCTOR_NATIVE_KILL_PROCESSES_CHANNEL)!;
  const tuples = [['123', 'example']];
  kill(event, tuples);
  expect(mocks.kill).toHaveBeenCalledWith(tuples);
  expect(() => kill(event, [['123', 7]])).toThrow(TypeError);
  mocks.handlers.get(channels.PROCTOR_NATIVE_GET_USB_DEVICES_CHANNEL)!(event);
  expect(mocks.usb).toHaveBeenCalledOnce();
});

it('locks and unlocks the shared host, but advertises only basic support', () => {
  const apply = mocks.handlers.get(
    channels.PROCTOR_NATIVE_APPLY_HIGH_SECURITY_SCREEN_FEATURES_CHANNEL,
  )!;
  expect(apply(event)).toBe(true);
  expect(host.setKiosk).toHaveBeenCalledWith(true);
  expect(host.setAlwaysOnTop).toHaveBeenCalledWith(true, 'screen-saver');
  expect(() => apply(event, 'invalid')).toThrow(TypeError);
  mocks.handlers.get(channels.PROCTOR_NATIVE_DISABLE_HIGH_SECURITY_SCREEN_FEATURES_CHANNEL)!(event);
  expect(host.setKiosk).toHaveBeenLastCalledWith(false);
  expect(host.setAlwaysOnTop).toHaveBeenLastCalledWith(false);
  const supported = mocks.handlers.get(
    channels.PROCTOR_NATIVE_IS_SECURITY_LEVEL_SUPPORTED_CHANNEL,
  )!;
  expect(supported(event, 'basic')).toBe(true);
  for (const level of ['high', 'unknown', undefined]) expect(supported(event, level)).toBe(false);
});

it('warns once per hotkey stub without advertising suppression', () => {
  const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
  for (const channel of [
    channels.PROCTOR_NATIVE_DISABLE_HOTKEYS_CHANNEL,
    channels.PROCTOR_NATIVE_ENABLE_HOTKEYS_CHANNEL,
  ]) {
    mocks.handlers.get(channel)!(event);
    mocks.handlers.get(channel)!(event);
  }
  expect(warn).toHaveBeenCalledTimes(2);
  warn.mockRestore();
});
