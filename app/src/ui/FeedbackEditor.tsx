import { Button, Heading } from '@gears-frontx/ui-kit';
import { Crop, Highlighter, Square, Undo2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { PointerEvent, ReactNode } from 'react';
import type { FeedbackMark } from '../feedback-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { boxBetween, cropOf, cropSideAt, dragCrop, drawMarks, keptMarks } from './feedback-marks';
import type { Point, Side } from './feedback-marks';

type Tool = 'highlight' | 'pen' | 'crop';

/** How near a side of the crop a press must be to drag it, in percent of the picture. */
const CROP_REACH = 3;

const tools = [
  { tool: 'highlight', icon: Square, label: 'Feedback.Highlight', hint: 'Feedback.HighlightHint' },
  { tool: 'pen', icon: Highlighter, label: 'Feedback.Marker', hint: 'Feedback.MarkerHint' },
  { tool: 'crop', icon: Crop, label: 'Feedback.Crop', hint: 'Feedback.CropHint' },
] as const;

/**
 * The screenshot, large, to draw on: Highlight draws a box around a spot, the Marker paints over
 * what should not be sent, Crop drags the sides of the picture in. Done hands the marks back,
 * Cancel drops what was drawn here.
 */
export function FeedbackEditor({
  source,
  marks: initial,
  onCancel,
  onDone,
}: {
  readonly source: HTMLCanvasElement;
  readonly marks: readonly FeedbackMark[];
  readonly onCancel: () => void;
  readonly onDone: (marks: FeedbackMark[]) => void;
}): ReactNode {
  const [tool, setTool] = useState<Tool>('highlight');
  const [marks, setMarks] = useState<FeedbackMark[]>(() => [...initial]);
  const canvas = useRef<HTMLCanvasElement>(null);
  // The drag under way: where it started, or which side of the crop it moves.
  const drag = useRef<{ readonly from: Point } | { readonly side: Side } | null>(null);

  useEffect(() => {
    const target = canvas.current;
    const context = target?.getContext('2d');
    if (!target || !context) {
      return;
    }
    target.width = source.width;
    target.height = source.height;
    context.drawImage(source, 0, 0);
    drawMarks(context, source.width, source.height, marks, true);
  }, [source, marks]);

  const at = (event: PointerEvent<HTMLCanvasElement>): Point => {
    const box = event.currentTarget.getBoundingClientRect();
    const clamp = (value: number): number => Math.min(100, Math.max(0, value));
    return {
      x: clamp(((event.clientX - box.left) / box.width) * 100),
      y: clamp(((event.clientY - box.top) / box.height) * 100),
    };
  };
  const choose = (next: Tool): void => {
    setTool(next);
    if (next === 'crop' && cropOf(marks) === null) {
      setMarks((now) => [...now, { kind: 'crop', x: 0, y: 0, w: 100, h: 100 }]);
    }
  };

  const press = (event: PointerEvent<HTMLCanvasElement>): void => {
    const point = at(event);
    if (tool === 'crop') {
      const crop = cropOf(marks);
      const side = crop === null ? null : cropSideAt(crop, point, CROP_REACH);
      if (side === null) {
        return;
      }
      // The crop being dragged goes last, so that it is the one in force and the one Undo takes.
      setMarks((now) => [...now.filter((mark) => mark !== crop), crop as FeedbackMark]);
      drag.current = { side };
    } else {
      drag.current = { from: point };
      setMarks((now) => [
        ...now,
        tool === 'pen'
          ? { kind: 'pen', points: [[point.x, point.y]] }
          : boxBetween('highlight', point, point),
      ]);
    }
    event.currentTarget.setPointerCapture(event.pointerId);
  };

  const move = (event: PointerEvent<HTMLCanvasElement>): void => {
    const now = drag.current;
    if (now === null) {
      return;
    }
    const point = at(event);
    setMarks((list) => {
      const last = list[list.length - 1];
      const next =
        last === undefined
          ? undefined
          : 'side' in now
            ? last.kind === 'crop'
              ? dragCrop(last, now.side, point)
              : undefined
            : last.kind === 'pen'
              ? ({ kind: 'pen', points: [...last.points, [point.x, point.y]] } as const)
              : last.kind === 'highlight'
                ? boxBetween('highlight', now.from, point)
                : undefined;
      return next === undefined ? list : [...list.slice(0, -1), next];
    });
  };

  const release = (): void => {
    if (drag.current !== null && !('side' in drag.current)) {
      setMarks((now) => (keptMarks(now.slice(-1)).length === 0 ? now.slice(0, -1) : now));
    }
    drag.current = null;
  };

  return (
    <main className={styles.feedbackEditor}>
      <div className={styles.feedbackEditorBar}>
        <Heading typography="heading-2" render={<h1 />}>
          {t('Feedback.EditTitle')}
        </Heading>
        <Button
          variant="ghost"
          size="sm"
          disabled={marks.length === 0}
          onClick={() => {
            setMarks((now) => now.slice(0, -1));
          }}
        >
          <Undo2 aria-hidden="true" />
          {t('Feedback.Undo')}
        </Button>
        <Button
          variant="ghost"
          size="sm"
          disabled={marks.length === 0}
          onClick={() => {
            setMarks([]);
          }}
        >
          {t('Feedback.Clear')}
        </Button>
      </div>
      <div className={styles.feedbackEditorCanvas} data-tool={tool}>
        <canvas
          ref={canvas}
          role="img"
          aria-label={t('Feedback.EditCanvas')}
          onPointerDown={press}
          onPointerMove={move}
          onPointerUp={release}
          onPointerCancel={release}
        />
      </div>
      <div className={styles.feedbackEditorFoot}>
        <div role="group" aria-label={t('Feedback.Tool')} className={styles.feedbackTools}>
          {tools.map(({ tool: value, icon: Icon, label, hint }) => (
            <Button
              key={value}
              variant={tool === value ? 'default' : 'outline'}
              size="sm"
              aria-pressed={tool === value}
              title={t(hint)}
              onClick={() => {
                choose(value);
              }}
            >
              <Icon aria-hidden="true" />
              {t(label)}
            </Button>
          ))}
        </div>
        <Button variant="ghost" onClick={onCancel}>
          {t('Feedback.Cancel')}
        </Button>
        <Button
          onClick={() => {
            onDone(keptMarks(marks));
          }}
        >
          {t('Feedback.Done')}
        </Button>
      </div>
    </main>
  );
}
