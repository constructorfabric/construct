import { Button, Card, CardContent, CardHeader, CardTitle } from '@gears-frontx/ui-kit';
import { ChevronDown, ChevronUp } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';

/** A list shows this many rows; the rest opens with "Show full history". */
const shownRows = 4;

export function Panel({
  title,
  children,
}: {
  readonly title: string;
  readonly children: ReactNode;
}): ReactNode {
  return (
    <Card className={styles.thingPanel} data-section={title}>
      <CardHeader>
        <CardTitle render={<h2 />}>{title}</CardTitle>
      </CardHeader>
      <CardContent>{children}</CardContent>
    </Card>
  );
}

/** The first rows of a list, and a button that shows the others. */
export function Rows<T extends { readonly id: string }>({
  items,
  row,
}: {
  readonly items: readonly T[];
  readonly row: (item: T) => ReactNode;
}): ReactNode {
  const [all, setAll] = useState(false);
  const hidden = items.length - shownRows;
  const shown = all || hidden <= 0 ? items : items.slice(0, shownRows);
  return (
    <>
      <ul className={styles.thingRows}>
        {shown.map((item) => (
          <li key={item.id} className={styles.thingRow}>
            {row(item)}
          </li>
        ))}
      </ul>
      {hidden > 0 && (
        <Button
          variant="link"
          size="sm"
          className={styles.showMore}
          icon={all ? <ChevronUp aria-hidden /> : <ChevronDown aria-hidden />}
          aria-expanded={all}
          onClick={() => {
            setAll(!all);
          }}
        >
          {all ? t('MemoryPage.ShowLess') : t('MemoryPage.ShowMore', { count: hidden })}
        </Button>
      )}
    </>
  );
}
