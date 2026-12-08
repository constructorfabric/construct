import { execFile } from 'node:child_process';
import { accessSync, constants, realpathSync, statSync } from 'node:fs';
import { tmpdir, userInfo } from 'node:os';
import path from 'node:path';

export const agentName = process.platform === 'win32' ? 'construct-agent.exe' : 'construct-agent';

/** Set to `1` to register the agent from a development run too (see the README). */
export const REGISTER_IN_DEV_VARIABLE = 'CONSTRUCT_AGENT_REGISTER';

/**
 * Set to `1` in every test run (the Playwright config does it). A test run registers the agent
 * only into a private home, through a service tool of its own: see `testRunHazard`.
 */
export const TEST_RUN_VARIABLE = 'CONSTRUCT_TEST_RUN';

export type AgentLocation = {
  readonly packaged: boolean;
  /** `process.resourcesPath`: where Electron Forge's `extraResource` puts the agent. */
  readonly resourcesPath: string;
  /** `app.getAppPath()`: the `app/` directory in a development run. */
  readonly appPath: string;
};

/** The agent that ships with the app, or the `cargo` output in a development run. */
export function agentBinaryPath(location: AgentLocation): string {
  if (location.packaged) {
    return path.join(location.resourcesPath, agentName);
  }
  return path.join(location.appPath, '..', 'target', 'release', agentName);
}

/**
 * A development build would leave a service that points into the build tree, so it
 * registers only when asked to; an installed app always does.
 */
export function shouldRegisterAgent(packaged: boolean, env: NodeJS.ProcessEnv): boolean {
  return packaged || env[REGISTER_IN_DEV_VARIABLE] === '1';
}

/** An install on a second disk, `/Volumes/<disk>/Applications/…`, as opposed to a disk image. */
export function isInstalledDiskPath(binary: string): boolean {
  return /^\/Volumes\/[^/]+\/Applications\//.test(binary);
}

/**
 * Where macOS runs an app from only for a while: a read-only App Translocation copy (deleted
 * at logout or restart) or a mounted disk image. A login service that points there is left
 * with a missing file.
 */
export function isTransientAppPath(binary: string, platform: NodeJS.Platform): boolean {
  if (platform !== 'darwin') {
    return false;
  }
  // A second disk can hold a real install (`/Volumes/Data/Applications/…`); a disk image
  // holds the app at its top or in a folder of its own.
  return (
    binary.includes('/AppTranslocation/') ||
    (binary.startsWith('/Volumes/') && !isInstalledDiskPath(binary))
  );
}

export type RegistrationDecision = 'register' | 'skip-development' | 'skip-transient-path';

/** Whether the app registers the agent as a login service, from where it runs now. */
export function registrationDecision(
  packaged: boolean,
  env: NodeJS.ProcessEnv,
  binary: string,
  platform: NodeJS.Platform,
): RegistrationDecision {
  if (!shouldRegisterAgent(packaged, env)) {
    return 'skip-development';
  }
  return isTransientAppPath(binary, platform) ? 'skip-transient-path' : 'register';
}

/** `target` with its links resolved as far as it exists, so `/var` and `/private/var` agree. */
function resolvedPath(target: string): string {
  try {
    return realpathSync(target);
  } catch {
    const parent = path.dirname(target);
    return parent === target ? target : path.join(resolvedPath(parent), path.basename(target));
  }
}

function isInside(directory: string, target: string): boolean {
  const relative = path.relative(resolvedPath(directory), resolvedPath(target));
  return relative !== '' && relative.split(path.sep)[0] !== '..' && !path.isAbsolute(relative);
}

/**
 * Whether `temporary` could hold the person's own home: the root, the home, or a folder above it.
 * The temporary directory comes from `TMPDIR`, so a test run that sets it so would make every
 * path "private". The home is the one of the user database, not the one `HOME` names.
 */
