import { describe, expect, it } from 'vitest';
import {
  compilerArguments,
  passkeysOutput,
  passkeysSource,
  withPasskeysModule,
} from '../native/build-passkeys.mjs';

describe('the arguments of the compiler', () => {
  const headers = '/headers/include';

  it('build one module for both architectures, and fail on any warning', () => {
    const args = compilerArguments({ headers });
    expect(args).toEqual(expect.arrayContaining(['-arch', 'arm64', '-arch', 'x86_64', '-Werror']));
    expect(args).toContain(`-I${headers}`);
    expect(args.slice(-3)).toEqual([passkeysSource, '-o', passkeysOutput]);
  });

  it('leave the architecture to the compiler for a build of this Mac only', () => {
    expect(compilerArguments({ headers, hostOnly: true })).not.toContain('-arch');
  });

  it('build a bundle that takes the Node-API functions from the program that loads it', () => {
    const args = compilerArguments({ headers });
    expect(args).toEqual(expect.arrayContaining(['-bundle', '-undefined', 'dynamic_lookup']));
    expect(args).toEqual(
      expect.arrayContaining(['AuthenticationServices', 'AppKit', 'Foundation', 'Security']),
    );
  });

  it('put the module where the caller says', () => {
    expect(compilerArguments({ headers, output: '/out/passkeys.node' }).slice(-2)).toEqual([
      '-o',
      '/out/passkeys.node',
    ]);
  });
});

describe('the resources of the package', () => {
  const built = () => '/build/passkeys.node';

  it('get the module on macOS, after what they had', () => {
    expect(
      withPasskeysModule(['../agent'], { platform: 'darwin', required: false, build: built }),
    ).toEqual(['../agent', '/build/passkeys.node']);
    expect(
      withPasskeysModule('../agent', { platform: 'darwin', required: false, build: built }),
    ).toEqual(['../agent', '/build/passkeys.node']);
    expect(
      withPasskeysModule(undefined, { platform: 'darwin', required: false, build: built }),
    ).toEqual(['/build/passkeys.node']);
  });

  it('get it once, however many times the package is made in a run', () => {
    const once = withPasskeysModule(['../agent'], {
      platform: 'darwin',
      required: false,
      build: built,
    });
    expect(withPasskeysModule(once, { platform: 'darwin', required: false, build: built })).toEqual(
      once,
    );
  });

  it('do not build it for another system', () => {
    let builds = 0;
    const count = () => {
      builds += 1;
      return '/build/passkeys.node';
    };
    for (const platform of ['linux', 'win32']) {
      expect(withPasskeysModule(['../agent'], { platform, required: true, build: count })).toEqual([
        '../agent',
      ]);
    }
    expect(builds).toBe(0);
  });

  const broken = () => {
    throw new Error('xcrun: no compiler');
  };

  it('stay as they were, with a warning, when a Mac has no compiler', () => {
    const warnings: string[] = [];
    expect(
      withPasskeysModule(['../agent'], {
        platform: 'darwin',
        required: false,
        build: broken,
        warn: (m) => warnings.push(m),
      }),
    ).toEqual(['../agent']);
    expect(warnings).toEqual(['The package goes without the native passkeys: xcrun: no compiler']);
  });

  it('fail for a build that is to carry the browser entitlement', () => {
    expect(() =>
      withPasskeysModule(['../agent'], { platform: 'darwin', required: true, build: broken }),
    ).toThrow('xcrun: no compiler');
  });
});
