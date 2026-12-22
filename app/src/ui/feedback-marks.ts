import type { FeedbackMark } from '../feedback-protocol';

export type Box = Extract<FeedbackMark, { readonly kind: 'highlight' | 'crop' }>;
export type Stroke = Extract<FeedbackMark, { readonly kind: 'pen' }>;
export interface Point {
  readonly x: number;
  readonly y: number;
}
/** A side or a corner of the crop's frame, as a compass point. */
export type Side = 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w' | 'nw';

const HIGHLIGHT = '#e5484d';
const HIGHLIGHT_FILL = 'rgba(229, 72, 77, 0.08)';
// The marker paints over what is under it, in the dark of the app's text.
const MARKER = '#0f172a';
const OUTSIDE_CROP = 'rgba(15, 23, 42, 0.5)';
/** The marker's width, as a share of the picture's width. */
const MARKER_WIDTH = 1.1 / 28;
/** The smallest crop, in percent of a side. */
const MIN_CROP = 5;

/** The crop in force: the last one drawn. */
export function cropOf(marks: readonly FeedbackMark[]): Box | null {
  for (let i = marks.length - 1; i >= 0; i -= 1) {
    const mark = marks[i];
    if (mark?.kind === 'crop') {
      return mark;
    }
  }
  return null;
}

/** A mark too small to mean anything: a click, not a drag. */
export const isTiny = (mark: FeedbackMark): boolean =>
  mark.kind === 'pen'
    ? mark.points.length < 2
    : mark.kind === 'crop'
      ? mark.w < MIN_CROP || mark.h < MIN_CROP
      : mark.w < 1 || mark.h < 1;

/** The marks worth keeping: no tiny ones, and no crop that keeps the whole picture. */
export const keptMarks = (marks: readonly FeedbackMark[]): FeedbackMark[] =>
  marks.filter(
    (mark) => !isTiny(mark) && !(mark.kind === 'crop' && mark.w > 99.5 && mark.h > 99.5),
  );

const clamp = (value: number): number => Math.min(100, Math.max(0, value));

/** The box from `from` to `to`, whichever way the drag went. */
export const boxBetween = (kind: Box['kind'], from: Point, to: Point): Box => ({
  kind,
  x: Math.min(from.x, to.x),
  y: Math.min(from.y, to.y),
  w: Math.abs(to.x - from.x),
  h: Math.abs(to.y - from.y),
});

/** The side or corner of `crop` within `reach` (percent) of `point`, if any. */
export function cropSideAt(crop: Box, point: Point, reach: number): Side | null {
  const near = (a: number, b: number): boolean => Math.abs(a - b) <= reach;
  const inX = point.x >= crop.x - reach && point.x <= crop.x + crop.w + reach;
  const inY = point.y >= crop.y - reach && point.y <= crop.y + crop.h + reach;
  if (!inX || !inY) {
    return null;
  }
  const north = near(point.y, crop.y);
  const south = near(point.y, crop.y + crop.h);
  const west = near(point.x, crop.x);
  const east = near(point.x, crop.x + crop.w);
  const vertical = north ? 'n' : south ? 's' : '';
  const horizontal = west ? 'w' : east ? 'e' : '';
  const side = `${vertical}${horizontal}`;
  return side === '' ? null : (side as Side);
}

/** `crop` with its `side` dragged to `point`; each side stops short of the opposite one. */
export function dragCrop(crop: Box, side: Side, point: Point): Box {
  let left = crop.x;
  let top = crop.y;
  let right = crop.x + crop.w;
  let bottom = crop.y + crop.h;
  const p = { x: clamp(point.x), y: clamp(point.y) };
  if (side.includes('w')) {
    left = Math.min(p.x, right - MIN_CROP);
  }
  if (side.includes('e')) {
    right = Math.max(p.x, left + MIN_CROP);
  }
  if (side.includes('n')) {
    top = Math.min(p.y, bottom - MIN_CROP);
  }
  if (side.includes('s')) {
    bottom = Math.max(p.y, top + MIN_CROP);
  }
  return { kind: 'crop', x: left, y: top, w: right - left, h: bottom - top };
}

