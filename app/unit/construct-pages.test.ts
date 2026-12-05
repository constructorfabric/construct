import { describe, expect, it } from 'vitest';
import { constructAddress, constructPage } from '../src/construct-pages';
import { webAddress } from '../src/ui/markdown/web-address';

describe('the pages a construct:// address names', () => {
  it('knows the pages of the app and nothing else', () => {
    expect(constructPage('construct://plan')).toBe('plan');
    expect(constructPage('construct://Time-Tracker/')).toBe('time-tracker');
    expect(constructPage(' construct://projects ')).toBe('projects');
    for (const raw of [
      'construct://nowhere',
      'construct://plan/day',
      'construct://plan?x=1',
      'construct://me@plan',
      'construct:plan',
      'https://plan',
      '',
      undefined,
    ]) {
      expect(constructPage(raw), String(raw)).toBeNull();
    }
  });

  it('gives the address of a page in one form', () => {
    expect(constructAddress('glasshouse')).toBe('construct://glasshouse');
  });

  it('lets an answer link to a page of the app, as it does to a web address', () => {
    expect(webAddress('construct://Plan/')).toBe('construct://plan');
    expect(webAddress('construct://nowhere')).toBeNull();
  });
});
