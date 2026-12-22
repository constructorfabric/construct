import { describe, expect, it } from 'vitest';
import {
  boxBetween,
  cropOf,
  cropPixels,
  cropSideAt,
  dragCrop,
  keptMarks,
} from '../src/ui/feedback-marks';
import type { Box } from '../src/ui/feedback-marks';

const crop: Box = { kind: 'crop', x: 10, y: 20, w: 50, h: 40 };

describe('the marks on the feedback screenshot', () => {
  it('takes the last crop drawn as the one in force', () => {
    const later: Box = { ...crop, x: 30 };
    expect(cropOf([crop, { kind: 'highlight', x: 1, y: 1, w: 5, h: 5 }, later])).toBe(later);
    expect(cropOf([])).toBeNull();
  });

  it('drops clicks, a stroke of one point and a crop that keeps the whole picture', () => {
    const kept: Box = { kind: 'highlight', x: 1, y: 1, w: 5, h: 5 };
    expect(
      keptMarks([
        kept,
        { kind: 'highlight', x: 1, y: 1, w: 0.5, h: 5 },
        { kind: 'pen', points: [[1, 1]] },
        { kind: 'crop', x: 0, y: 0, w: 100, h: 100 },
        { kind: 'crop', x: 0, y: 0, w: 3, h: 50 },
      ]),
    ).toEqual([kept]);
  });

  it('makes the same box whichever way the drag went', () => {
    expect(boxBetween('highlight', { x: 40, y: 30 }, { x: 10, y: 50 })).toEqual({
      kind: 'highlight',
      x: 10,
      y: 30,
      w: 30,
      h: 20,
    });
  });

  it.each([
    [{ x: 10, y: 20 }, 'nw'],
    [{ x: 35, y: 20.5 }, 'n'],
    [{ x: 60, y: 40 }, 'e'],
    [{ x: 59, y: 61 }, 'se'],
    [{ x: 35, y: 40 }, null],
    [{ x: 90, y: 20 }, null],
  ] as const)('finds the side of the crop at %j: %s', (point, side) => {
    expect(cropSideAt(crop, point, 2)).toBe(side);
  });

  it('moves the dragged side, and stops it short of the opposite one', () => {
    expect(dragCrop(crop, 'w', { x: 25, y: 0 })).toEqual({ ...crop, x: 25, w: 35 });
    expect(dragCrop(crop, 'se', { x: 80, y: 90 })).toEqual({ ...crop, w: 70, h: 70 });
    expect(dragCrop(crop, 'n', { x: 0, y: 99 })).toEqual({ ...crop, y: 55, h: 5 });
    expect(dragCrop(crop, 'e', { x: 150, y: 0 })).toEqual({ ...crop, w: 90 });
  });

  it('gives the crop in pixels, or the whole picture without one', () => {
    expect(cropPixels([crop], 1000, 500)).toEqual({ x: 100, y: 100, width: 500, height: 200 });
    expect(cropPixels([], 1000, 500)).toEqual({ x: 0, y: 0, width: 1000, height: 500 });
  });
});
