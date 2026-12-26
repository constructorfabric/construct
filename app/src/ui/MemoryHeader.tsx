import { Button, Heading } from '@gears-frontx/ui-kit';
import { ArrowLeft } from 'lucide-react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import type { Thing } from './memory-model';
import { pathLabel } from './memory-text';

/**
 * The top of a thing's page: the way back to the list, named by the list the thing is in, and under
 * it the thing's name with what the person does with the page at the end of its row.
 */
export function MemoryHeader({
  thing,
  title,
  actions,
  onBack,
}: {
  /** `undefined` while the thing is not known. */
  readonly thing: Pick<Thing, 'kind' | 'space'> | undefined;
  readonly title: string | undefined;
  readonly actions?: ReactNode;
  readonly onBack: () => void;
}): ReactNode {
  const list = pathLabel(thing);
  return (
    <header className={styles.thingHeader}>
      <Button
        id="memory-back"
        variant="ghost"
        size="sm"
        className={styles.thingBack}
        aria-label={t('MemoryPage.BackTo', { list })}
        icon={<ArrowLeft aria-hidden />}
        onClick={onBack}
      >
        {list}
      </Button>
      {title !== undefined && (
        <div className={styles.thingTitleRow}>
          <Heading typography="display" render={<h1 />} className={styles.thingTitle}>
            {title}
          </Heading>
          {actions}
        </div>
      )}
    </header>
  );
}
