import { spawn } from 'node:child_process';
import type { ChildProcess } from 'node:child_process';
import type { FullConfig } from '@playwright/test';

// The windows of one X display share the clipboard and the focus, which the tests read and change. So
// when several tests run at once on Linux, each worker gets a virtual display (Xvfb) of its own.

/** The displays of the workers, by their index: `:5 :6`. Unset when they use the one of the run. */
const DISPLAYS_VARIABLE = 'CONSTRUCT_TEST_DISPLAYS';

/** Starts an Xvfb on a display that is free, and says which one it took. */
async function startDisplay(): Promise<{ readonly server: ChildProcess; readonly name: string }> {
  // `-displayfd 3`: the server picks the display and writes its number there once it is ready.
  const server = spawn(
    'Xvfb',
    ['-displayfd', '3', '-screen', '0', '1280x1024x24', '-nolisten', 'tcp'],
    { stdio: ['ignore', 'ignore', 'inherit', 'pipe'] },
  );
  const name = await new Promise<string>((resolve, reject) => {
    let text = '';
    server.once('error', reject);
    server.once('exit', (code) => {
      reject(new Error(`Xvfb ended with code ${code} before it was ready`));
    });
    server.stdio[3]?.on('data', (chunk: Buffer) => {
      text += chunk.toString();
      if (text.endsWith('\n')) {
        resolve(`:${text.trim()}`);
      }
    });
  });
  return { server, name };
}

/** Playwright's global setup: the displays, when more than one worker needs them. */
export default async function startDisplays(config: FullConfig): Promise<() => void> {
  if (process.platform !== 'linux' || config.workers === 1) {
    return () => undefined;
  }
  const displays = await Promise.all(Array.from({ length: config.workers }, startDisplay));
  process.env[DISPLAYS_VARIABLE] = displays.map(({ name }) => name).join(' ');
  return () => {
    for (const { server } of displays) {
      server.kill();
    }
  };
}

/** In a worker, points everything it starts to the display of that worker. */
export function useOwnDisplay(): void {
  const index = process.env.TEST_PARALLEL_INDEX;
  const display = process.env[DISPLAYS_VARIABLE]?.split(' ')[Number(index)];
  if (index !== undefined && display !== undefined) {
    process.env.DISPLAY = display;
  }
}
