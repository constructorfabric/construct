import { describe, expect, it } from 'vitest';
import { createReadOrder } from '../src/ui/read-order';

describe('the order of the agent answers a page shows', () => {
  it('shows the answer of a read when nothing else happened', () => {
    const order = createReadOrder();
    const read = order.begin();
    expect(read.sameReach()).toBe(true);
    expect(read.shows()).toBe(true);
  });

  it('shows the answers in the order the reads went out', () => {
    const order = createReadOrder();
    const first = order.begin();
    const second = order.begin();
    expect(first.shows()).toBe(true);
    expect(second.shows()).toBe(true);
  });

  it('drops the answer of a read when one that went out later has already been shown', () => {
    // A poll goes out, the person dismisses, the read after the Dismiss goes out and answers
    // first: the slow poll must not bring back the card the later read no longer has.
    const order = createReadOrder();
    const poll = order.begin();
    const afterDismiss = order.begin();
    expect(afterDismiss.shows()).toBe(true);
    expect(poll.shows()).toBe(false);
  });

  it('drops the answer of a read whose agent has since stopped or come back', () => {
    const order = createReadOrder();
    const before = order.begin();
    order.reachChanged();
    expect(before.sameReach()).toBe(false);
    expect(before.shows()).toBe(false);
  });

  it('shows a read that went out after the reach changed', () => {
    const order = createReadOrder();
    const before = order.begin();
    order.reachChanged();
    const after = order.begin();
    expect(after.sameReach()).toBe(true);
    expect(after.shows()).toBe(true);
    expect(before.shows()).toBe(false);
  });

  it('keeps asking the reach of a read whose answer was not shown', () => {
    const order = createReadOrder();
    const older = order.begin();
    const newer = order.begin();
    expect(newer.shows()).toBe(true);
    expect(older.shows()).toBe(false);
    expect(older.sameReach()).toBe(true);
  });
});
