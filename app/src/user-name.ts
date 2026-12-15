import { execFileSync } from 'node:child_process';

/** The first word of a full name, with its first letter in capitals: "ada lovelace" is "Ada". */
export function firstName(full: string): string {
  const word = full.trim().split(/\s+/)[0] ?? '';
  return word === '' ? '' : word.charAt(0).toLocaleUpperCase() + word.slice(1);
}

type Run = (command: string, args: readonly string[]) => string;

const runCommand: Run = (command, args) =>
  execFileSync(command, [...args], { encoding: 'utf8', timeout: 2000 });

/**
 * The full name of the person using the Mac, as their account has it ("Ada Lovelace"). Empty when
 * the Mac tells none: `id -F` does not exist on the other systems.
 */
export function readFullName(run: Run = runCommand): string {
  try {
    return run('id', ['-F']).trim();
  } catch {
    return '';
  }
}

/**
 * The first name of the person using the Mac, from the full name of their account. Empty on any
 * other system and when the Mac tells none: a login name is no name to greet, and then the
 * greeting is the plain question.
 */
export function readUserName(platform: string, run: Run = runCommand): string {
  return platform === 'darwin' ? firstName(readFullName(run)) : '';
}
