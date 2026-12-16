import { existsSync, renameSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMarkup, systemMarkup } from '../src/feedback-markup';
import type { MarkupSystem } from '../src/feedback-markup';

const png = (text: string): string => Buffer.from(text).toString('base64');

/** A system with files in memory, where the test says what the watch sees. */
function fakeSystem(): {
  readonly system: MarkupSystem;
  readonly files: Map<string, Buffer>;
  readonly opened: string[];
  readonly removed: string[];
  readonly touch: (name: string | null) => void;
  readonly watching: () => boolean;
} {
  const files = new Map<string, Buffer>();
  const opened: string[] = [];
  const removed: string[] = [];
  let listener: ((name: string | null) => void) | null = null;
  let folders = 0;
  return {
    files,
    opened,
    removed,
    touch: (name) => listener?.(name),
    watching: () => listener !== null,
    system: {
      makeFolder: () => {
        folders += 1;
        return folders === 1 ? '/tmp/marked' : `/tmp/marked-${String(folders)}`;
      },
      removeFolder: (folder) => removed.push(folder),
      write: (file, bytes) => files.set(file, bytes),
      read: (file) => {
        const bytes = files.get(file);
        if (bytes === undefined) {
          throw new Error('no such file');
        }
        return bytes;
      },
      open: (file) => {
        opened.push(file);
        return Promise.resolve();
      },
      watch: (_folder, next) => {
        listener = next;
        return () => {
          listener = null;
        };
      },
    },
  };
}

describe('createMarkup', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('saves the picture to a file and opens that file', async () => {
    const fake = fakeSystem();
    const markup = createMarkup(vi.fn(), vi.fn(), fake.system);
    await markup.start(png('first'));
    expect(fake.opened).toEqual(['/tmp/marked/screenshot.png']);
    expect(fake.files.get('/tmp/marked/screenshot.png')?.toString()).toBe('first');
  });

  it('gives the new picture when the file changes', async () => {
    const fake = fakeSystem();
    const changed = vi.fn();
    const markup = createMarkup(changed, vi.fn(), fake.system);
    await markup.start(png('first'));

    fake.files.set('/tmp/marked/screenshot.png', Buffer.from('marked up'));
    fake.touch('screenshot.png');
    await vi.advanceTimersByTimeAsync(299);
    expect(changed).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);

    expect(changed).toHaveBeenCalledTimes(1);
    expect(changed).toHaveBeenCalledWith(png('marked up'));
  });

  it('reads once, 300 ms after the last write of a save', async () => {
    const fake = fakeSystem();
    const changed = vi.fn();
    const markup = createMarkup(changed, vi.fn(), fake.system);
    await markup.start(png('first'));

    fake.files.set('/tmp/marked/screenshot.png', Buffer.from('half'));
    fake.touch('screenshot.png');
    await vi.advanceTimersByTimeAsync(200);
    fake.files.set('/tmp/marked/screenshot.png', Buffer.from('whole'));
    fake.touch('screenshot.png');
    await vi.advanceTimersByTimeAsync(200);
    // 400 ms after the first write, 200 after the last: still waiting.
    expect(changed).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(100);

    expect(changed.mock.calls).toEqual([[png('whole')]]);
  });

  it('gives each later change as well', async () => {
    const fake = fakeSystem();
    const changed = vi.fn();
    const markup = createMarkup(changed, vi.fn(), fake.system);
    await markup.start(png('first'));
    for (const text of ['one', 'two']) {
      fake.files.set('/tmp/marked/screenshot.png', Buffer.from(text));
      fake.touch('screenshot.png');
      await vi.advanceTimersByTimeAsync(1000);
    }
    expect(changed.mock.calls).toEqual([[png('one')], [png('two')]]);
  });

  it('ignores a change of another file in the folder', async () => {
    const fake = fakeSystem();
    const changed = vi.fn();
    const markup = createMarkup(changed, vi.fn(), fake.system);
    await markup.start(png('first'));
    // The picture itself differs, but only a foreign name was touched.
    fake.files.set('/tmp/marked/screenshot.png', Buffer.from('different'));
    fake.touch('.screenshot.png.sb-1234');
    await vi.advanceTimersByTimeAsync(1000);
    expect(changed).not.toHaveBeenCalled();
  });

  it('gives nothing for a save that left the picture as it was', async () => {
    const fake = fakeSystem();
    const changed = vi.fn();
    const markup = createMarkup(changed, vi.fn(), fake.system);
    await markup.start(png('first'));
    fake.touch('screenshot.png');
    await vi.advanceTimersByTimeAsync(1000);
    expect(changed).not.toHaveBeenCalled();
  });

  it('replaces the earlier picture when started again: its folder goes, the new one is watched', async () => {
    const fake = fakeSystem();
    const changed = vi.fn();
    const markup = createMarkup(changed, vi.fn(), fake.system);
    await markup.start(png('first'));
    await markup.start(png('second'));
    expect(fake.removed).toEqual(['/tmp/marked']);
    expect(fake.opened).toEqual(['/tmp/marked/screenshot.png', '/tmp/marked-2/screenshot.png']);
    fake.files.set('/tmp/marked-2/screenshot.png', Buffer.from('changed'));
    fake.touch('screenshot.png');
    await vi.advanceTimersByTimeAsync(1000);
    expect(changed.mock.calls).toEqual([[png('changed')]]);
  });

  it('leaves the newer picture alone when the earlier one fails to open after it', async () => {
    const fake = fakeSystem();
    const changed = vi.fn();
    let failFirst: (error: Error) => void = () => undefined;
    let opens = 0;
    const markup = createMarkup(changed, vi.fn(), {
      ...fake.system,
      open: (file) => {
        opens += 1;
        if (opens === 1) {
          return new Promise<void>((_resolve, reject) => {
            failFirst = reject;
          });
        }
        return fake.system.open(file);
      },
    });
    const first = markup.start(png('first'));
    await markup.start(png('second'));
    failFirst(new Error('the file is gone'));
    // The earlier click is not told of a failure the newer one made.
    await expect(first).resolves.toBeUndefined();

    fake.files.set('/tmp/marked-2/screenshot.png', Buffer.from('changed'));
    fake.touch('screenshot.png');
    await vi.advanceTimersByTimeAsync(1000);
    expect(changed.mock.calls).toEqual([[png('changed')]]);
    expect(fake.removed).toEqual(['/tmp/marked']);
  });

  it('reports a file it cannot read, and reads it again at the next change', async () => {
    const fake = fakeSystem();
    const changed = vi.fn();
    const failed = vi.fn();
    const markup = createMarkup(changed, failed, fake.system);
    await markup.start(png('first'));
    fake.files.delete('/tmp/marked/screenshot.png');
    fake.touch('screenshot.png');
    await vi.advanceTimersByTimeAsync(1000);
    expect(failed).toHaveBeenCalledTimes(1);
    fake.files.set('/tmp/marked/screenshot.png', Buffer.from('back'));
    fake.touch('screenshot.png');
    await vi.advanceTimersByTimeAsync(1000);
    expect(changed).toHaveBeenCalledWith(png('back'));
  });

  it('stops watching and removes the file when stopped, and gives nothing after', async () => {
    const fake = fakeSystem();
    const changed = vi.fn();
    const markup = createMarkup(changed, vi.fn(), fake.system);
    await markup.start(png('first'));
    fake.files.set('/tmp/marked/screenshot.png', Buffer.from('late'));
    fake.touch('screenshot.png');
    markup.stop();
    await vi.advanceTimersByTimeAsync(1000);
    expect(changed).not.toHaveBeenCalled();
    expect(fake.watching()).toBe(false);
    expect(fake.removed).toEqual(['/tmp/marked']);
  });

  it('cleans up and rejects when Preview cannot be opened', async () => {
    const fake = fakeSystem();
    const markup = createMarkup(vi.fn(), vi.fn(), {
      ...fake.system,
      open: () => Promise.reject(new Error('no Preview')),
    });
    await expect(markup.start(png('first'))).rejects.toThrow('no Preview');
    expect(fake.watching()).toBe(false);
    expect(fake.removed).toEqual(['/tmp/marked']);
  });
});

