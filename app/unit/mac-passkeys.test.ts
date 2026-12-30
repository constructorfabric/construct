import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import * as plist from 'plist';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { appBundleName, appExecutableName, appIdentifier } from '../mac-bundle.mjs';
import {
  BROWSER_VARIABLE,
  GROUP_VARIABLE,
  PROFILE_VARIABLE,
  TEAM_VARIABLE,
  isMainExecutable,
  mainEntitlements,
  mainEntitlementsFile,
  packagerMainEntitlements,
  passkeySigningFromEnv,
} from '../mac-passkeys.mjs';
import type { PasskeySigning } from '../mac-passkeys.mjs';
import { agentName } from '../src/agent-service';
import {
  APPLICATION_IDENTIFIER_ENTITLEMENT,
  BROWSER_PASSKEY_ENTITLEMENT,
  KEYCHAIN_GROUPS_ENTITLEMENT,
  TEAM_IDENTIFIER_ENTITLEMENT,
} from '../src/passkey-entitlements';

const team = 'ABCDE12345';
const profile = '/signing/construct-browser.provisionprofile';
const present = () => true;
const asked = { [PROFILE_VARIABLE]: profile, [TEAM_VARIABLE]: team };
const defaultGroup = `${team}.${appIdentifier}.webauthn`;
const signing: PasskeySigning = {
  profile,
  teamId: team,
  keychainAccessGroup: defaultGroup,
  browserEntitlement: false,
};

describe('the passkey signing the environment asks for', () => {
  // [what the environment holds, what the build signs for]
  const asks: [string, NodeJS.ProcessEnv, PasskeySigning | undefined][] = [
    ['nothing', {}, undefined],
    ['the team of the notarization only', { [TEAM_VARIABLE]: team }, undefined],
    ['a switch that is off, with no profile', { [BROWSER_VARIABLE]: '0' }, undefined],
    ['a profile and the team', asked, signing],
    ['a profile with blanks around it', { ...asked, [PROFILE_VARIABLE]: ` ${profile} ` }, signing],
    [
      'a group of its own',
      { ...asked, [GROUP_VARIABLE]: `${team}.cf.construct.keys` },
      { ...signing, keychainAccessGroup: `${team}.cf.construct.keys` },
    ],
    ['a blank group', { ...asked, [GROUP_VARIABLE]: ' ' }, signing],
    [
      'the browser switch at 1',
      { ...asked, [BROWSER_VARIABLE]: '1' },
      { ...signing, browserEntitlement: true },
    ],
    [
      'the browser switch at true',
      { ...asked, [BROWSER_VARIABLE]: 'TRUE' },
      { ...signing, browserEntitlement: true },
    ],
    ['the browser switch at 0', { ...asked, [BROWSER_VARIABLE]: '0' }, signing],
    ['the browser switch at false', { ...asked, [BROWSER_VARIABLE]: 'false' }, signing],
    ['the browser switch empty', { ...asked, [BROWSER_VARIABLE]: '' }, signing],
  ];
  it.each(asks)('%s', (_what, env, wanted) => {
    expect(passkeySigningFromEnv(env, present)).toEqual(wanted);
  });

  // [what the environment holds, what the error names]
  const refused: [string, NodeJS.ProcessEnv, RegExp][] = [
    [
      'the browser switch with no profile',
      { [BROWSER_VARIABLE]: '1' },
      /MAC_BROWSER_PASSKEY_ENTITLEMENT needs MAC_PROVISIONING_PROFILE/,
    ],
    [
      'a switch that is neither on nor off',
      { ...asked, [BROWSER_VARIABLE]: 'yes' },
      /has to be 1 or 0/,
    ],
    ['a profile with no team', { [PROFILE_VARIABLE]: profile }, /APPLE_TEAM_ID/],
    ['a profile with a short team', { ...asked, [TEAM_VARIABLE]: 'ABC' }, /APPLE_TEAM_ID/],
    [
      'a profile with a lower case team',
      { ...asked, [TEAM_VARIABLE]: 'abcde12345' },
      /APPLE_TEAM_ID/,
    ],
    [
      'a group of another team',
      { ...asked, [GROUP_VARIABLE]: 'ZZZZZ99999.cf.keys' },
      /has to start with "ABCDE12345\."/,
    ],
    ['a group with a wildcard', { ...asked, [GROUP_VARIABLE]: `${team}.*` }, /no wildcard/],
    ['a group with no team', { ...asked, [GROUP_VARIABLE]: 'cf.keys' }, /has to start with/],
  ];
  it.each(refused)('refuses %s', (_what, env, message) => {
    expect(() => passkeySigningFromEnv(env, present)).toThrow(message);
  });

  it('refuses a profile that is not a file', () => {
    expect(() => passkeySigningFromEnv(asked, () => false)).toThrow(
      /MAC_PROVISIONING_PROFILE names \/signing\/construct-browser.provisionprofile, which is not a file/,
    );
  });

  it('makes a relative profile absolute', () => {
    const env = { ...asked, [PROFILE_VARIABLE]: 'profiles/construct.provisionprofile' };
    expect(passkeySigningFromEnv(env, present)?.profile).toBe(
      path.resolve('profiles/construct.provisionprofile'),
    );
  });
});

