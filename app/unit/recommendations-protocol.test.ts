import { describe, expect, it } from 'vitest';
import {
  parseRecommendationsInput,
  parseRecommendationsReply,
  recommendationsLine,
} from '../src/recommendations-protocol';

const day = { label: '2026-11-16', start: '2026-11-16T00:00:00Z', end: '2026-11-17T00:00:00Z' };

const card = {
  category: 'Automate',
  activity: 'Status reporting',
  title: 'Build a skill for status reports',
  caption: 'Status reports come back every week',
  minutes_per_week: { low: 30, high: 45 },
  why: 'The reports repeat. Tracked: Status reporting on 12 of the last 30 days.',
};

const done = (recommendations: readonly unknown[]): string =>
  JSON.stringify({ ok: true, state: 'done', recommendations });

describe('the input of recommendations', () => {
  it('is the days and nothing else', () => {
    expect(parseRecommendationsInput({ days: [day] })).toEqual({ days: [day] });
    expect(parseRecommendationsInput({ days: [day], widget: 'x' })).toBeNull();
    expect(parseRecommendationsInput({ days: [] })).toBeNull();
    expect(parseRecommendationsInput({ days: [{ ...day, start: 'yesterday' }] })).toBeNull();
    expect(parseRecommendationsInput({})).toBeNull();
    expect(parseRecommendationsInput(null)).toBeNull();
  });

  it('is sent as the agent takes it', () => {
    expect(recommendationsLine({ days: [day] })).toBe(
      `recommendations ${JSON.stringify({ days: [day] })}`,
    );
  });
});

describe('the reply to recommendations', () => {
  it('gives the cards with their numbers', () => {
    expect(parseRecommendationsReply(done([card]))).toEqual({
      ok: true,
      state: 'done',
      recommendations: [
        {
          category: 'Automate',
          activity: 'Status reporting',
          title: 'Build a skill for status reports',
          low: 30,
          high: 45,
          why: 'The reports repeat. Tracked: Status reporting on 12 of the last 30 days.',
        },
      ],
    });
  });

  it('reads a card with no caption, which the agent no longer sends', () => {
    const { caption, ...bare } = card;
    expect(caption).toBeTypeOf('string');
    expect(parseRecommendationsReply(done([bare]))).toMatchObject({
      ok: true,
      recommendations: [{ activity: 'Status reporting', low: 30, high: 45 }],
    });
  });

  it('gives an empty list when too little recurs, and the wait while the model is asked', () => {
    expect(parseRecommendationsReply(done([]))).toEqual({
      ok: true,
      state: 'done',
      recommendations: [],
    });
    expect(
      parseRecommendationsReply(
        JSON.stringify({ ok: true, state: 'working', recommendations: [] }),
      ),
    ).toEqual({ ok: true, state: 'working', recommendations: [] });
  });

  it('takes the agent error, and tells the history being built from the rest', () => {
    expect(parseRecommendationsReply('{"error":"unknown command"}')).toEqual({
      ok: false,
      error: 'unknown command',
    });
    expect(parseRecommendationsReply('{"error":"the activity time is being built"}')).toEqual({
      ok: false,
      error: 'the activity time is being built',
      reading: true,
    });
  });

  it('refuses a reply that is not in the form agreed', () => {
    for (const reply of [
      '[]',
      '{"state":"done"}',
      JSON.stringify({ ok: true, state: 'later', recommendations: [] }),
      // More than three.
      done([card, card, card, card]),
      // A category the agent does not name.
      done([{ ...card, category: 'Delegate' }]),
      // A range upside down, or a number that cannot count.
      done([{ ...card, minutes_per_week: { low: 45, high: 30 } }]),
      done([{ ...card, minutes_per_week: { low: -1, high: 30 } }]),
      done([{ ...card, minutes_per_week: undefined }]),
      // No text where a card needs it.
      done([{ ...card, title: ' ' }]),
      done([{ ...card, why: undefined }]),
      done(['a card']),
    ]) {
      expect(() => parseRecommendationsReply(reply), reply).toThrow();
    }
  });
});