/** The crop's box in pixels of a picture `width` by `height`; the whole picture without one. */
export function cropPixels(
  marks: readonly FeedbackMark[],
  width: number,
  height: number,
): { x: number; y: number; width: number; height: number } {
  const crop = cropOf(marks);
  if (crop === null) {
    return { x: 0, y: 0, width, height };
  }
  const x = Math.round((crop.x / 100) * width);
  const y = Math.round((crop.y / 100) * height);
  return {
    x,
    y,
    width: Math.max(1, Math.round(((crop.x + crop.w) / 100) * width) - x),
    height: Math.max(1, Math.round(((crop.y + crop.h) / 100) * height) - y),
  };
}

/**
 * Draws the highlights and the marker strokes of `marks` on a picture `width` by `height`. With
 * `frame`, the crop shows as a frame with handles and the part it cuts dimmed, for the editor.
 */
export function drawMarks(
  context: CanvasRenderingContext2D,
  width: number,
  height: number,
  marks: readonly FeedbackMark[],
  frame = false,
): void {
  const px = (percent: number, side: number): number => (percent / 100) * side;
  const line = Math.max(2, width / 400);
  for (const mark of marks) {
    if (mark.kind === 'pen') {
      if (mark.points.length === 0) {
        continue;
      }
      context.save();
      context.strokeStyle = MARKER;
      context.lineWidth = width * MARKER_WIDTH;
      context.lineCap = 'round';
      context.lineJoin = 'round';
      context.beginPath();
      mark.points.forEach(([x, y], i) => {
        if (i === 0) {
          context.moveTo(px(x, width), px(y, height));
        } else {
          context.lineTo(px(x, width), px(y, height));
        }
      });
      context.stroke();
      context.restore();
    } else if (mark.kind === 'highlight') {
      const box = [
        px(mark.x, width),
        px(mark.y, height),
        px(mark.w, width),
        px(mark.h, height),
      ] as const;
      context.save();
      context.fillStyle = HIGHLIGHT_FILL;
      context.fillRect(...box);
      context.strokeStyle = HIGHLIGHT;
      context.lineWidth = line;
      context.strokeRect(...box);
      context.restore();
    }
  }
  const crop = cropOf(marks);
  if (!frame || crop === null) {
    return;
  }
  const x = px(crop.x, width);
  const y = px(crop.y, height);
  const w = px(crop.w, width);
  const h = px(crop.h, height);
  context.save();
  context.fillStyle = OUTSIDE_CROP;
  context.fillRect(0, 0, width, y);
  context.fillRect(0, y + h, width, height - y - h);
  context.fillRect(0, y, x, h);
  context.fillRect(x + w, y, width - x - w, h);
  context.strokeStyle = MARKER;
  context.lineWidth = line;
  context.strokeRect(x, y, w, h);
  context.fillStyle = MARKER;
  const handle = line * 4;
  for (const [hx, hy] of [
    [x, y],
    [x + w / 2, y],
    [x + w, y],
    [x + w, y + h / 2],
    [x + w, y + h],
    [x + w / 2, y + h],
    [x, y + h],
    [x, y + h / 2],
  ] as const) {
    context.fillRect(hx - handle / 2, hy - handle / 2, handle, handle);
  }
  context.restore();
}

/** Puts `source` with `marks` on `target`, cut to the crop: what is sent. */
export function renderMarked(
  source: HTMLCanvasElement,
  marks: readonly FeedbackMark[],
  target: HTMLCanvasElement,
): void {
  const box = cropPixels(marks, source.width, source.height);
  target.width = box.width;
  target.height = box.height;
  const context = target.getContext('2d');
  if (context === null) {
    return;
  }
  context.save();
  context.translate(-box.x, -box.y);
  context.drawImage(source, 0, 0);
  drawMarks(context, source.width, source.height, marks);
  context.restore();
}
