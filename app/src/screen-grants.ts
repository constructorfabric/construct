import { isRecord } from './agent-json';

/**
 * The permissions the app knows how to explain and to send the person to, by the word the agent
 * uses for each. A grant with another name is not shown: the app has no sentence for it.
 */
export const grantNames = [
  'accessibility',
  'screen_recording',
  'automation',
  'input_monitoring',
] as const;

export type GrantName = (typeof grantNames)[number];

/** What the person gave, as the agent tells it; the browser can also be closed, so not asked. */
export const grantStates = ['granted', 'denied', 'not_asked', 'browser_not_running'] as const;

export type GrantState = (typeof grantStates)[number];

/** The state of one browser inside a grant the person gives to each browser, by the browser's name. */
export interface BrowserGrant {
  readonly name: string;
  readonly state: GrantState;
}

export interface Grant {
  readonly name: GrantName;
  readonly state: GrantState;
  /** The state of each browser, when the grant is one per browser; absent from an older agent. */
  readonly browsers?: readonly BrowserGrant[];
}

export function isGrantName(value: unknown): value is GrantName {
  return grantNames.some((name) => name === value);
}

function isGrantState(value: unknown): value is GrantState {
  return grantStates.some((state) => state === value);
}

/**
 * The grants of the `screen` row of a status reply. What the app does not know (another name, another
 * state, another shape) is skipped, not an error: a state it cannot name is better not shown.
 */
export function parseGrants(screen: unknown): readonly Grant[] | undefined {
  if (!isRecord(screen) || !Array.isArray(screen.grants)) {
    return undefined;
  }
  return screen.grants.flatMap((entry: unknown): Grant[] => {
    if (!isRecord(entry) || !isGrantName(entry.name) || !isGrantState(entry.state)) {
      return [];
    }
    const browsers = parseBrowsers(entry.browsers);
    return [
      {
        name: entry.name,
        state: entry.state,
        ...(browsers.length === 0 ? {} : { browsers }),
      },
    ];
  });
}

/** The browsers of one grant; a browser the app cannot name or whose state it does not know is skipped. */
function parseBrowsers(browsers: unknown): BrowserGrant[] {
  if (!Array.isArray(browsers)) {
    return [];
  }
  return browsers.flatMap((entry: unknown): BrowserGrant[] =>
    isRecord(entry) &&
    typeof entry.name === 'string' &&
    entry.name !== '' &&
    isGrantState(entry.state)
      ? [{ name: entry.name, state: entry.state }]
      : [],
  );
}

/** The permissions the person has not given: a browser that is not running is not one. */
export function missingGrants(grants: readonly Grant[] | undefined): GrantName[] {
  return (grants ?? [])
    .filter((grant) => grant.state === 'denied' || grant.state === 'not_asked')
    .map((grant) => grant.name);
}
