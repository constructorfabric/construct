import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { PasskeyNotice } from '../src/ui/PasskeyNotice';

const markup = renderToStaticMarkup(
  <PasskeyNotice
    id="browser-passkey"
    openLabel="Open in system browser"
    onOpenOutside={() => undefined}
  />,
);

describe('the notice about a passkey', () => {
  it('is one sentence with the button that opens the page in the system browser', () => {
    expect(markup).toContain('id="browser-passkey"');
    expect(markup).toContain('This page asks for a passkey, which this window cannot use yet.');
    expect(markup).toContain('Open in system browser');
    // The sentence says it in a live region, and nothing else of the notice does.
    expect(markup.match(/role="status"/g)).toHaveLength(1);
  });

  it('keeps what works here and what needs a signed build behind a closed Details', () => {
    expect(markup).toMatch(
      /<button[^>]*aria-expanded="false"[^>]*aria-controls="browser-passkey-details"/,
    );
    // The text is there for the button to point at, and hidden until it is opened.
    expect(markup).toMatch(/<p id="browser-passkey-details"[^>]*hidden=""/);
    expect(markup).toContain('A USB security key that asks for no PIN works here');
    expect(markup).toContain('signed build');
  });
});
