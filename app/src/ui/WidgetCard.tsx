import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@gears-frontx/ui-kit';
import type { ReactNode } from 'react';
import styles from './app.module.css';

export function WidgetCard({
  title,
  period,
  reader,
  children,
}: {
  readonly title: string;
  readonly period: string;
  /** The body is text to read: it is a stop of its own for the keyboard, which scrolls it. */
  readonly reader?: boolean;
  readonly children: ReactNode;
}): ReactNode {
  return (
    <Card className={styles.widgetCard}>
      <CardHeader>
        <CardTitle render={<h2 />}>{title}</CardTitle>
        <CardDescription>{period}</CardDescription>
      </CardHeader>
      <CardContent
        className={
          reader === true ? `${styles.widgetBody} ${styles.widgetReader}` : styles.widgetBody
        }
        {...(reader === true ? { tabIndex: 0, role: 'region', 'aria-label': title } : {})}
      >
        {children}
      </CardContent>
    </Card>
  );
}
