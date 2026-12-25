import { Badge, Link, Text } from '@gears-frontx/ui-kit';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import { isThingKind } from './memory-model';
import type { Related } from './memory-model';
import { kindNoun } from './memory-text';
import { Panel, Rows } from './MemoryPanel';

/** A button that reads as a link in the text around it. */
export function TextLink({
  onClick,
  children,
}: {
  readonly onClick: () => void;
  readonly children: ReactNode;
}): ReactNode {
  return (
    <Link
      variant="inherit"
      className={styles.textLink}
      render={<button type="button" onClick={onClick} />}
    >
      {children}
    </Link>
  );
}

/** The things related to the one the page is of, each with its kind and what it is; nothing for none. */
export function MemoryRelated({
  items,
  onOpen,
}: {
  readonly items: readonly Related[];
  readonly onOpen: (id: string) => void;
}): ReactNode {
  return items.length === 0 ? null : (
    <Panel title={t('MemoryPage.Section.Related')}>
      <Rows
        items={items}
        row={(item) => (
          <>
            <span className={styles.relatedName}>
              {isThingKind(item.kind) ? (
                <TextLink
                  onClick={() => {
                    onOpen(item.id);
                  }}
                >
                  {item.name}
                </TextLink>
              ) : (
                <span>{item.name}</span>
              )}
              <Badge variant="secondary" size="xs">
                {kindNoun(item.kind, item.space)}
              </Badge>
            </span>
            {item.summary !== '' && (
              <Text typography="meta" tone="muted" render={<span />}>
                {item.summary}
              </Text>
            )}
          </>
        )}
      />
    </Panel>
  );
}
