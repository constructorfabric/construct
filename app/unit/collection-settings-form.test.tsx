import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { CollectionSettingsForm } from '../src/ui/CollectionSettingsForm';
import { settingsResult } from './settings-result';

function form(answered: boolean): string {
  const loaded = settingsResult(true, answered);
  return renderToStaticMarkup(
    <CollectionSettingsForm
      settings={loaded.collection}
      reads={loaded.reads}
      supportsScreen
      status={null}
      notice={null}
      resumeRefused={null}
      answered={answered}
      onAsk={vi.fn()}
      onSettings={vi.fn()}
    />,
  );
}

describe('CollectionSettingsForm', () => {
  it.each([
    { answered: false, master: 'false', coding: '2 tools · none on', unanswered: true },
    { answered: true, master: 'true', coding: '2 tools · 2 on', unanswered: false },
  ])(
    'with the question answered $answered the saved switches show as $coding',
    ({ answered, master, coding, unanswered }) => {
      const markup = form(answered);
      expect(markup).toMatch(new RegExp(`role="switch"[^>]*aria-checked="${master}"`));
      expect(markup).toContain(coding);
      expect(markup.includes('id="collection-unanswered"')).toBe(unanswered);
    },
  );
});
