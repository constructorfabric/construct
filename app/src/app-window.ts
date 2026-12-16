import path from 'node:path';
import type { BrowserWindow, BrowserWindowConstructorOptions } from 'electron';

/** The page of every window of the app: sandboxed, with no Node, and the one preload. */
export const appWebPreferences: NonNullable<BrowserWindowConstructorOptions['webPreferences']> = {
  preload: path.join(__dirname, 'preload.cjs'),
  contextIsolation: true,
  nodeIntegration: false,
  sandbox: true,
};

/** A window of the app opens no window and goes to no other address. */
export function lockNavigation(window: BrowserWindow): void {
  window.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  window.webContents.on('will-navigate', (event) => {
    event.preventDefault();
  });
}

/** Loads the app's page into the window; `hash` picks the page that shows (`#feedback`). */
export function loadAppPage(window: BrowserWindow, hash?: string): void {
  if (MAIN_WINDOW_VITE_DEV_SERVER_URL) {
    void window.loadURL(
      hash === undefined
        ? MAIN_WINDOW_VITE_DEV_SERVER_URL
        : `${MAIN_WINDOW_VITE_DEV_SERVER_URL}#${hash}`,
    );
  } else {
    void window.loadFile(path.join(__dirname, `../renderer/${MAIN_WINDOW_VITE_NAME}/index.html`), {
      hash,
    });
  }
}
