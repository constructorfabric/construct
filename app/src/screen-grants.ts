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

/** The name macOS lists the agent under in System Settings: the file name of its program. */
export const agentInSettings = 'construct-agent';

/** Where the installed agent is, for a person who has to add it to a list of System Settings. */
export const agentPath = `/Applications/Construct.app/Contents/Resources/${agentInSettings}`;

function isMissing(grant: Grant): boolean {
  return grant.state === 'denied' || grant.state === 'not_asked';
}

/** The permissions the person has not given: a browser that is not running is not one. */
export function missingGrants(grants: readonly Grant[] | undefined): GrantName[] {
  return (grants ?? []).filter(isMissing).map((grant) => grant.name);
}

/**
 * Whether the pane of `grant` in System Settings is known to have something to turn on. macOS lists
 * a program under Automation only once the program has asked for a browser. Not asked can also mean
 * that the agent has not read a browser since it started, so the pane may have a switch all the same.
 */
function hasPane(grant: Grant): boolean {
  return grant.name !== 'automation' || grant.state !== 'not_asked';
}

/** The first permission the person can give in System Settings now, in the order the agent lists them. */
export function nextGrant(grants: readonly Grant[] | undefined): Grant | undefined {
  return (grants ?? []).find((grant) => isMissing(grant) && hasPane(grant));
}

/**
 * Whether the walk-through stops at the permissions: there is one to give in System Settings, or the
 * agent has not told them, which the step then shows as not known. The agent learns of the browsers
 * only by reading them, which it does not before the answer, so not asked is nothing to stop for.
 */
export function grantsToGive(grants: readonly Grant[] | undefined): boolean {
  return grants === undefined || grants.length === 0 || nextGrant(grants) !== undefined;
}
