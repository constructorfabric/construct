import { Button } from '@gears-frontx/ui-kit';
import { useEffect, useRef } from 'react';
import type { ReactNode } from 'react';
import type { Bounds, GlasshouseProblem } from '../glasshouse';
import { t } from '../translation';
import styles from './browser-box.module.css';

const problemTexts = {
  'not-found': 'Glasshouse.Problem.NotFound',
  refused: 'Glasshouse.Problem.Refused',
  offline: 'Glasshouse.Problem.Offline',
  certificate: 'Glasshouse.Problem.Certificate',
  crashed: 'Glasshouse.Problem.Crashed',
  other: 'Glasshouse.Problem.Other',
} as const satisfies Record<GlasshouseProblem['kind'], string>;

/** The class of a text shown in the box in place of the page. */
export const boxMessage = styles.message;

/**
 * The box a web page of the main process is drawn over: the Glasshouse page's and the link
 * panel's. It tells the main process where the box is, whenever it moves or changes size, and takes
 * the page off the window when it goes. In place of a page that cannot open, it says why and
 * offers Reload.
 */
export function BrowserBox({
  id,
  problem,
  show,
  hide,
  reload,
  children,
}: {
  /** The prefix of the ids in the box: `<id>-problem`. */
  readonly id: string;
  readonly problem: GlasshouseProblem | null;
  /** Called with the box each time it moves or changes size; keep it the same function. */
  readonly show: (bounds: Bounds) => void;
  /** Called when the box goes; keep it the same function. */
  readonly hide: () => void;
  readonly reload: () => void;
  readonly children?: ReactNode;
}): ReactNode {
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const element = box.current;
    if (element === null) {
      return undefined;
    }
    let frame: number | undefined;
    const place = (): void => {
      if (frame !== undefined) return;
      frame = requestAnimationFrame(() => {
        frame = undefined;
        const rect = element.getBoundingClientRect();
        show({ x: rect.x, y: rect.y, width: rect.width, height: rect.height });
      });
    };
    place();
    const observer = new ResizeObserver(place);
    observer.observe(element);
    window.addEventListener('resize', place);
    return () => {
      if (frame !== undefined) cancelAnimationFrame(frame);
      observer.disconnect();
      window.removeEventListener('resize', place);
      hide();
    };
  }, [show, hide]);

  return (
    <div ref={box} className={styles.view}>
      {problem === null ? null : (
        <div id={`${id}-problem`} role="alert" className={styles.message}>
          <p>{t(problemTexts[problem.kind])}</p>
          <Button type="button" variant="outline" size="sm" onClick={reload}>
            {t('Glasshouse.Reload')}
          </Button>
        </div>
      )}
      {children}
    </div>
  );
}
