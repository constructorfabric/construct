import type { BlockedAction, Bounds, GlasshouseProblem, ScreenshotMode } from './glasshouse';

/**
 * What the Proctor page and the main process say to each other. The page itself works exactly
 * like Glasshouse's (`glasshouse.ts`, `glasshouse-view.ts`, `glasshouse-trust.ts`): restricted by
 * default, with the camera, the microphone and a share of the screen only for a trusted origin.
 * What is different is where the person reaches it (its own entry in the side menu, not
 * Glasshouse's) and how a link starts it (`construct://proctor?url=<address>`, not
 * `construct://glasshouse?url=<address>`), so the two keep separate state, history and deep link.
 */

export interface ProctorState {
  readonly address: string;
  readonly loading: boolean;
  readonly problem: GlasshouseProblem | null;
  readonly screenshot: ScreenshotMode;
  readonly blocked: BlockedAction | null;
}

export interface ProctorApi {
  readonly showProctor: (bounds: Bounds) => Promise<ProctorState>;
  readonly hideProctor: () => Promise<void>;
  readonly stepProctor: (step: 'reload') => Promise<void>;
  readonly onProctorState: (listener: (state: ProctorState) => void) => () => void;
  readonly onProctorRequested: (listener: () => void) => () => void;
}

export const PROCTOR_SHOW_CHANNEL = 'proctor:show';
export const PROCTOR_HIDE_CHANNEL = 'proctor:hide';
export const PROCTOR_STEP_CHANNEL = 'proctor:step';
export const PROCTOR_STATE_CHANNEL = 'proctor:state';
export const PROCTOR_REQUESTED_CHANNEL = 'proctor:requested';
export const PROCTOR_TAKE_REQUEST_CHANNEL = 'proctor:take-request';

/** Separate persistent storage for the exam page. */
export const PROCTOR_PARTITION = 'persist:proctor';
export const PROCTOR_NATIVE_GET_OS_CHANNEL = 'proctor:native:getOS';
export const PROCTOR_NATIVE_GET_OS_SYNC_CHANNEL = 'proctor:native:getOSSync';
export const PROCTOR_NATIVE_GET_OS_ARCHITECTURE_CHANNEL = 'proctor:native:getOSArchitecture';
export const PROCTOR_NATIVE_GET_DESKTOP_APP_VERSION_CHANNEL = 'proctor:native:getDesktopAppVersion';
export const PROCTOR_NATIVE_GET_APP_TYPE_CHANNEL = 'proctor:native:getAppType';
export const PROCTOR_NATIVE_IS_ONE_DISPLAY_CHANNEL = 'proctor:native:isOneDisplay';
export const PROCTOR_NATIVE_GET_SOURCES_FOR_DESKTOP_MEDIA_CHANNEL =
  'proctor:native:getSourcesForDesktopMedia';
export const PROCTOR_NATIVE_GET_SCREEN_RECORDING_PERMISSION_CHANNEL =
  'proctor:native:getScreenRecordingPermission';
export const PROCTOR_NATIVE_OPEN_SCREEN_RECORDING_SETTINGS_CHANNEL =
  'proctor:native:openScreenRecordingSettings';
export const PROCTOR_NATIVE_OPEN_ACCESSIBILITY_SETTINGS_CHANNEL =
  'proctor:native:openAccessibilitySettings';
export const PROCTOR_NATIVE_OPEN_PRIVACY_SETTINGS_CHANNEL = 'proctor:native:openPrivacySettings';
export const PROCTOR_NATIVE_IS_ACCESSIBILITY_PERMISSIONS_GAINED_CHANNEL =
  'proctor:native:isAccessibilityPermissionsGained';
export const PROCTOR_NATIVE_DETECT_VIRTUAL_ENVIRONMENT_CHANNEL =
  'proctor:native:detectVirtualEnvironment';
export const PROCTOR_NATIVE_GET_FORBIDDEN_PROCESSES_CHANNEL =
  'proctor:native:getForbiddenProcesses';
export const PROCTOR_NATIVE_KILL_PROCESSES_CHANNEL = 'proctor:native:killProcesses';
export const PROCTOR_NATIVE_GET_USB_DEVICES_CHANNEL = 'proctor:native:getUsbDevices';
export const PROCTOR_NATIVE_DISABLE_HOTKEYS_CHANNEL = 'proctor:native:disableHotkeys';
export const PROCTOR_NATIVE_ENABLE_HOTKEYS_CHANNEL = 'proctor:native:enableHotkeys';
export const PROCTOR_NATIVE_APPLY_HIGH_SECURITY_SCREEN_FEATURES_CHANNEL =
  'proctor:native:applyHighSecurityScreenFeatures';
export const PROCTOR_NATIVE_DISABLE_HIGH_SECURITY_SCREEN_FEATURES_CHANNEL =
  'proctor:native:disableHighSecurityScreenFeatures';
export const PROCTOR_NATIVE_IS_SECURITY_LEVEL_SUPPORTED_CHANNEL =
  'proctor:native:isSecurityLevelSupported';
