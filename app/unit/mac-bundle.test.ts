import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import * as plist from 'plist';
import { describe, expect, it } from 'vitest';
import config from '../forge.config.mjs';
import {
  agentIdentifier,
  agentRequirement,
  appBundleName,
  appExecutableName,
  appIdentifier,
  appRequirement,
  entitlementsFile,
  macInfoPlist,
} from '../mac-bundle.mjs';
import { agentName } from '../src/agent-service';

const appDir = join(__dirname, '..');
const adHocOnMac = process.platform === 'darwin' && !process.env.MAC_SIGN_IDENTITY;

function readPlist(path: string): Record<string, unknown> {
  return plist.parse(readFileSync(path, 'utf8')) as Record<string, unknown>;
}

/** The Info.plist of each packaged Construct.app under `out/`; none on a system that did not package one. */
function packagedInfoPlists(): string[] {
  const out = join(appDir, 'out');
  if (!existsSync(out)) return [];
  return readdirSync(out)
    .filter((dir) => dir.startsWith('Construct-darwin-'))
    .flatMap((dir) =>
      readdirSync(join(out, dir))
        .filter((name) => name.endsWith('.app'))
        .map((app) => join(out, dir, app, 'Contents', 'Info.plist')),
    )
    .filter((path) => existsSync(path));
}

describe('what macOS needs from the app', () => {
  it('asks to send Apple Events and explains why', () => {
    expect(macInfoPlist.NSAppleEventsUsageDescription.length).toBeGreaterThan(20);
  });

  it('signs with the Apple Events entitlement and nothing that weakens the Hardened Runtime', () => {
    expect(readPlist(join(appDir, entitlementsFile))).toEqual({
      'com.apple.security.automation.apple-events': true,
    });
  });

  it('names the agent like its LaunchAgent label', () => {
    const source = readFileSync(
      join(appDir, '..', 'agent', 'src', 'autostart', 'macos.rs'),
      'utf8',
    );
    expect(/pub const LABEL: &str = "([^"]+)";/.exec(source)?.[1]).toBe(agentIdentifier);
  });

  it('declares http and https, so the system offers the app as a web browser', () => {
    expect(macInfoPlist.CFBundleURLTypes).toEqual([
      { CFBundleURLName: 'Web address', CFBundleURLSchemes: ['http', 'https'] },
    ]);
  });

  it.skipIf(packagedInfoPlists().length === 0)('carries both schemes in a packaged bundle', () => {
    for (const path of packagedInfoPlists()) {
      expect(readPlist(path)['CFBundleURLTypes']).toEqual(macInfoPlist.CFBundleURLTypes);
    }
  });

  it('hands the usage description to the packager', () => {
    expect(config.packagerConfig?.extendInfo).toEqual(macInfoPlist);
  });

  it.skipIf(packagedInfoPlists().length === 0)(
    'carries the name and usage description in a packaged bundle',
    () => {
      for (const path of packagedInfoPlists()) {
        const info = readPlist(path);
        expect(info['CFBundleDisplayName']).toBe('Construct');
        expect(info['NSAppleEventsUsageDescription']).toBe(
          macInfoPlist.NSAppleEventsUsageDescription,
        );
      }
    },
  );

  it('names the app by its bundle identifier', () => {
    expect(config.packagerConfig?.appBundleId).toBe(appIdentifier);
  });

  it.skipIf(!adHocOnMac)(
    'gives the agent and the app of an ad hoc build the requirements that keep their grants',
    () => {
      const sign = config.packagerConfig?.osxSign;
      if (typeof sign !== 'object' || !sign.optionsForFile)
        throw new Error('the app is not signed by the packager');
      expect(
        sign.optionsForFile(`/App/Contents/Resources/${agentName}`, { platform: 'darwin' }),
      ).toMatchObject({
        requirements: `=${agentRequirement}`,
        additionalArguments: ['--identifier', agentIdentifier],
      });
      expect(sign.optionsForFile(`/Out/${appBundleName}`, { platform: 'darwin' })).toMatchObject({
        requirements: `=${appRequirement}`,
        additionalArguments: ['--identifier', appIdentifier],
      });
      expect(
        sign.optionsForFile(`/Out/${appBundleName}/Contents/Resources/Construct.app`, {
          platform: 'darwin',
        }),
      ).toMatchObject({
        requirements: '=designated => identifier "cf.construct.memory"',
        additionalArguments: ['--identifier', 'cf.construct.memory'],
      });
      for (const other of [
        '/App/Contents/MacOS/Construct',
        '/App/Contents/Frameworks/Construct Helper.app',
        '/App/Contents/Frameworks/Electron Framework.framework',
      ])
        expect(sign.optionsForFile(other, { platform: 'darwin' })).not.toHaveProperty(
          'requirements',
        );
    },
  );

  it('gives the app and the agent each a requirement of their own', () => {
    expect(appRequirement).toBe(`designated => identifier "${appIdentifier}"`);
    expect(appRequirement).not.toBe(agentRequirement);
  });

  it('names the bundle like the packager does, from the product name', () => {
    const { productName } = JSON.parse(readFileSync(join(appDir, 'package.json'), 'utf8')) as {
      productName: string;
    };
    expect(productName).toBe('Construct');
    expect(appBundleName).toBe(`${productName}.app`);
    expect(appExecutableName).toBe(productName);
    if (process.platform === 'darwin')
      expect(config.packagerConfig?.executableName).toBe(productName);
  });

  it.skipIf(!adHocOnMac || packagedInfoPlists().length === 0)(
    'signs the agent and the app of a packaged bundle with those requirements',
    () => {
      const requirementOf = (path: string) =>
        execFileSync('codesign', ['-d', '-r-', path], {
          encoding: 'utf8',
          stdio: ['ignore', 'pipe', 'pipe'],
        });
      for (const infoPlist of packagedInfoPlists()) {
        expect(requirementOf(join(infoPlist, '..', 'Resources', agentName))).toContain(
          agentRequirement,
        );
        expect(requirementOf(join(infoPlist, '..', '..'))).toContain(appRequirement);
      }
    },
  );
});
