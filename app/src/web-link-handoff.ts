import { webAddress } from './external';

/**
 * A web address that the system hands to the app, which macOS does for an app that is a web browser
 * (it declares `http` and `https` in its Info.plist) once the person has chosen it for a link or as
 * the default browser. The app never makes itself the default browser. The address opens in the
 * Browser page once the unlocked workspace is listening.
 */
export interface WebLinkHandoff {
  /** Takes what the system handed over; only a web address is kept, and nothing else is ever opened. */
  readonly receive: (raw: unknown) => void;
  /** The app is up: `open` gets every address that waited, and each one that comes after. */
  readonly ready: (open: (address: string) => void) => void;
  /** No page may open until the next workspace is ready. */
  readonly pause: () => void;
}

export function createWebLinkHandoff(onReceive?: () => void): WebLinkHandoff {
  const waiting: string[] = [];
  let open: ((address: string) => void) | null = null;
  return {
    receive: (raw) => {
      const address = webAddress(raw);
      if (address === null) {
        return;
      }
      onReceive?.();
      if (open === null) {
        waiting.push(address);
      } else {
        open(address);
      }
    },
    ready: (opener) => {
      open = opener;
      for (const address of waiting.splice(0)) {
        opener(address);
      }
    },
    pause: () => {
      open = null;
    },
  };
}

/** The first web address among the arguments of a launch (a second launch hands over its own on Windows and Linux). */
export function webAddressOfArguments(argv: readonly string[]): string | null {
  for (const argument of argv) {
    const address = webAddress(argument);
    if (address !== null) {
      return address;
    }
  }
  return null;
}
