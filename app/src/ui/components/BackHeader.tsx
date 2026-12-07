import {
  Button,
  PageHeader,
  PageHeaderActions,
  PageHeaderContent,
  PageHeaderDescription,
  PageHeaderLeading,
  PageHeaderTitle,
} from '@gears-frontx/ui-kit';
import { ArrowLeft } from 'lucide-react';
import type { ReactNode } from 'react';
import { t } from '../../translation';
import styles from './components.module.css';

/**
 * The top of a page that was opened from another one: the way back as an arrow, named "Back" and
 * not by where it goes, and the page's title beside it, as a phone's navigation bar has them.
 * `id` marks the arrow. A page that keeps its title elsewhere leaves `title` out and gets the arrow
 * alone. The line under the title and the controls at the end are the kit's `PageHeader` slots for
 * them, so a page puts what belongs to the page itself there and not in a row of its own below.
 */
export function BackHeader({
  id,
  title,
  description,
  actions,
  typography = 'heading',
  onBack,
}: {
  readonly id: string;
  readonly title?: ReactNode;
  /** A short line under the title: what kind of page it is, its status, its age. */
  readonly description?: ReactNode;
  /** What the person does with the page: the buttons at the end of the header. */
  readonly actions?: ReactNode;
  readonly typography?: 'heading' | 'display';
  readonly onBack: () => void;
}): ReactNode {
  return (
    <PageHeader size="sm" className={styles.backHeader}>
      <PageHeaderLeading>
        <Button
          id={id}
          variant="ghost"
          aria-label={t('BackHeader.Back')}
          icon={<ArrowLeft />}
          onClick={onBack}
        />
      </PageHeaderLeading>
      {title !== undefined && (
        <PageHeaderContent>
          <PageHeaderTitle typography={typography} className={styles.backHeaderTitle}>
            {title}
          </PageHeaderTitle>
          {description !== undefined && (
            <PageHeaderDescription>{description}</PageHeaderDescription>
          )}
        </PageHeaderContent>
      )}
      {actions !== undefined && (
        <PageHeaderActions className={styles.backHeaderActions}>{actions}</PageHeaderActions>
      )}
    </PageHeader>
  );
}
