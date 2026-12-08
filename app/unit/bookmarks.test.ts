import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { FileBookmarks, maxBookmarks, maxTitleChars, parseBookmarks } from '../src/bookmarks';

let dir = '';
beforeEach(() => {
  dir = mkdtempSync(path.join(tmpdir(), 'cb-bookmarks-'));
});
afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

describe('parseBookmarks', () => {
  it('keeps the pages with a web address, each once, titled by the address when untitled', () => {
    expect(
      parseBookmarks({
        bookmarks: [
          { title: ' First ', url: 'https://example.com/a' },
          { title: 'Again', url: 'https://example.com/a' },
          { title: 'File', url: 'file:///etc/hosts' },
          { title: 'Script', url: 'javascript:alert(1)' },
          { title: 7, url: 'http://example.com/b' },
          { url: 42 },
          'text',
          null,
        ],
      }),
    ).toEqual([
      { title: 'First', url: 'https://example.com/a' },
      { title: 'http://example.com/b', url: 'http://example.com/b' },
    ]);
  });

  it('is empty for what is not a list, and keeps at most so many pages and so long titles', () => {
    for (const raw of [null, 'text', 3, [], {}, { bookmarks: 'x' }]) {
      expect(parseBookmarks(raw)).toEqual([]);
    }
    const many = Array.from({ length: maxBookmarks + 20 }, (_, index) => ({
      title: 'x'.repeat(maxTitleChars + 50),
      url: `https://example.com/${index}`,
    }));
    const kept = parseBookmarks({ bookmarks: many });
    expect(kept).toHaveLength(maxBookmarks);
    expect(kept[0]?.title).toHaveLength(maxTitleChars);
  });
});

describe('FileBookmarks', () => {
  const file = () => path.join(dir, 'data', 'browser-bookmarks.json');

  it('starts empty when there is no file, and keeps and forgets a page in the file', () => {
    const bookmarks = new FileBookmarks(file());
    expect(bookmarks.list()).toEqual([]);
    bookmarks.toggle('https://example.com/a', 'A');
    bookmarks.toggle('https://example.com/b', '  ');
    expect(bookmarks.list()).toEqual([
      { title: 'A', url: 'https://example.com/a' },
      { title: 'https://example.com/b', url: 'https://example.com/b' },
    ]);
    // A new run reads the file.
    expect(new FileBookmarks(file()).list()).toEqual(bookmarks.list());
    bookmarks.toggle('https://example.com/a', 'A');
    expect(new FileBookmarks(file()).list()).toEqual([
      { title: 'https://example.com/b', url: 'https://example.com/b' },
    ]);
    expect(JSON.parse(readFileSync(file(), 'utf8'))).toMatchObject({ version: 1 });
  });

  it('keeps nothing for an address that is not a web one', () => {
    const bookmarks = new FileBookmarks(file());
    for (const address of ['', 'example.com', 'file:///etc/hosts', 'javascript:alert(1)']) {
      bookmarks.toggle(address, 'x');
    }
    expect(bookmarks.list()).toEqual([]);
  });

  it('reads a file that is not right as an empty list, and replaces it with the next change', () => {
    mkdirSync(path.dirname(file()), { recursive: true });
    writeFileSync(file(), '{not json');
    const bookmarks = new FileBookmarks(file());
    expect(bookmarks.list()).toEqual([]);
    bookmarks.toggle('https://example.com/a', 'A');
    expect(new FileBookmarks(file()).list()).toEqual([
      { title: 'A', url: 'https://example.com/a' },
    ]);
  });

  it('holds a change that could not be written, and does not throw', () => {
    // The folder of the file is a file.
    writeFileSync(path.join(dir, 'data'), '');
    const bookmarks = new FileBookmarks(file());
    expect(() => {
      bookmarks.toggle('https://example.com/a', 'A');
    }).not.toThrow();
    expect(bookmarks.list()).toEqual([{ title: 'A', url: 'https://example.com/a' }]);
  });

  it('stops at the most pages', () => {
    const bookmarks = new FileBookmarks(file());
    for (let index = 0; index < maxBookmarks + 5; index += 1) {
      bookmarks.toggle(`https://example.com/${index}`, 'x');
    }
    expect(bookmarks.list()).toHaveLength(maxBookmarks);
  });
});
