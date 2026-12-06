import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@gears-frontx/ui-kit';
import type { ReactNode } from 'react';
import styles from './app.module.css';

export function WidgetCard({
  title,
  period,
  icon,
  action,
  reader,
  children,
}: {
  readonly title: string;
  /** What the widget counts, under the title; the cards of the Time tracker leave it out. */
  readonly period?: string;
  /** A small picture before the title. */
  readonly icon?: ReactNode;
  /** A control at the end of the header, level with the title. */
  readonly action?: ReactNode;
  /** The body is text to read: it is a stop of its own for the keyboard, which scrolls it. */
  readonly reader?: boolean;
  readonly children: ReactNode;
}): ReactNode {
  return (
    <Card className={styles.widgetCard}>
      <CardHeader>
        <CardTitle render={<h2 />}>
          {icon === undefined ? null : (
            <span className={styles.widgetIcon} aria-hidden="true">
              {icon}
            </span>
          )}
          {title}
        </CardTitle>
        {period === undefined ? null : <CardDescription>{period}</CardDescription>}
        {action === undefined ? null : <CardAction>{action}</CardAction>}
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
