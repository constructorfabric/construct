import { accessSync, constants, statSync } from 'node:fs';
import path from 'node:path';

/**
 * The folders besides `PATH` where a program the person installed for themselves lives: the app is
 * started by the system, whose `PATH` is short, and the agent looks in the same places for the
 * programs it runs (a folder under the home folder first).
 */
export function npxFolders(home: string): string[] {
  return [
    path.join(home, '.local', 'bin'),
    path.join(home, '.claude', 'local'),
    path.join(home, '.npm-global', 'bin'),
    path.join(home, '.volta', 'bin'),
    path.join(home, '.bun', 'bin'),
    '/opt/homebrew/bin',
    '/usr/local/bin',
    '/usr/bin',
  ];
}

/** Whether `file` is a file the person can run. */
export function isExecutableFile(file: string): boolean {
  try {
    if (!statSync(file).isFile()) {
      return false;
    }
    accessSync(file, constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

/**
 * Where `npx` is, looked for the way the agent looks for a program: the folders of `PATH` (an
 * absolute one only), then the usual places of the person's own installs. `null` when there is
 * none: the chat then has no browser tool, and the Settings page says so. Windows names it
 * `npx.cmd`.
 */
export function findNpx(
  env: NodeJS.ProcessEnv,
  platform: NodeJS.Platform,
  home: string,
  executable: (file: string) => boolean = isExecutableFile,
): string | null {
  const name = platform === 'win32' ? 'npx.cmd' : 'npx';
  const onPath = (env.PATH ?? '').split(path.delimiter).filter((dir) => path.isAbsolute(dir));
  const folders = platform === 'win32' ? onPath : [...onPath, ...npxFolders(home)];
  for (const folder of folders) {
    const file = path.join(folder, name);
    if (executable(file)) {
      return file;
    }
  }
  return null;
}
