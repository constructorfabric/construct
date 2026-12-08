import { rmSync } from 'node:fs';
import { TEST_RUN_VARIABLE } from './agent-service';
import { EndpointFile, portAnswers, readActivePort, waitForEndpoint } from './browser-endpoint';
import type { ActiveTab, EndpointWait } from './browser-endpoint';

/**
 * Lets the chat read and drive the tabs of the Browser page without a tool of the app's own: the
 * app opens Chromium's debugging port on the loopback address (a random one), and tells the agent
 * where it is in a small file (see browser-endpoint.ts). The agent hands that port to an existing
 * browser tool (chrome-devtools-mcp) that the chat's Claude Code runs. The person's switch
 * (browser-chat-switch.ts) is read at the start of the app, because the port is opened then or
 * not at all.
 *
 * The one security fact: a debugging port is reached by any program on this computer, and it
 * controls every page of the app, its own window included. The person accepted that for now.
 */

/** Set to `1` to have a test run open the port too: a test run does not, otherwise. */
export const TEST_PORT_VARIABLE = 'CONSTRUCT_BROWSER_CHAT';

/** What `app.commandLine` offers that the port needs. */
export interface PortSwitches {
  readonly appendSwitch: (name: string, value?: string) => void;
  readonly hasSwitch: (name: string) => boolean;
}

/**
 * Asks Chromium for a debugging port on the loopback address, any free one, when the person has the
 * chat's use of the Browser on. Call it before the app is ready. A port that was asked for on the
 * command line stays as it was asked for. There is no port where the agent does not run
 * (Windows), as nothing would tell the agent where it is, and none in a test run unless that
 * asks for it. Answers whether a port was asked for.
 */
export function openBrowserChatPort(
  commandLine: PortSwitches,
  wanted: boolean,
  env: NodeJS.ProcessEnv,
  platform: NodeJS.Platform,
): boolean {
  if (!wanted || platform === 'win32') {
    return false;
  }
  if (env[TEST_RUN_VARIABLE] === '1' && env[TEST_PORT_VARIABLE] !== '1') {
    return false;
  }
  if (!commandLine.hasSwitch('remote-debugging-port')) {
    commandLine.appendSwitch('remote-debugging-port', '0');
  }
  return true;
}

/** The Browser page, as far as the endpoint file follows it. */
export interface BrowserSource {
  /** The page of the tab that the Browser page has in front, or `null` when that tab has none. */
  activePage: () => ActiveTab | null;
  /** Called whenever a tab, its address or its title changes. */
  onChange: (() => void) | null;
}

export interface EndpointOptions {
  readonly browser: BrowserSource;
  /** The endpoint file, or `null` where there is none to write. */
  readonly file: string | null;
  /** The app's data folder, where Chromium writes the port it chose. */
  readonly userData: string;
  /** Whether the port was asked for ([`openBrowserChatPort`]). */
  readonly opened: boolean;
  readonly wait?: Partial<EndpointWait>;
  readonly ask?: typeof fetch;
}

const sleep = (ms: number): Promise<void> =>
  new Promise((resolve) => {
    setTimeout(resolve, ms);
  });

/** How long the app waits for its port to come up and answer, in all. */
const PORT_WAIT_MS = 10_000;
const PORT_POLL_MS = 250;

/**
 * Keeps the endpoint file: a file left by a run that did not end well goes first; when the port
 * was asked for, the file is written once the port answers (for about ten seconds it is looked for
 * and asked again), and follows the tab in front from then on. Answers the file, or `null` when
 * there is none to keep.
 */
export function startBrowserEndpoint(options: EndpointOptions): EndpointFile | null {
  const { browser, file, userData, opened, ask } = options;
  if (file === null) {
    return null;
  }
  rmSync(file, { force: true });
  if (!opened) {
    return null;
  }
  const endpoint = new EndpointFile(file, () => browser.activePage());
  browser.onChange = () => {
    endpoint.notify();
  };
  const wait: EndpointWait = {
    read: () => readActivePort(userData),
    probe: (port, ws) => portAnswers(port, ws, ask),
    sleep,
    now: Date.now,
    totalMs: PORT_WAIT_MS,
    delayMs: PORT_POLL_MS,
    ...options.wait,
  };
  void waitForEndpoint(wait).then((found) => {
    if (found === null) {
      console.warn('the debugging port of the Browser did not come up');
    } else {
      endpoint.start(found);
    }
  });
  return endpoint;
}