describe('createMarkup on real files', () => {
  const closers: (() => void)[] = [];
  afterEach(() => {
    for (const close of closers.splice(0)) {
      close();
    }
  });

  /** Opens a picture on the real system, with Preview left out; the folder is where it lands. */
  async function opened(): Promise<{ folder: string; changed: Promise<string> }> {
    let folder = '';
    let resolve: (png: string) => void = () => undefined;
    const changed = new Promise<string>((done) => {
      resolve = done;
    });
    const markup = createMarkup(resolve, () => undefined, {
      ...systemMarkup,
      makeFolder: () => {
        folder = systemMarkup.makeFolder();
        return folder;
      },
      open: () => Promise.resolve(),
    });
    closers.push(() => {
      markup.stop();
    });
    await markup.start(png('before'));
    return { folder, changed };
  }

  it('gives the picture a program wrote over the file', async () => {
    const { folder, changed } = await opened();
    writeFileSync(path.join(folder, 'screenshot.png'), 'after');
    expect(await changed).toBe(png('after'));
  });

  it('gives the picture a program saved by replacing the file, as Preview does', async () => {
    const { folder, changed } = await opened();
    writeFileSync(path.join(folder, '.screenshot.png.tmp'), 'replaced');
    renameSync(path.join(folder, '.screenshot.png.tmp'), path.join(folder, 'screenshot.png'));
    expect(await changed).toBe(png('replaced'));
  });

  it('removes the folder when stopped', async () => {
    let folder = '';
    const markup = createMarkup(vi.fn(), vi.fn(), {
      ...systemMarkup,
      makeFolder: () => {
        folder = systemMarkup.makeFolder();
        return folder;
      },
      open: () => Promise.resolve(),
    });
    await markup.start(png('before'));
    expect(existsSync(folder)).toBe(true);
    markup.stop();
    expect(existsSync(folder)).toBe(false);
  });
});
