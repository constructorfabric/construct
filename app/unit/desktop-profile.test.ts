import { existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { desktopProfile } from '../src/desktop-profile';

let root: string;
beforeEach(() => {
  root = mkdtempSync(path.join(tmpdir(), 'construct-profile-'));
});
afterEach(() => rmSync(root, { recursive: true, force: true }));

it('keeps using the existing Electron profile after the rename', () => {
  const previous = path.join(root, 'Construct Browser');
  mkdirSync(previous);
  expect(desktopProfile(root)).toBe(previous);
  expect(existsSync(path.join(root, 'Construct', 'Desktop'))).toBe(false);
});

it('creates a separate desktop profile and keeps it if an old profile later appears', () => {
  const current = path.join(root, 'Construct', 'Desktop');
  expect(desktopProfile(root)).toBe(current);
  expect(existsSync(current)).toBe(true);
  mkdirSync(path.join(root, 'Construct Browser'));
  expect(desktopProfile(root)).toBe(current);
});
