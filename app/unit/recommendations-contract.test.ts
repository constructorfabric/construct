import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { parseRecommendationsReply } from '../src/recommendations-protocol';

/**
 * The reply the agent gives on its socket, as its own test (`recommendation_cards.rs`) checks it
 * word for word: the page must read what the agent really writes, not only what a stand-in does.
 */
const reply = readFileSync(
  new URL('../../agent/tests/fixtures/recommendations-reply.json', import.meta.url),
  'utf8',
);

describe('the reply of the agent to recommendations', () => {
  it('is read as the three cards, each with its saving and its reason', () => {
    const result = parseRecommendationsReply(reply);
    expect(result.ok).toBe(true);
    if (!result.ok) {
      return;
    }
    expect(result.state).toBe('done');
    expect(result.recommendations.map((card) => [card.activity, card.category])).toEqual([
      ['PM review', 'Focus'],
      ['Requirements writing', 'Focus'],
      ['Status reporting', 'Automate'],
    ]);
    const [first] = result.recommendations;
    expect(first?.low).toBe(12);
    expect(first?.high).toBe(24);
    expect(first?.title).toBe('Title for PM review');
    expect(first?.why).toContain('save 12–24 min/week');
  });

  it('is the agent that names the command it answers', () => {
    // The page asks for `recommendations`; an agent that does not have the command says "unknown
    // command", and the page then leaves the card out. The agent's source is read for the name.
    const ipc = readFileSync(new URL('../../agent/src/ipc.rs', import.meta.url), 'utf8');
    expect(ipc).toContain('("recommendations", _)');
  });
});
