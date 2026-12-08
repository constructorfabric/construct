import { dialog } from 'electron';
import type { BrowserWindow, WebAuthnAccount, WebContents } from 'electron';
import { isRecord } from './agent-json';
import { systemPasskeysActive } from './native-passkeys';
import { bridgePage } from './passkey-bridge';
import type { PasskeyBridge } from './passkey-bridge';
import { t } from './translation';

/**
 * Passkeys and security keys (WebAuthn) in the web page of the app.
 *
 * Electron answers a page's `navigator.credentials` call with a security key plugged in by USB, and
 * with nothing else: no Touch ID (it needs an app signed with a team's keychain group), no passkey
 * of the system (the site must name the app in its apple-app-site-association file, which
 * Microsoft's does not), no phone by QR code (the hybrid transport is not wired up) and no PIN
 * entry for a key that asks for one. For such a request Chromium shows nothing and waits three
 * minutes or more, so a sign-in page seems to do nothing. The panel therefore does two things: it
 * lets the person choose the account of a passkey held on a security key (without an answer to
 * that, Electron cancels the request), and for as long as a request waits it says what this
 * window cannot do and offers the system browser, which can.
 *
 * A build signed for it does better (native-passkeys.ts): Touch ID passkeys work, and the system's
 * passkeys too once Apple has granted the app the browser entitlement: then a request for a public key
 * goes to macOS's own sheet through the bridge of passkey-bridge.ts, which wraps the calls below, so
 * the notice never sees it. A request that the bridge hands back (a conditional one, say) reaches the
 * page's own WebAuthn, and the notice, as before. With Touch ID alone the notice stays: a request for a
 * passkey that Touch ID has none of still waits with nothing on the screen. Every other build is as
 * described above.
 */

/** The name under which the page's script reports to the main process; the script takes it off the page. */
export const PASSKEY_BINDING = 'constructPasskeyRequest';

/** What the script reports: a request was made, and the last one that waited has ended. */
export const PASSKEY_ASKED = 'asked';
export const PASSKEY_SETTLED = 'settled';

/**
 * Runs in every document before its own scripts, in the page's own world. It takes the reporting
 * function off the page, then wraps `navigator.credentials.get` and `create` so that a request for
 * a public key credential is reported while it waits. A conditional request (the browser's
 * autofill) is not: it shows nothing and waits for the person to pick an account on purpose.
 * The wrapper passes the arguments, the result and the error on as they are.
 */
export const passkeyScript = `(() => {
  const report = globalThis.${PASSKEY_BINDING};
  const container = globalThis.CredentialsContainer;
  if (typeof report !== 'function' || typeof container !== 'function') {
    return;
  }
  delete globalThis.${PASSKEY_BINDING};
  let waiting = 0;
  const settle = () => {
    waiting -= 1;
    if (waiting === 0) {
      report('${PASSKEY_SETTLED}');
    }
  };
  for (const name of ['get', 'create']) {
    const original = container.prototype[name];
    if (typeof original !== 'function') {
      continue;
    }
    const watched = {
      [name](...args) {
        const request = Reflect.apply(original, this, args);
        try {
          const options = args[0];
          if (options?.publicKey && options.mediation !== 'conditional') {
            waiting += 1;
            if (waiting === 1) {
              report('${PASSKEY_ASKED}');
            }
            request.then(settle, settle);
          }
        } catch {
          // Reporting never changes what the page gets.
        }
        return request;
      },
    }[name];
    Object.defineProperty(container.prototype, name, {
      ...Object.getOwnPropertyDescriptor(container.prototype, name),
      value: watched,
    });
  }
})();`;

/**
 * Tells `onWaiting` when a request of the page for a passkey or a security key starts waiting and
 * when it is over. It listens through the page's DevTools protocol, which needs no preload and
 * leaves the page without a bridge to the app; where another debugger already is, it says nothing.
 * A navigation of the page to another document ends the wait, and the caller does that part.
 */
export function watchPasskeyRequests(
  contents: WebContents,
  onWaiting: (waiting: boolean) => void,
): void {
  const session = contents.debugger;
  try {
    session.attach('1.3');
  } catch {
    return;
  }
  // The bridge to the passkeys of the system lives on the same session; it is made once the commands below
  // are sent, so that its script wraps the notice's.
  let bridge: PasskeyBridge | null = null;
  session.on('message', (_event, method: string, params: unknown) => {
    if (bridge?.handleMessage(method, params)) {
      return;
    }
    if (
      method !== 'Runtime.bindingCalled' ||
      !isRecord(params) ||
      params.name !== PASSKEY_BINDING
    ) {
      return;
    }
    if (params.payload === PASSKEY_ASKED) {
      // Where the sheet of macOS takes every request, "this window cannot" would be untrue.
      if (!systemPasskeysActive()) {
        onWaiting(true);
      }
    } else if (params.payload === PASSKEY_SETTLED) {
      onWaiting(false);
    }
  });
  // Sent together, so that they are in place before the first document the page loads has run: the
  // session answers in order, and the page needs the domains on, the binding and the script.
  // `Runtime.enable` stays: without it the binding exists in the first document only, none of the
  // later ones has it (checked on Electron 45), and the notice would go with the first navigation.
  void Promise.all([
    session.sendCommand('Page.enable'),
    session.sendCommand('Runtime.enable'),
    session.sendCommand('Runtime.addBinding', { name: PASSKEY_BINDING }),
    session.sendCommand('Page.addScriptToEvaluateOnNewDocument', {
      source: passkeyScript,
      runImmediately: true,
    }),
  ]).catch(() => {
    // A page that cannot be watched is shown as before, without the sentence about passkeys.
  });
  // The session ends with the page, or when another debugger takes the page over.
  bridge = bridgePage(contents, session, (callback) => {
    session.on('detach', callback);
  });
}

/** How an account of a passkey is shown to the person who chooses one. */
export function accountLabel(account: Pick<WebAuthnAccount, 'name' | 'displayName'>): string {
  const name = account.name ?? '';
  const displayName = account.displayName ?? '';
  if (name !== '' && displayName !== '' && name !== displayName) {
    return `${displayName} (${name})`;
  }
  return name || displayName || t('LinkPanel.Passkey.NoName');
}

/**
 * Asks which account of a passkey the page is signed in with; `undefined` when the person cancels
 * or the window is gone, which ends the request with a `NotAllowedError`. A page never picks the
 * account itself, so it cannot sign in as someone else's key holds without the person seeing it.
 */
export async function chooseAccount(
  window: BrowserWindow | null,
  details: { readonly relyingPartyId: string; readonly accounts: readonly WebAuthnAccount[] },
): Promise<string | undefined> {
  if (window === null || window.isDestroyed()) {
    return undefined;
  }
  const { response } = await dialog.showMessageBox(window, {
    type: 'question',
    message: t('LinkPanel.Passkey.Choose', { site: details.relyingPartyId }),
    buttons: [...details.accounts.map(accountLabel), t('LinkPanel.Passkey.Cancel')],
    // The last button is Cancel; the first account is the one Return picks.
    defaultId: 0,
    cancelId: details.accounts.length,
    noLink: true,
  });
  return details.accounts[response]?.credentialId;
}
