/**
 * Where the app's update stands. `off`: the build has no update address, and nothing is shown.
 * `available`: a newer version is out, and this app cannot install it itself.
 */
export type UpdateState =
  | { readonly kind: 'off' }
  | { readonly kind: 'idle' }
  | { readonly kind: 'checking' }
  | { readonly kind: 'current' }
  | { readonly kind: 'available'; readonly version: string }
  | { readonly kind: 'downloading'; readonly version: string }
  | { readonly kind: 'ready'; readonly version: string }
  | { readonly kind: 'failed'; readonly reason: string };

export interface AppUpdateApi {
  readonly getUpdateState: () => Promise<UpdateState>;
  /** Looks for a newer version; on a Mac it is downloaded at once. */
  readonly checkForUpdate: () => Promise<void>;
  /** Quits, puts the downloaded version in place and starts it. */
  readonly installUpdate: () => Promise<void>;
  /** Calls `listener` with each new state. Returns what stops the calls. */
  readonly onUpdateState: (listener: (state: UpdateState) => void) => () => void;
}

export const UPDATE_STATE_CHANNEL = 'update:state';
export const UPDATE_CHECK_CHANNEL = 'update:check';
export const UPDATE_INSTALL_CHANNEL = 'update:install';
export const UPDATE_CHANGED_CHANNEL = 'update:changed';
