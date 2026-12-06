import { describe, expect, it } from 'vitest';
import { t } from '../src/translation';

describe('t', () => {
  it('reads a text', () => {
    expect(t('App.Status')).toBe('Status');
  });

  it('fills the placeholders', () => {
    expect(t('CollectionSettingsForm.Found', { count: 2, total: 5 })).toBe('2 of 5');
  });

  it('keeps a placeholder it has no value for', () => {
    expect(t('CollectionSettingsForm.Found', { count: 2 })).toBe('2 of {{total}}');
  });
});