function coversRealHome(temporary: string): boolean {
  const temp = resolvedPath(temporary);
  if (temp === path.parse(temp).root) {
    return true;
  }
  try {
    const home = resolvedPath(userInfo().homedir);
    return temp === home || isInside(temp, home);
  } catch {
    // No entry in the user database: the root check above is all there is.
    return false;
  }
}

/** The first executable called `name` on the `PATH` of `env`, as the agent's child process finds it. */
function findOnPath(name: string, env: NodeJS.ProcessEnv): string | undefined {
  for (const directory of (env.PATH ?? '').split(path.delimiter).filter(Boolean)) {
    const candidate = path.join(directory, name);
    try {
      accessSync(candidate, constants.X_OK);
      if (statSync(candidate).isFile()) {
        return candidate;
      }
    } catch {
      // Not in this directory.
    }
  }
  return undefined;
}

/**
 * Why a test run must not register the agent with this environment, or `undefined` when it may.
 * The login service is a file in a folder of the home directory (on a Mac, a plist in
 * `~/Library/LaunchAgents`) that a service tool (`launchctl`, `systemctl`) loads for the person
 * who runs the test. A test run may register only when that folder and the tool are inside the
 * temporary directory: a private `HOME` and a stand-in tool put first on the `PATH`. Anything
 * else would replace the real login service of the machine, as an installed app's agent.
 */
export function testRunHazard(
  env: NodeJS.ProcessEnv,
  platform: NodeJS.Platform,
  temporary: string = tmpdir(),
): string | undefined {
  if (env[TEST_RUN_VARIABLE] !== '1') {
    return undefined;
  }
  const home = env.HOME;
  if (home === undefined || !path.isAbsolute(home)) {
    return 'HOME is not an absolute path';
  }
  if (coversRealHome(temporary)) {
    return `the temporary directory ${temporary} holds the home of the person running the test`;
  }
  let tool: string;
  let places: readonly (readonly [string, string])[];
  if (platform === 'darwin') {
    tool = 'launchctl';
    places = [
      ['HOME', home],
      ['the LaunchAgents folder', path.join(home, 'Library', 'LaunchAgents')],
    ];
  } else if (platform === 'linux') {
    // The agent takes an absolute `XDG_CONFIG_HOME` and otherwise `~/.config`.
    const config = env.XDG_CONFIG_HOME;
    tool = 'systemctl';
    places = [
      [
        'the systemd unit folder',
        path.join(
          config !== undefined && path.isAbsolute(config) ? config : path.join(home, '.config'),
          'systemd',
          'user',
        ),
      ],
    ];
  } else {
    return `a login service cannot be kept private on ${platform}`;
  }
  for (const [name, place] of places) {
    if (!isInside(temporary, place)) {
      return `${name} (${place}) is not inside ${temporary}`;
    }
  }
  const found = findOnPath(tool, env);
  if (found === undefined || !isInside(temporary, found)) {
    return `${tool} (${found ?? 'not found'}) is not a stand-in inside ${temporary}`;
  }
  return undefined;
}

/**
 * Asks the agent to register itself as a login service. `ensure-service` does nothing when
 * the service is registered for this very binary, so this is safe at every start. A test run
 * that is not set up as `testRunHazard` asks is refused before the agent is started.
 */
export function ensureAgentService(
  binary: string,
  env: NodeJS.ProcessEnv,
  platform: NodeJS.Platform = process.platform,
): Promise<string> {
  const hazard = testRunHazard(env, platform);
  if (hazard !== undefined) {
    return Promise.reject(new Error(`ensure-service refused in a test run: ${hazard}`));
  }
  return new Promise((resolve, reject) => {
    execFile(binary, ['ensure-service'], { env, timeout: 30_000 }, (error, stdout, stderr) => {
      if (error) {
        reject(new Error(`ensure-service failed: ${stderr.trim() || error.message}`));
      } else {
        resolve(stdout.trim());
      }
    });
  });
}
