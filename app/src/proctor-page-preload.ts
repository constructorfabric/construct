import { contextBridge, ipcRenderer } from 'electron';
import * as channels from './proctor';

// Sandbox-safe: all OS work stays in the main process. Unimplemented methods are absent.
contextBridge.exposeInMainWorld('ipcCommands3b6e3fb7', {
  getOS: () => ipcRenderer.invoke(channels.PROCTOR_NATIVE_GET_OS_CHANNEL),
  getOSSync: () => ipcRenderer.sendSync(channels.PROCTOR_NATIVE_GET_OS_SYNC_CHANNEL),
  getOSArchitecture: () => ipcRenderer.invoke(channels.PROCTOR_NATIVE_GET_OS_ARCHITECTURE_CHANNEL),
  getDesktopAppVersion: () =>
    ipcRenderer.invoke(channels.PROCTOR_NATIVE_GET_DESKTOP_APP_VERSION_CHANNEL),
  getAppType: () => ipcRenderer.invoke(channels.PROCTOR_NATIVE_GET_APP_TYPE_CHANNEL),
  isOneDisplay: () => ipcRenderer.invoke(channels.PROCTOR_NATIVE_IS_ONE_DISPLAY_CHANNEL),
  getSourcesForDesktopMedia: () =>
    ipcRenderer.invoke(channels.PROCTOR_NATIVE_GET_SOURCES_FOR_DESKTOP_MEDIA_CHANNEL),
  getScreenRecordingPermission: () =>
    ipcRenderer.invoke(channels.PROCTOR_NATIVE_GET_SCREEN_RECORDING_PERMISSION_CHANNEL),
  openScreenRecordingSettings: () =>
    ipcRenderer.invoke(channels.PROCTOR_NATIVE_OPEN_SCREEN_RECORDING_SETTINGS_CHANNEL),
  openAccessibilitySettings: () =>
    ipcRenderer.invoke(channels.PROCTOR_NATIVE_OPEN_ACCESSIBILITY_SETTINGS_CHANNEL),
  openPrivacySettings: () =>
    ipcRenderer.invoke(channels.PROCTOR_NATIVE_OPEN_PRIVACY_SETTINGS_CHANNEL),
  isAccessibilityPermissionsGained: () =>
    ipcRenderer.invoke(channels.PROCTOR_NATIVE_IS_ACCESSIBILITY_PERMISSIONS_GAINED_CHANNEL),
  detectVirtualEnvironment: () =>
    ipcRenderer.invoke(channels.PROCTOR_NATIVE_DETECT_VIRTUAL_ENVIRONMENT_CHANNEL),
  getForbiddenProcesses: (names: string[]) =>
    ipcRenderer.invoke(channels.PROCTOR_NATIVE_GET_FORBIDDEN_PROCESSES_CHANNEL, names),
  killProcesses: (processes: Array<[string, string]>) =>
    ipcRenderer.invoke(channels.PROCTOR_NATIVE_KILL_PROCESSES_CHANNEL, processes),
  getUsbDevices: () => ipcRenderer.invoke(channels.PROCTOR_NATIVE_GET_USB_DEVICES_CHANNEL),
  disableHotkeys: () => ipcRenderer.invoke(channels.PROCTOR_NATIVE_DISABLE_HOTKEYS_CHANNEL),
  enableHotkeys: () => ipcRenderer.invoke(channels.PROCTOR_NATIVE_ENABLE_HOTKEYS_CHANNEL),
  applyHighSecurityScreenFeatures: (alwaysOnTopLevel?: string) =>
    ipcRenderer.invoke(
      channels.PROCTOR_NATIVE_APPLY_HIGH_SECURITY_SCREEN_FEATURES_CHANNEL,
      alwaysOnTopLevel,
    ),
  disableHighSecurityScreenFeatures: () =>
    ipcRenderer.invoke(channels.PROCTOR_NATIVE_DISABLE_HIGH_SECURITY_SCREEN_FEATURES_CHANNEL),
  isSecurityLevelSupported: (level: string) =>
    ipcRenderer.invoke(channels.PROCTOR_NATIVE_IS_SECURITY_LEVEL_SUPPORTED_CHANNEL, level),
});
