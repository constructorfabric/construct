// What the build of a signed macOS app needs to carry native passkeys: the entitlements of the team
// signature, the provisioning profile that backs them, and the switch for the browser entitlement. All of it
// is driven by environment variables; without `MAC_PROVISIONING_PROFILE` the app is signed as it always was.
// docs/passkeys-on-macos.md says what each piece is and who gets it from Apple.
import { existsSync, mkdtempSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import * as plist from 'plist';
import { appBundleName, appExecutableName, appIdentifier, isMemoryHelper } from './mac-bundle.mjs';
import {
  APPLICATION_IDENTIFIER_ENTITLEMENT,
  BROWSER_PASSKEY_ENTITLEMENT,
  KEYCHAIN_GROUPS_ENTITLEMENT,
  TEAM_IDENTIFIER_ENTITLEMENT,
} from './src/passkey-entitlements';

/** Path of the provisioning profile (a `.provisionprofile` file) of the Developer ID certificate's team. */
export const PROFILE_VARIABLE = 'MAC_PROVISIONING_PROFILE';
/** The team identifier; the notarization reads the same variable. */
export const TEAM_VARIABLE = 'APPLE_TEAM_ID';
/** The keychain group of the Touch ID passkeys. Without it: `<team>.<bundle identifier>.webauthn`. */
export const GROUP_VARIABLE = 'MAC_KEYCHAIN_ACCESS_GROUP';
/** `1` puts the browser entitlement into the signature. It stays off until Apple has granted it. */
export const BROWSER_VARIABLE = 'MAC_BROWSER_PASSKEY_ENTITLEMENT';

/** Entitlements as they are written to the file. */
type Entitlements = Record<string, boolean | string | string[]>;

export interface PasskeySigning {
  /** The absolute path of the provisioning profile that is embedded in the app. */
  readonly profile: string;
  readonly teamId: string;
  readonly keychainAccessGroup: string;
  /** Whether the signature carries the browser entitlement; the profile has to allow it. */
  readonly browserEntitlement: boolean;
}

/**
 * What the packager signs the main program with when nothing else is said: the entitlements of its default
 * for Electron's main process. Giving the main program entitlements of its own replaces them, so they are
 * kept here, and a test compares them with the packager's file.
 */
export const packagerMainEntitlements: Readonly<Record<string, boolean>> = {
  'com.apple.security.cs.allow-jit': true,
  'com.apple.security.device.audio-input': true,
  'com.apple.security.device.bluetooth': true,
  'com.apple.security.device.camera': true,
  'com.apple.security.device.print': true,
  'com.apple.security.device.usb': true,
  'com.apple.security.personal-information.location': true,
  'com.apple.security.personal-information.photos-library': true,
};

function switchOf(name: string, value: string | undefined): boolean {
  const text = (value ?? '').trim().toLowerCase();
  if (text === '' || text === '0' || text === 'false') return false;
  if (text === '1' || text === 'true') return true;
  throw new Error(`${name} is "${value}", and it has to be 1 or 0.`);
}

/**
 * The passkey signing that the environment asks for; `undefined` when it asks for none, which leaves the
 * signature as it was. An incomplete or inconsistent request is an error: a signed build that quietly lacks
 * what was asked for would be found only by a person who tries a passkey.
 */
export function passkeySigningFromEnv(
  env: NodeJS.ProcessEnv,
  fileExists: (file: string) => boolean = existsSync,
): PasskeySigning | undefined {
  const profile = (env[PROFILE_VARIABLE] ?? '').trim();
  const browserEntitlement = switchOf(BROWSER_VARIABLE, env[BROWSER_VARIABLE]);
  if (profile === '') {
    if (browserEntitlement) {
      throw new Error(
        `${BROWSER_VARIABLE} needs ${PROFILE_VARIABLE}: the provisioning profile is what allows the entitlement.`,
      );
    }
    return undefined;
  }
  const resolved = path.resolve(profile);
  if (!fileExists(resolved)) {
    throw new Error(`${PROFILE_VARIABLE} names ${resolved}, which is not a file.`);
  }
  const teamId = (env[TEAM_VARIABLE] ?? '').trim();
  if (!/^[A-Z0-9]{10}$/.test(teamId)) {
    throw new Error(
      `${TEAM_VARIABLE} has to be the ten-character team identifier, to sign with a profile.`,
    );
  }
  const keychainAccessGroup =
    (env[GROUP_VARIABLE] ?? '').trim() || `${teamId}.${appIdentifier}.webauthn`;
  if (!new RegExp(`^${teamId}\\.[A-Za-z0-9][A-Za-z0-9.-]*$`).test(keychainAccessGroup)) {
    throw new Error(
      `${GROUP_VARIABLE} is "${keychainAccessGroup}", and it has to start with "${teamId}." and have no wildcard.`,
    );
  }
  return { profile: resolved, teamId, keychainAccessGroup, browserEntitlement };
}

/** The entitlements that make the main program a program of the team, for Touch ID passkeys. */
function teamEntitlements(signing: PasskeySigning): Entitlements {
  return {
    [APPLICATION_IDENTIFIER_ENTITLEMENT]: `${signing.teamId}.${appIdentifier}`,
    [TEAM_IDENTIFIER_ENTITLEMENT]: signing.teamId,
    [KEYCHAIN_GROUPS_ENTITLEMENT]: [signing.keychainAccessGroup],
  };
}

/** The optional one: it is in the signature only when the environment switches it on, and Apple has granted it. */
function browserEntitlements(signing: PasskeySigning): Entitlements {
  return signing.browserEntitlement ? { [BROWSER_PASSKEY_ENTITLEMENT]: true } : {};
}

/** Everything the signature of the main program carries when the build signs for passkeys. */
export function mainEntitlements(signing: PasskeySigning): Entitlements {
  return {
    ...packagerMainEntitlements,
    ...teamEntitlements(signing),
    ...browserEntitlements(signing),
  };
}

/**
 * Whether the file is the main program of the app: the bundle, which is signed last, or the program in it.
 * The memory helper also has a Construct.app bundle, signed separately without passkeys.
 */
export function isMainExecutable(file: string): boolean {
  if (path.basename(file) === appBundleName) return !isMemoryHelper(file);
  const macOs = path.dirname(file);
  const bundle = path.dirname(path.dirname(macOs));
  return (
    path.basename(file) === appExecutableName &&
    path.basename(macOs) === 'MacOS' &&
    path.basename(bundle) === appBundleName &&
    !isMemoryHelper(bundle)
  );
}

const written = new Map<string, string>();

/** The entitlements file for the main program, written once to a directory of its own in the temporary one. */
export function mainEntitlementsFile(signing: PasskeySigning): string {
  const content = plist.build(mainEntitlements(signing));
  let file = written.get(content);
  if (file === undefined) {
    file = path.join(mkdtempSync(path.join(os.tmpdir(), 'construct-entitlements-')), 'main.plist');
    writeFileSync(file, content, 'utf8');
    written.set(content, file);
  }
  return file;
}
