import { isRecord } from './agent-json';
import type { FeedbackDraft, FeedbackMark } from './feedback-protocol';

/** The most marks a draft keeps, and points a stroke keeps: a draft comes from a page. */
const MAX_MARKS = 200;
const MAX_POINTS = 5000;

const isPercent = (value: unknown): value is number =>
  typeof value === 'number' && Number.isFinite(value) && value >= 0 && value <= 100;

function isMark(value: unknown): value is FeedbackMark {
  if (!isRecord(value)) {
    return false;
  }
  if (value.kind === 'pen') {
    return (
      Array.isArray(value.points) &&
      value.points.length <= MAX_POINTS &&
      value.points.every(
        (point: unknown) =>
          Array.isArray(point) && point.length === 2 && isPercent(point[0]) && isPercent(point[1]),
      )
    );
  }
  return (
    (value.kind === 'highlight' || value.kind === 'crop') &&
    isPercent(value.x) &&
    isPercent(value.y) &&
    isPercent(value.w) &&
    isPercent(value.h)
  );
}

/** True when `value` is a draft the feedback window can be given back. */
export function isFeedbackDraft(value: unknown): value is FeedbackDraft {
  return (
    isRecord(value) &&
    typeof value.text === 'string' &&
    (value.liked === null || typeof value.liked === 'boolean') &&
    typeof value.contact === 'boolean' &&
    typeof value.email === 'string' &&
    typeof value.shot === 'boolean' &&
    Array.isArray(value.marks) &&
    value.marks.length <= MAX_MARKS &&
    value.marks.every(isMark)
  );
}

/** An address to write back to: something, an `@`, and a name with a dot after it. */
export const isEmail = (value: string): boolean => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(value.trim());
