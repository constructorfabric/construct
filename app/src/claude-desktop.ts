import path from 'node:path';
import type { SessionInfo } from './suggestions-protocol';

/** Where the Claude desktop app is looked for: the system's `Applications` and the person's own. */
export function claudeDesktopPaths(home: string | undefined): string[] {
  return [
    '/Applications/Claude.app',
    ...(home !== undefined && path.isAbsolute(home)
      ? [path.join(home, 'Applications', 'Claude.app')]
      : []),
  ];
}

/** Whether the Claude desktop app is installed. `exists` is the file system, so a test can give its own. */
export function claudeDesktopInstalled(
  home: string | undefined,
  exists: (place: string) => boolean,
): boolean {
  return claudeDesktopPaths(home).some(exists);
}

/** The shape of the id of a Claude Code session, which the agent gives the sessions of its runs. */
const sessionShape = /^[A-Za-z0-9-]{1,64}$/;

/** The most characters of the last message that goes into a link: a link is not a place for a report. */
const maxLast = 1500;

/** The most characters of a folder in a link. */
const maxFolder = 1024;

/** What the first line of the prompt of a session started from the last message of a run says. */
const newPrompt = 'Continue from the last report of an earlier run:';

/** The link that makes the Claude desktop app pick up the Claude Code session `session`. */
export function resumeLink(session: string): string | null {
  return sessionShape.test(session)
    ? `claude://resume?session=${encodeURIComponent(session)}`
    : null;
}

/**
 * The link that makes the Claude desktop app start a new session in `folder`, with the prompt
 * filled in and not sent: the person presses send.
 */
export function newSessionLink(folder: string, last: string): string | null {
  // Only a real absolute folder with no control character; the last message gives the prompt.
  // eslint-disable-next-line no-control-regex
  const plain = !/[\u0000-\u001f\u007f]/.test(folder);
  const message = last.trim().slice(0, maxLast);
  if (!path.posix.isAbsolute(folder) || folder.length > maxFolder || !plain || message === '') {
    return null;
  }
  const prompt = `${newPrompt}\n\n${message}`;
  return `claude://code/new?q=${encodeURIComponent(prompt)}&folder=${encodeURIComponent(folder)}`;
}

/**
 * How to continue a run in the Claude desktop app, and the link for it: its own session while
 * Claude Code keeps it, else a new session in its folder with its last message. `null` when neither
 * is possible.
 */
export function continueLink(
  info: SessionInfo,
): { readonly mode: 'resume' | 'new'; readonly link: string } | null {
  const resume = info.kept ? resumeLink(info.session) : null;
  if (resume !== null) {
    return { mode: 'resume', link: resume };
  }
  const fresh = newSessionLink(info.folder, info.last);
  return fresh === null ? null : { mode: 'new', link: fresh };
}
