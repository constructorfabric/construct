import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import type { Recommendation } from '../src/recommendations-protocol';
import { RecommendationsView, savingRange } from '../src/ui/Recommendations';

const card = (overrides: Partial<Recommendation> = {}): Recommendation => ({
  category: 'Automate',
  activity: 'Status reporting',
  title: 'Build a skill for status reports',
  low: 30,
  high: 45,
  why: 'The reports repeat. Tracked: Status reporting on 12 of the last 30 days.',
  ...overrides,
});

describe('the saving of a card', () => {
  it('is a range of minutes, or one number when the ends are the same', () => {
    expect(savingRange({ low: 30, high: 45 })).toBe('30–45');
    expect(savingRange({ low: 20, high: 20 })).toBe('20');
  });
});

describe('the Recommendations card', () => {
  it('announces the wait to a screen reader', () => {
    const out = renderToStaticMarkup(<RecommendationsView state={{ kind: 'working' }} />);
    expect(out).toMatch(/<div[^>]*role="status"[^>]*>/);
    expect(out).toContain('aria-live="polite"');
    expect(out).toContain('id="recommendations-working"');
    expect(out).toContain('Looking for work to save time on…');
  });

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
              low: 15,
              high: 30,
              why: 'Fewer, longer occurrences cut the time to pick the work up again.',
            }),
          ],
        }}
      />,
    );
    expect(out.match(/<li /g)).toHaveLength(2);
    expect(out).toContain('Insights &amp; recommendations');
    expect(out).toContain('Based on your task patterns for the last 30 days');
    expect(out).toContain('Automate');
    expect(out).toContain('Consolidate');
    expect(out).toContain('Build a skill for status reports');
    expect(out).toContain('Estimated time saved');
    expect(out).toContain('<strong>30–45</strong><span>min / week</span>');
    expect(out).toContain('<strong>15–30</strong><span>min / week</span>');
    // The three cards take the design's colours in turn.
    expect(out).toContain('data-tone="blue"');
    expect(out).toContain('data-tone="teal"');
    expect(out).toContain('About these insights');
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
    expect(empty).toContain('Getting to know your work patterns.');
    expect(empty).toContain('Recommendations will appear as more activity is tracked.');
    expect(empty).not.toContain('<li');
    expect(empty).not.toContain('About these insights');
    const working = renderToStaticMarkup(<RecommendationsView state={{ kind: 'working' }} />);
    expect(working).toContain('Looking for work to save time on…');
    expect(working).not.toContain('Getting to know your work patterns.');
  });

  it('leaves the card out when the agent cannot give recommendations', () => {
    expect(renderToStaticMarkup(<RecommendationsView state={{ kind: 'unavailable' }} />)).toBe('');
  });
});
