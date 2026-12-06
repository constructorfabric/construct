import type { ReactNode } from 'react';
import type { Widget } from '../dashboard-protocol';
import styles from './app.module.css';

/** The columns of the document, as the grid of fixed rows counts them. */
const columns = 12;

/**
 * Widgets that are as tall as what they hold: one row under the other in the order of the
 * document's rows, the widgets of one row side by side at the document's columns and widths.
 * The height the document gives a widget is the grid's: here the content decides it, so a long
 * list is never clipped to a few rows and a short one leaves no empty room.
 */
export function DashboardFlow({
  widgets,
  render,
}: {
  readonly widgets: readonly Widget[];
  readonly render: (widget: Widget) => ReactNode;
}): ReactNode {
  const rows = [...new Set(widgets.map(({ position }) => position.row))].sort((a, b) => a - b);
  return (
    <div className={styles.flow}>
      {widgets.map((widget) => {
        const { column, row, width, height } = widget.position;
        const start = Math.min(Math.max(column, 0), columns - 1);
        return (
          <div
            key={widget.id}
            id={`widget-${widget.id}`}
            className={styles.flowItem}
            style={{
              gridColumn: `${start + 1} / span ${Math.max(1, Math.min(width, columns - start))}`,
              gridRow: rows.indexOf(row) + 1,
            }}
            data-column={column}
            data-row={row}
            data-width={width}
            data-height={height}
          >
            {render(widget)}
          </div>
        );
      })}
    </div>
  );
}
