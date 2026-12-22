import { Button, Heading } from '@gears-frontx/ui-kit';
import { Crop, Highlighter, Minus, Plus, Square, Undo2 } from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { PointerEvent, ReactNode } from 'react';
import type { FeedbackMark } from '../feedback-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { boxBetween, cropOf, cropSideAt, dragCrop, drawMarks, keptMarks } from './feedback-marks';
import type { Point, Side } from './feedback-marks';

type Tool = 'highlight' | 'pen' | 'crop';

/** How near a side of the crop a press must be to drag it, in percent of the picture. */
const CROP_REACH = 3;

/** The zoom steps of − and +; Command or Control and a scroll zoom in between. */
const ZOOMS = [1, 1.5, 2, 3, 4] as const;
const MAX_ZOOM = 4;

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
  // The picture's size at 100%: as large as the box around it allows.
  const box = useRef<HTMLDivElement>(null);
  const [fit, setFit] = useState({ width: 0, height: 0 });
  const [zoom, setZoom] = useState(1);
  // The point of the picture that stays put while it zooms, as a share of the scrolled content,
  // and where it is in the box.
  const anchor = useRef<{ fx: number; fy: number; ax: number; ay: number } | null>(null);

  useEffect(() => {
    const element = box.current;
    if (element === null || source.width === 0 || source.height === 0) {
      return;
    }
    const measure = (): void => {
      const aspect = source.width / source.height;
      // Zoom can add scrollbars. Keep 100% tied to the full box so the
      // scrollbars cannot shrink the reference size while zooming.
      const width = Math.min(element.offsetWidth, element.offsetHeight * aspect);
      setFit({ width, height: width / aspect });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element, { box: 'border-box' });
    return () => {
      observer.disconnect();
    };
  }, [source]);

  const zoomTo = (next: number, at?: { readonly x: number; readonly y: number }): void => {
    const element = box.current;
    const clamped = Math.min(MAX_ZOOM, Math.max(1, next));
    if (element !== null) {
      const rect = element.getBoundingClientRect();
      const ax = at === undefined ? element.clientWidth / 2 : at.x - rect.left;
      const ay = at === undefined ? element.clientHeight / 2 : at.y - rect.top;
      anchor.current = {
        fx: (element.scrollLeft + ax) / element.scrollWidth,
        fy: (element.scrollTop + ay) / element.scrollHeight,
        ax,
        ay,
      };
    }
    setZoom(clamped);
  };
  const step = (direction: 1 | -1): void => {
    const next =
      direction > 0
        ? (ZOOMS.find((value) => value > zoom + 0.001) ?? MAX_ZOOM)
        : ([...ZOOMS].reverse().find((value) => value < zoom - 0.001) ?? 1);
    zoomTo(next);
  };

  // The anchored point goes back under the same place in the box once the picture has its size.
  useLayoutEffect(() => {
    const element = box.current;
    const kept = anchor.current;
    if (element === null || kept === null) {
      return;
    }
    element.scrollLeft = kept.fx * element.scrollWidth - kept.ax;
    element.scrollTop = kept.fy * element.scrollHeight - kept.ay;
    anchor.current = null;
  }, [zoom]);

  // Command or Control and a scroll (or a pinch, which comes as one) zoom around the pointer; a
  // plain scroll moves around the zoomed picture. React's wheel listener is passive, so it cannot
  // keep the page from scrolling.
  const zoomNow = useRef(zoom);
  zoomNow.current = zoom;
  useEffect(() => {
    const element = box.current;
    if (element === null) {
      return;
    }
    const wheel = (event: WheelEvent): void => {
      if (!(event.ctrlKey || event.metaKey)) {
        return;
      }
      event.preventDefault();
      zoomTo(zoomNow.current * Math.exp(-event.deltaY * 0.01), {
        x: event.clientX,
        y: event.clientY,
      });
    };
    element.addEventListener('wheel', wheel, { passive: false });
    return () => {
      element.removeEventListener('wheel', wheel);
    };
  });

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
        <div role="group" aria-label={t('Feedback.Zoom')} className={styles.feedbackZoom}>
          <Button
            variant="ghost"
            size="sm"
            aria-label={t('Feedback.ZoomOut')}
            title={t('Feedback.ZoomOut')}
            disabled={zoom <= 1}
            icon={<Minus />}
            onClick={() => {
              step(-1);
            }}
          />
          <Button
            variant="ghost"
            size="sm"
            title={t('Feedback.ZoomFit')}
            className={styles.feedbackZoomLabel}
            onClick={() => {
              zoomTo(1);
            }}
          >
            {`${String(Math.round(zoom * 100))}%`}
          </Button>
          <Button
            variant="ghost"
            size="sm"
            aria-label={t('Feedback.ZoomIn')}
            title={t('Feedback.ZoomIn')}
            disabled={zoom >= MAX_ZOOM}
            icon={<Plus />}
            onClick={() => {
              step(1);
            }}
          />
        </div>
        <span className={styles.feedbackEditorSeparator} aria-hidden="true" />
        <Button
          variant="ghost"
          size="sm"
          disabled={marks.length === 0}
          onClick={() => {
            setMarks((now) => now.slice(0, -1));
          }}
          icon={<Undo2 />}
        >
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
      <div ref={box} className={styles.feedbackEditorCanvas} data-tool={tool}>
        <canvas
          ref={canvas}
          style={
            fit.width === 0
              ? undefined
              : { width: `${String(fit.width * zoom)}px`, height: `${String(fit.height * zoom)}px` }
          }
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
              icon={<Icon />}
            >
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
