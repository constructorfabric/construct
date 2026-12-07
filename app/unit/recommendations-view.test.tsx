import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import type { Recommendation } from '../src/recommendations-protocol';
import { RecommendationsView, savingText } from '../src/ui/Recommendations';

const card = (overrides: Partial<Recommendation> = {}): Recommendation => ({
  category: 'Automate',
  activity: 'Status reporting',
  title: 'Build a skill for status reports',
  caption: 'Status reports come back every week',
  low: 30,
  high: 45,
  why: 'The reports repeat. Tracked: Status reporting on 12 of the last 30 days.',
  ...overrides,
});

describe('the saving of a card', () => {
  it('is a range in minutes a week, or one number when the ends are the same', () => {
    expect(savingText({ low: 30, high: 45 })).toBe('Saves 30–45 min a week');
    expect(savingText({ low: 20, high: 20 })).toBe('Saves about 20 min a week');
  });
});

describe('the Recommendations card', () => {
  it('shows each recommendation with its category, saving and a Why? with the reason', () => {
    const out = renderToStaticMarkup(
      <RecommendationsView
        state={{
          kind: 'ready',
          recommendations: [
            card(),
            card({
              category: 'Consolidate',
              activity: 'Meetings',
              title: 'Fewer, longer meeting slots',
              caption: 'Meetings are spread over many short occurrences',
              low: 15,
              high: 30,
              why: 'Fewer, longer occurrences cut the time to pick the work up again.',
            }),
          ],
        }}
      />,
    );
    expect(out.match(/<li /g)).toHaveLength(2);
    expect(out).toContain('Recommendations');
    expect(out).toContain('Automate');
    expect(out).toContain('Consolidate');
    expect(out).toContain('Build a skill for status reports');
    expect(out).toContain('Saves 30–45 min a week');
    expect(out).toContain('Saves 15–30 min a week');
    // The reason sits behind "Why?", which is a disclosure, so it is read when asked for.
    expect(out).toContain('<summary>Why?</summary>');
    expect(out).toContain('Tracked: Status reporting on 12 of the last 30 days.');
  });

  it('shows the text of a card as text, never as markup', () => {
    const out = renderToStaticMarkup(
      <RecommendationsView
        state={{
          kind: 'ready',
          recommendations: [card({ title: '<img src=x onerror=alert(1)>' })],
        }}
      />,
    );
    expect(out).not.toContain('<img');
    expect(out).toContain('&lt;img');
  });

  it('says so when nothing recurs, and waits while the agent asks the model', () => {
    const empty = renderToStaticMarkup(
      <RecommendationsView state={{ kind: 'ready', recommendations: [] }} />,
    );
    expect(empty).toContain('Nothing recurs often enough yet to recommend a change.');
    expect(empty).not.toContain('<li');
    const working = renderToStaticMarkup(<RecommendationsView state={{ kind: 'working' }} />);
    expect(working).toContain('Looking for work to save time on…');
    expect(working).not.toContain('Nothing recurs');
  });

  it('leaves the card out when the agent cannot give recommendations', () => {
    expect(renderToStaticMarkup(<RecommendationsView state={{ kind: 'unavailable' }} />)).toBe('');
  });
});
