import { mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { isRecord } from './agent-json';
import { webAddress } from './external';
import type { Bookmark, Bookmarks } from './web-browser';

/** The most pages the person can keep, and the longest title one keeps. */
export const maxBookmarks = 500;
export const maxTitleChars = 200;

/** What the file holds, checked: pages with a web address and a title, each kept once. */
export function parseBookmarks(raw: unknown): Bookmark[] {
  const items = isRecord(raw) && Array.isArray(raw.bookmarks) ? (raw.bookmarks as unknown[]) : [];
  const kept: Bookmark[] = [];
  for (const item of items) {
    if (!isRecord(item)) {
      continue;
    }
    const url = webAddress(item.url);
    if (url === null || kept.some((each) => each.url === url)) {
      continue;
    }
    const title = typeof item.title === 'string' ? item.title.trim().slice(0, maxTitleChars) : '';
    kept.push({ title: title === '' ? url : title, url });
    if (kept.length === maxBookmarks) {
      break;
    }
  }
  return kept;
}

/**
 * The person's bookmarks, kept in one file of the app's own data folder. The file is read once; an
 * unreadable or wrong one is an empty list, which the next change replaces. A change that cannot be
 * written still holds until the app quits.
 */
export class FileBookmarks implements Bookmarks {
  private items: Bookmark[] | null = null;

  constructor(private readonly file: string) {}

  list(): readonly Bookmark[] {
    if (this.items === null) {
      try {
        this.items = parseBookmarks(JSON.parse(readFileSync(this.file, 'utf8')));
      } catch {
        this.items = [];
      }
    }
    return this.items;
  }

  toggle(address: string, title: string): void {
    const url = webAddress(address);
    if (url === null) {
      return;
    }
    const items = this.list();
    const kept = items.some((each) => each.url === url);
    if (kept) {
      this.items = items.filter((each) => each.url !== url);
    } else if (items.length < maxBookmarks) {
      const name = title.trim().slice(0, maxTitleChars);
      this.items = [...items, { title: name === '' ? url : name, url }];
    } else {
      return;
    }
    this.save();
  }

  private save(): void {
    try {
      mkdirSync(path.dirname(this.file), { recursive: true });
      const temporary = `${this.file}.tmp`;
      writeFileSync(temporary, JSON.stringify({ version: 1, bookmarks: this.items }), {
        mode: 0o600,
      });
      renameSync(temporary, this.file);
    } catch (error) {
      console.error('the bookmarks could not be saved', error);
    }
  }
}