describe('the entitlements of the main program', () => {
  const team3 = {
    [APPLICATION_IDENTIFIER_ENTITLEMENT]: `${team}.${appIdentifier}`,
    [TEAM_IDENTIFIER_ENTITLEMENT]: team,
    [KEYCHAIN_GROUPS_ENTITLEMENT]: [defaultGroup],
  };

  it('keeps what the packager gives it and adds the three of the team', () => {
    expect(mainEntitlements(signing)).toEqual({ ...packagerMainEntitlements, ...team3 });
  });

  it('has the browser entitlement only when the switch is on', () => {
    expect(mainEntitlements(signing)).not.toHaveProperty(BROWSER_PASSKEY_ENTITLEMENT);
    expect(mainEntitlements({ ...signing, browserEntitlement: true })).toEqual({
      ...packagerMainEntitlements,
      ...team3,
      [BROWSER_PASSKEY_ENTITLEMENT]: true,
    });
  });

  it('names the keychain group of the signing, and it as the only one', () => {
    const own = { ...signing, keychainAccessGroup: `${team}.cf.construct.keys` };
    expect(mainEntitlements(own)[KEYCHAIN_GROUPS_ENTITLEMENT]).toEqual([
      `${team}.cf.construct.keys`,
    ]);
  });

  it('is written as a property list that codesign reads', () => {
    const file = mainEntitlementsFile({ ...signing, browserEntitlement: true });
    expect(plist.parse(readFileSync(file, 'utf8'))).toEqual(
      mainEntitlements({ ...signing, browserEntitlement: true }),
    );
    // The same signing is written once.
    expect(mainEntitlementsFile({ ...signing, browserEntitlement: true })).toBe(file);
    expect(mainEntitlementsFile(signing)).not.toBe(file);
  });

  // Giving the main program entitlements replaces the packager's, so the file of the packager is the reference.
  const packagerFile = path.join(
    __dirname,
    '..',
    'node_modules',
    '@electron',
    'osx-sign',
    'entitlements',
    'default.darwin.plist',
  );
  it.skipIf(!existsSync(packagerFile))(
    'is what the packager gives the main program, before the entitlements of the team',
    () => {
      expect(plist.parse(readFileSync(packagerFile, 'utf8'))).toEqual(packagerMainEntitlements);
    },
  );
});

describe('which files are the main program', () => {
  const bundle = `/out/Construct-darwin-arm64/${appBundleName}`;
  // [file, whether it is the main program]
  const files: [string, boolean][] = [
    [bundle, true],
    [`${bundle}/Contents/Resources/Construct.app`, false],
    [`${bundle}/Contents/Resources/Construct.app/Contents/MacOS/Construct`, false],
    [`${bundle}/Contents/MacOS/${appExecutableName}`, true],
    [`${bundle}/Contents/Frameworks/Construct Helper.app`, false],
    [`${bundle}/Contents/Frameworks/Construct Helper.app/Contents/MacOS/Construct Helper`, false],
    [`${bundle}/Contents/Frameworks/Electron Framework.framework`, false],
    [
      `${bundle}/Contents/Frameworks/Electron Framework.framework/Versions/A/Electron Framework`,
      false,
    ],
    [`${bundle}/Contents/Resources/${agentName}`, false],
    [`/App/Contents/MacOS/${appExecutableName}`, false],
    [`${bundle}/Contents/Frameworks/Other.app/Contents/MacOS/${appExecutableName}`, false],
  ];
  it.each(files)('%s: %s', (file, main) => {
    expect(isMainExecutable(file)).toBe(main);
  });
});

/** The signing options the forge config gives each file, for an environment: the config reads it as it loads. */
async function configFor(env: Record<string, string>) {
  vi.resetModules();
  for (const name of [
    'MAC_SIGN_IDENTITY',
    'MAC_SIGN_KEYCHAIN',
    PROFILE_VARIABLE,
    TEAM_VARIABLE,
    GROUP_VARIABLE,
    BROWSER_VARIABLE,
    'APPLE_ID',
    'APPLE_APP_SPECIFIC_PASSWORD',
  ]) {
    vi.stubEnv(name, '');
  }
  for (const [name, value] of Object.entries(env)) {
    vi.stubEnv(name, value);
  }
  const { default: config } = await import('../forge.config.mjs');
  const sign = config.packagerConfig?.osxSign;
  if (typeof sign !== 'object' || !sign.optionsForFile) throw new Error('the app is not signed');
  return sign;
}

