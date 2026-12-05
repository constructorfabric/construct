import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { Markdown } from '../src/ui/markdown';

const render = (text: string, pages?: boolean): string =>
  renderToStaticMarkup(
    <Markdown text={text} onOpenLink={() => undefined} imageLabel="image" pages={pages} />,
  );

describe('a link to a page of the app in an answer', () => {
  it('is a link where the reader opens pages', () => {
    expect(render('[plan](construct://Plan/)', true)).toContain('href="construct://plan"');
  });

  it('is plain text where the reader does not open them', () => {
    for (const html of [
      render('[plan](construct://plan)'),
      render('[plan](construct://plan)', false),
    ]) {
      expect(html).not.toContain('<a');
      expect(html).toContain('plan');
    }
  });

  it('is plain text for an address the app does not have', () => {
    const html = render('[x](construct://nowhere)', true);
    expect(html).not.toContain('<a');
    expect(html).toContain('x');
  });

  it('does not change a web link', () => {
    expect(render('[a](https://example.com/)')).toContain('href="https://example.com/"');
  });
});
