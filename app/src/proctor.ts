import { typedAddress } from './glasshouse';
import type { BlockedAction, Bounds, GlasshouseProblem, GoResult, ScreenshotMode } from './glasshouse';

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
  readonly canGoBack: boolean;
  readonly canGoForward: boolean;
  /** `true` when nothing has been opened yet: no deep link, no manual address. */
  readonly noStartAddress: boolean;
  readonly problem: GlasshouseProblem | null;
  readonly screenshot: ScreenshotMode;
  readonly waiting: boolean;
  readonly blocked: BlockedAction | null;
}

export interface ProctorApi {
  readonly showProctor: (bounds: Bounds) => Promise<ProctorState>;
  readonly hideProctor: () => Promise<void>;
  readonly goProctor: (address: string) => Promise<GoResult>;
  readonly stepProctor: (step: 'back' | 'forward' | 'reload' | 'continue') => Promise<void>;
  readonly onProctorState: (listener: (state: ProctorState) => void) => () => void;
  readonly onProctorRequested: (listener: () => void) => () => void;
}

export const PROCTOR_SHOW_CHANNEL = 'proctor:show';
export const PROCTOR_HIDE_CHANNEL = 'proctor:hide';
export const PROCTOR_GO_CHANNEL = 'proctor:go';
export const PROCTOR_STEP_CHANNEL = 'proctor:step';
export const PROCTOR_STATE_CHANNEL = 'proctor:state';
export const PROCTOR_REQUESTED_CHANNEL = 'proctor:requested';
export const PROCTOR_TAKE_REQUEST_CHANNEL = 'proctor:take-request';

/** The environment variable with the address the page opens on its own, if any. Empty, and it opens none. */
export const PROCTOR_START_ADDRESS_VARIABLE = 'CONSTRUCT_PROCTOR_URL';

/** The session of the page: its own storage, kept on disk, apart from Glasshouse's and the app's. */
export const PROCTOR_PARTITION = 'persist:proctor';

/**
 * The start address: the environment's, when it is a web address. `null` when it is unset or not
 * one, which leaves the page empty until a deep link or the person's own address opens it.
 */
export function proctorStartAddress(env: Readonly<Record<string, string | undefined>>): string | null {
  return typedAddress(env[PROCTOR_START_ADDRESS_VARIABLE]);
}