describe.skipIf(process.platform !== 'darwin')('the signing of the forge config', () => {
  afterEach(() => {
    vi.unstubAllEnvs();
  });

  const dir = mkdtempSync(path.join(os.tmpdir(), 'construct-passkey-test-'));
  const profileFile = path.join(dir, 'construct.provisionprofile');
  writeFileSync(profileFile, 'a profile');
  const bundle = `/out/Construct-darwin-arm64/${appBundleName}`;
  const main = `${bundle}/Contents/MacOS/${appExecutableName}`;
  const others = [
    `${bundle}/Contents/Resources/Construct.app`,
    `${bundle}/Contents/Frameworks/Construct Helper.app`,
    `${bundle}/Contents/Frameworks/Construct Helper (Renderer).app/Contents/MacOS/Construct Helper (Renderer)`,
    `${bundle}/Contents/Frameworks/Electron Framework.framework`,
  ];
  const agent = `${bundle}/Contents/Resources/${agentName}`;
  const identity = { MAC_SIGN_IDENTITY: 'ABCDEF', MAC_SIGN_KEYCHAIN: '/k/signing.keychain-db' };
  const signed = { ...identity, [TEAM_VARIABLE]: team };
  const withProfile = { ...signed, [PROFILE_VARIABLE]: profileFile };

  /** The entitlements that a file of the config is signed with: `none` when the packager's default applies. */
  const entitlementsOf = (sign: Awaited<ReturnType<typeof configFor>>, file: string) => {
    const given = sign.optionsForFile?.(file, { platform: 'darwin' }).entitlements;
    if (given === undefined) return 'none';
    if (Array.isArray(given)) throw new Error('a list of entitlements');
    return plist.parse(readFileSync(given, 'utf8')) as Record<string, unknown>;
  };

  it('keeps an ad hoc build as it was, whatever the passkey variables say about the browser', async () => {
    const sign = await configFor({});
    expect(sign).toMatchObject({ identity: '-', identityValidation: false });
    expect(sign).not.toHaveProperty('provisioningProfile');
    for (const file of [bundle, main, ...others, agent]) {
      expect(sign.optionsForFile?.(file, { platform: 'darwin' })).toMatchObject({
        hardenedRuntime: false,
      });
      expect(entitlementsOf(sign, file)).toBe('none');
    }
  });

  it('keeps a Developer ID build with no profile as it was', async () => {
    const sign = await configFor(signed);
    expect(sign).toMatchObject({ identity: 'ABCDEF', keychain: '/k/signing.keychain-db' });
    expect(sign).not.toHaveProperty('provisioningProfile');
    for (const file of [bundle, main, ...others]) {
      expect(entitlementsOf(sign, file)).toBe('none');
    }
    expect(entitlementsOf(sign, agent)).toEqual({
      'com.apple.security.automation.apple-events': true,
    });
    expect(sign.optionsForFile?.(main, { platform: 'darwin' })).toMatchObject({
      hardenedRuntime: true,
    });
  });

  it('signs the main program, and it alone, with the entitlements of the team, and embeds the profile', async () => {
    const sign = await configFor(withProfile);
    expect(sign).toMatchObject({ identity: 'ABCDEF', provisioningProfile: profileFile });
    const wanted = mainEntitlements({ ...signing, profile: profileFile });
    expect(entitlementsOf(sign, main)).toEqual(wanted);
    expect(entitlementsOf(sign, bundle)).toEqual(wanted);
    for (const file of others) {
      expect(entitlementsOf(sign, file)).toBe('none');
    }
    // The agent keeps the one it has.
    expect(entitlementsOf(sign, agent)).toEqual({
      'com.apple.security.automation.apple-events': true,
    });
    expect(entitlementsOf(sign, main)).not.toHaveProperty(BROWSER_PASSKEY_ENTITLEMENT);
  });

  it('adds the browser entitlement to the main program when the switch is on', async () => {
    const sign = await configFor({ ...withProfile, [BROWSER_VARIABLE]: '1' });
    expect(entitlementsOf(sign, main)).toHaveProperty(BROWSER_PASSKEY_ENTITLEMENT, true);
    expect(entitlementsOf(sign, bundle)).toHaveProperty(BROWSER_PASSKEY_ENTITLEMENT, true);
    for (const file of [...others, agent]) {
      expect(entitlementsOf(sign, file)).not.toHaveProperty(BROWSER_PASSKEY_ENTITLEMENT);
    }
  });

  it('takes the keychain group from the environment', async () => {
    const sign = await configFor({ ...withProfile, [GROUP_VARIABLE]: `${team}.cf.construct.keys` });
    expect(entitlementsOf(sign, main)).toHaveProperty(KEYCHAIN_GROUPS_ENTITLEMENT, [
      `${team}.cf.construct.keys`,
    ]);
  });

  it('fails a build that asks for passkeys it cannot sign for', async () => {
    await expect(configFor({ ...signed, [BROWSER_VARIABLE]: '1' })).rejects.toThrow(
      /needs MAC_PROVISIONING_PROFILE/,
    );
    await expect(
      configFor({ [PROFILE_VARIABLE]: profileFile, [TEAM_VARIABLE]: team }),
    ).rejects.toThrow(/only in an app signed with MAC_SIGN_IDENTITY/);
    await expect(
      configFor({
        ...identity,
        [PROFILE_VARIABLE]: path.join(dir, 'missing'),
        [TEAM_VARIABLE]: team,
      }),
    ).rejects.toThrow(/is not a file/);
  });
});
