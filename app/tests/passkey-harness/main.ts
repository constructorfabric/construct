import { app, BrowserWindow } from 'electron';
import { BrowserPasskeys } from '../../src/browser-passkeys';
import type { NativeStatus } from '../../src/browser-passkeys';
import { watchPasskeyRequests } from '../../src/passkey';
import { useBrowserPasskeys } from '../../src/passkey-bridge';
import { SoftwareAuthenticator } from './software-authenticator';

/**
 * The main process of a small Electron app for the passkey specs (native-passkeys.spec.ts), built with Vite from
 * the real files of the app: a hidden window with one page, the passkey notice and the bridge to the system's
 * passkeys installed on it as the app installs them, and a software authenticator in the place of the native
 * module. The page is the address in `HARNESS_URL`; `HARNESS_ENTITLED=0` makes the module say the process has no
 * entitlement, as an unsigned build does, and `HARNESS_FRONT=0` makes the page one that is not in front.
 *
 * What the spec reads and sets in this process, by `app.evaluate`, is `globalThis.passkeyHarness`.
 */

const status: NativeStatus = {
  platformApi: true,
  securityKeyApi: true,
  entitled: process.env.HARNESS_ENTITLED !== '0',
  authorization: process.env.HARNESS_ENTITLED === '0' ? 'unavailable' : 'authorized',
};
const authenticator = new SoftwareAuthenticator(status);
/** What the notice was told: true when a request started waiting, false when the last one ended. */
const waiting: boolean[] = [];

interface PasskeyHarness {
  readonly authenticator: SoftwareAuthenticator;
  readonly waiting: boolean[];
}
declare global {
  var passkeyHarness: PasskeyHarness;
}
globalThis.passkeyHarness = { authenticator, waiting };

app.dock?.hide();
// A test owns the process: nothing here may keep it alive when the window is gone.
app.on('window-all-closed', () => {
  app.quit();
});

void app.whenReady().then(async () => {
  const window = new BrowserWindow({
    show: false,
    webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false },
  });
  watchPasskeyRequests(window.webContents, (on) => {
    waiting.push(on);
  });
  useBrowserPasskeys(
    new BrowserPasskeys(authenticator, {
      windowHandle: () => (window.isDestroyed() ? null : window.getNativeWindowHandle()),
      mayAsk: () => process.env.HARNESS_FRONT !== '0',
    }),
  );
  await window.loadURL(process.env.HARNESS_URL ?? 'about:blank');
});
