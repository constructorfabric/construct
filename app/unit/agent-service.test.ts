import {
  chmodSync,
  mkdirSync,
  mkdtempSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import {
  TEST_RUN_VARIABLE,
  agentBinaryPath,
  ensureAgentService,
  isTransientAppPath,
  registrationDecision,
  testRunHazard,
} from '../src/agent-service';

describe('agentBinaryPath', () => {
  it.each([
    ['packaged', true, ['resources']],
    ['development', false, ['target', 'release']],
  ] as const)('uses the host executable name in a %s app', (_mode, packaged, directory) => {
    const root = path.parse(process.cwd()).root;
    const location = {
      packaged,
      resourcesPath: path.join(root, 'resources'),
      appPath: path.join(root, 'app'),
    };
    const expectedName = process.platform === 'win32' ? 'construct-agent.exe' : 'construct-agent';
    expect(agentBinaryPath(location)).toBe(path.join(root, ...directory, expectedName));
  });
});

const translocated =
  '/private/var/folders/ab/xyz/T/AppTranslocation/1F2E-uuid/d/Construct Browser.app/Contents/Resources/construct-agent';
const mounted =
  '/Volumes/Construct Browser/Construct Browser.app/Contents/Resources/construct-agent';
const installed = '/Applications/Construct Browser.app/Contents/Resources/construct-agent';

describe('isTransientAppPath', () => {
  it.each([
    ['an App Translocation copy', translocated, true],
    ['a mounted disk image', mounted, true],
    ['the Applications folder', installed, false],
    [
      'an Applications folder nested deeper on a disk image',
      '/Volumes/Construct Browser/Sub/Applications/Construct Browser.app/Contents/Resources/construct-agent',
      true,
    ],
    [
      'an Applications folder on a second disk',
      '/Volumes/Data/Applications/Construct Browser.app/Contents/Resources/construct-agent',
      false,
    ],
    [
      'a Downloads folder',
      '/Users/a/Downloads/Construct Browser.app/Contents/Resources/construct-agent',
      false,
    ],
  ])('on macOS, %s: %s', (_name, binary, expected) => {
    expect(isTransientAppPath(binary, 'darwin')).toBe(expected);
  });

  it('is never true on another system', () => {
    expect(isTransientAppPath(mounted, 'linux')).toBe(false);
    expect(isTransientAppPath(translocated, 'win32')).toBe(false);
  });
});

describe('registrationDecision', () => {
  it('does not register the agent from a translocated or /Volumes path', () => {
    expect(registrationDecision(true, {}, translocated, 'darwin')).toBe('skip-transient-path');
    expect(registrationDecision(true, {}, mounted, 'darwin')).toBe('skip-transient-path');
  });

  it('registers the agent from Applications', () => {
    expect(registrationDecision(true, {}, installed, 'darwin')).toBe('register');
  });

  it('skips a development run that did not ask', () => {
    expect(registrationDecision(false, {}, installed, 'darwin')).toBe('skip-development');
  });
});

describe('a test run and the login service', () => {
  const roots: string[] = [];
  afterEach(() => {
    for (const root of roots.splice(0)) {
      rmSync(root, { recursive: true, force: true });
    }
  });

  /** A private directory with a home in it and a stand-in `tool` (a script) on the front of the `PATH`. */
  function sandbox(tool: string): NodeJS.ProcessEnv {
    const root = mkdtempSync(path.join(tmpdir(), 'cb-unit-'));
    roots.push(root);
    const bin = path.join(root, 'bin');
    mkdirSync(bin);
    mkdirSync(path.join(root, 'home'));
    writeFileSync(path.join(bin, tool), '#!/bin/sh\n');
    chmodSync(path.join(bin, tool), 0o755);
    return {
      [TEST_RUN_VARIABLE]: '1',
      HOME: path.join(root, 'home'),
      PATH: `${bin}${path.delimiter}${process.env.PATH ?? ''}`,
    };
  }

  const realHome = path.join(path.parse(process.cwd()).root, 'Users', 'someone');

  it('has nothing to say when it is not a test run', () => {
    expect(testRunHazard({ HOME: realHome }, 'darwin')).toBeUndefined();
    expect(testRunHazard({ HOME: realHome, [TEST_RUN_VARIABLE]: '0' }, 'linux')).toBeUndefined();
  });

  it('lets a Mac register into a private home through a stand-in launchctl', () => {
    expect(testRunHazard(sandbox('launchctl'), 'darwin')).toBeUndefined();
  });

  it('refuses a Mac whose home is the real one', () => {
    const env = { ...sandbox('launchctl'), HOME: realHome };
    expect(testRunHazard(env, 'darwin')).toMatch(/^HOME .* is not inside /);
  });

  it('refuses a Mac with no home at all', () => {
    const env = { ...sandbox('launchctl'), HOME: undefined };
    expect(testRunHazard(env, 'darwin')).toBe('HOME is not an absolute path');
  });

  it('refuses a private home that is a link to the real one', () => {
    const env = sandbox('launchctl');
    const link = path.join(path.dirname(env.HOME ?? ''), 'linked-home');
    // The link goes to a directory that is outside the temporary one: the folder of this checkout.
    symlinkSync(realpathSync(process.cwd()), link);
    expect(testRunHazard({ ...env, HOME: link }, 'darwin')).toMatch(/^HOME .* is not inside /);
  });

  it('refuses a temporary directory that holds the real home', () => {
    const env = sandbox('launchctl');
    const root = path.parse(process.cwd()).root;
    for (const temporary of [root, path.dirname(homedir()), homedir()]) {
      expect(testRunHazard(env, 'darwin', temporary)).toMatch(/holds the home of the person/);
    }
  });

  it('refuses a Mac that would run the real launchctl', () => {
    const env = { ...sandbox('launchctl'), PATH: '/bin:/usr/bin' };
    expect(testRunHazard(env, 'darwin')).toMatch(/^launchctl .* is not a stand-in inside /);
  });

  it('refuses a stand-in that is only a link to the real tool', () => {
    const env = sandbox('launchctl');
    const bin = path.join(path.dirname(env.HOME ?? ''), 'linked-bin');
    mkdirSync(bin);
    symlinkSync(realpathSync(process.execPath), path.join(bin, 'launchctl'));
    expect(testRunHazard({ ...env, PATH: bin }, 'darwin')).toMatch(/is not a stand-in inside /);
  });

  it('lets Linux register into a private config folder through a stand-in systemctl', () => {
    const env = sandbox('systemctl');
    const config = path.join(path.dirname(env.HOME ?? ''), 'config');
    expect(testRunHazard({ ...env, XDG_CONFIG_HOME: config }, 'linux')).toBeUndefined();
    expect(testRunHazard(env, 'linux')).toBeUndefined();
  });

  it('refuses Linux with a config folder outside, and takes a relative one for none', () => {
    const env = sandbox('systemctl');
    expect(testRunHazard({ ...env, XDG_CONFIG_HOME: realHome }, 'linux')).toMatch(
      /^the systemd unit folder .* is not inside /,
    );
    expect(testRunHazard({ ...env, XDG_CONFIG_HOME: 'config' }, 'linux')).toBeUndefined();
  });

  it('refuses Linux that would run the real systemctl', () => {
    const env = { ...sandbox('systemctl'), PATH: '/bin:/usr/bin' };
    expect(testRunHazard(env, 'linux')).toMatch(/^systemctl .* is not a stand-in inside /);
  });

  it('cannot keep the registry of Windows private, so it refuses', () => {
    expect(testRunHazard(sandbox('reg'), 'win32')).toMatch(/cannot be kept private on win32/);
  });

  it('does not start the agent for a test run that is not set up', async () => {
    const env = { ...sandbox('launchctl'), HOME: realHome };
    await expect(
      ensureAgentService(path.join(realHome, 'no-such-agent'), env, 'darwin'),
    ).rejects.toThrow(/^ensure-service refused in a test run: HOME /);
  });
});
