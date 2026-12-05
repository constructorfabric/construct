import { execFileSync } from 'node:child_process';

/** The first word of a full name, with its first letter in capitals: "ada lovelace" is "Ada". */
export function firstName(full: string): string {
  const word = full.trim().split(/\s+/)[0] ?? '';
  return word === '' ? '' : word.charAt(0).toLocaleUpperCase() + word.slice(1);
}

/**
 * The first name of the person using the Mac, from the full name of their account. Empty on any
 * other system and when the Mac tells none: a login name is no name to greet, and then the
 * greeting is the plain question.
 */
export function readUserName(
  platform: string,
  run: (command: string, args: readonly string[]) => string = (command, args) =>
    execFileSync(command, [...args], { encoding: 'utf8', timeout: 2000 }),
): string {
  if (platform !== 'darwin') {
    return '';
  }
  try {
    return firstName(run('id', ['-F']));
  } catch {
    return '';
  }
}
