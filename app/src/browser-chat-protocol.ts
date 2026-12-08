/**
 * The switch that lets the chat use the Browser page, as the window sees it. The app keeps the
 * switch in its own data folder (see browser-chat-switch.ts); the window reads it and sets it
 * through these two channels, and a change takes effect when the app starts again.
 */
export interface BrowserChatApi {
  /** Whether the chat may use the Browser page: what was saved, `true` when nothing was. */
  readonly getBrowserChat: () => Promise<boolean>;
  /** Saves the switch; answers what is saved afterwards. Anything but `true` or `false` is refused. */
  readonly setBrowserChat: (enabled: boolean) => Promise<boolean>;
  /**
   * Whether `npx` is on this computer, where the agent looks for it. The chat runs its browser tool
   * with it; without it the chat has no Browser access.
   */
  readonly hasNpx: () => Promise<boolean>;
}

export const BROWSER_CHAT_GET_CHANNEL = 'browser-chat:get';
export const BROWSER_CHAT_SET_CHANNEL = 'browser-chat:set';
export const BROWSER_CHAT_NPX_CHANNEL = 'browser-chat:npx';
