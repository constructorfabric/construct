import { execFileSync } from 'node:child_process';
import { userInfo } from 'node:os';

/** The first word of a full name, with its first letter in capitals: "ada lovelace" is "Ada". */
export function firstName(full: string): string {
  const word = full.trim().split(/\s+/)[0] ?? '';
  return word === '' ? '' : word.charAt(0).toLocaleUpperCase() + word.slice(1);
}

/**
 * The first name of the person using the Mac: the full name of their account, or else the account
 * name. Empty when the system tells neither, and then the greeting goes without a name.
 */
export function readUserName(
  platform: string,
  run: (command: string, args: readonly string[]) => string = (command, args) =>
    execFileSync(command, [...args], { encoding: 'utf8', timeout: 2000 }),
  account: () => string = () => userInfo().username,
): string {
  if (platform === 'darwin') {
    try {
      const name = firstName(run('id', ['-F']));
      if (name !== '') {
        return name;
      }
    } catch {
      // Falls back to the account name below.
    }
  }
  try {
    return firstName(account());
  } catch {
    return '';
  }
}
