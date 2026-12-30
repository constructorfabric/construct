import type { NativeImage } from 'electron';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { captureOf } from '../src/page-capture';

const image = (empty: boolean) => ({ isEmpty: () => empty }) as NativeImage;

/** A page that answers each capture with the next of `answers`, and the last one from then on. */
function page(...answers: (() => Promise<NativeImage>)[]) {
  let asked = 0;
  return {
    capturePage: () => {
      const answer = answers[Math.min(asked, answers.length - 1)];
      asked += 1;
      return answer === undefined ? Promise.reject(new Error('no answer given')) : answer();
    },
    asked: () => asked,
  };
}
const lost = () => new Promise<NativeImage>(() => undefined);
const failed = () => Promise.reject(new Error('UnknownVizError'));
const drawn = image(false);

beforeEach(() => {
  // The timers of `node:timers/promises` are not faked by Vitest, so they are made from faked ones.
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});
vi.mock('node:timers/promises', () => ({
  setTimeout: (ms: number, value: unknown) =>
    new Promise((resolve) => {
      setTimeout(() => {
        resolve(value);
      }, ms);
    }),
}));

it.each([
  ['comes back empty', () => Promise.resolve(image(true))],
  ['fails', failed],
  ['never answers', lost],
])('asks again when a capture %s', async (_, first) => {
  const contents = page(first, () => Promise.resolve(drawn));
  const captured = captureOf(contents);
  await vi.advanceTimersByTimeAsync(2000);
  expect(await captured).toBe(drawn);
  expect(contents.asked()).toBe(2);
});

it('gives the empty picture when each capture is empty', async () => {
  const contents = page(() => Promise.resolve(image(true)));
  const captured = captureOf(contents);
  await vi.advanceTimersByTimeAsync(2000);
  expect((await captured).isEmpty()).toBe(true);
  expect(contents.asked()).toBe(6);
});

it('rejects with the error when each capture fails', async () => {
  const captured = captureOf(page(failed));
  const told = expect(captured).rejects.toThrow('UnknownVizError');
  await vi.advanceTimersByTimeAsync(2000);
  await told;
});
