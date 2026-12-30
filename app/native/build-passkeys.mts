// Builds the native module of the browser passkeys (native/passkeys/passkeys.mm) with the compiler of Xcode or
// its command line tools: `pnpm run build:passkeys`. It is a Node-API module, so one build serves every
// version of Electron, and it is universal (Apple silicon and Intel) unless `--host-only` is given.
// The packager runs the same function (forge.config.mts) on macOS and puts the result into the app.
import { spawnSync } from 'node:child_process';
import { mkdirSync, rmSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));

/** The source of the module, and where the build puts it. */
export const passkeysSource = path.join(here, 'passkeys', 'passkeys.mm');
export const passkeysOutput = path.join(here, 'build', 'passkeys.node');

/** The oldest macOS the module loads on; the system's APIs it needs are checked at run time. */
const deploymentTarget = '12.0';

export interface BuildOptions {
  /** Build for this Mac's architecture only, which is faster. */
  readonly hostOnly?: boolean;
  /** Where the module goes. */
  readonly output?: string;
}

/** The headers of Node-API, from the package that holds them: the build needs no Node source. */
function nodeApiHeaders(): string {
  const require = createRequire(import.meta.url);
  return path.join(path.dirname(require.resolve('node-api-headers/package.json')), 'include');
}

/** The arguments of the compiler. Pure, so that a test can look at them. */
export function compilerArguments(options: BuildOptions & { readonly headers: string }): string[] {
  const output = options.output ?? passkeysOutput;
  const architectures = options.hostOnly ? [] : ['-arch', 'arm64', '-arch', 'x86_64'];
  return [
    '-x',
    'objective-c++',
    '-std=c++17',
    '-fobjc-arc',
    '-O2',
    '-Wall',
    '-Wextra',
    '-Wunguarded-availability-new',
    '-Werror',
    `-mmacosx-version-min=${deploymentTarget}`,
    ...architectures,
    `-I${options.headers}`,
    // A Node-API module takes its functions from the program that loads it.
    '-bundle',
    '-undefined',
    'dynamic_lookup',
    '-framework',
    'AppKit',
    '-framework',
    'AuthenticationServices',
    '-framework',
    'Foundation',
    '-framework',
    'Security',
    passkeysSource,
    '-o',
    output,
  ];
}

/** Builds the module and returns its path. Throws with the compiler's own words when it fails. */
export function buildPasskeys(options: BuildOptions = {}): string {
  if (process.platform !== 'darwin') {
    throw new Error('The native passkeys are built on macOS only.');
  }
  const output = options.output ?? passkeysOutput;
  mkdirSync(path.dirname(output), { recursive: true });
  rmSync(output, { force: true });
  const result = spawnSync(
    'xcrun',
    ['clang++', ...compilerArguments({ ...options, output, headers: nodeApiHeaders() })],
    { encoding: 'utf8' },
  );
  if (result.status !== 0) {
    throw new Error(
      `The native passkeys did not build (${result.error?.message ?? `status ${result.status}`}):\n${result.stderr}`,
    );
  }
  return output;
}

/**
 * The resources of the package with the module added, built now. Only a Mac builds it, and only a macOS package has
 * it. A Mac without a compiler gives the package without the module and says so, since the app then goes on with
 * what it had; a build that is to carry Apple's browser entitlement (`required`) fails instead, because it would
 * ship without the one thing the entitlement is for.
 */
export function withPasskeysModule(
  resources: string | readonly string[] | undefined,
  options: {
    readonly platform: string;
    readonly required: boolean;
    readonly build?: () => string;
    readonly warn?: (message: string) => void;
  },
): string[] {
  const list = typeof resources === 'string' ? [resources] : [...(resources ?? [])];
  if (options.platform !== 'darwin') {
    return list;
  }
  try {
    const built = (options.build ?? buildPasskeys)();
    return list.includes(built) ? list : [...list, built];
  } catch (error) {
    if (options.required) {
      throw error;
    }
    (options.warn ?? console.warn)(
      `The package goes without the native passkeys: ${error instanceof Error ? error.message : String(error)}`,
    );
    return list;
  }
}

if (process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    console.log(buildPasskeys({ hostOnly: process.argv.includes('--host-only') }));
  } catch (error) {
    console.error(error instanceof Error ? error.message : error);
    process.exitCode = 1;
  }
}
