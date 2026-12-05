import { StatusDot, VisuallyHidden } from '@gears-frontx/ui-kit';
import type { ComponentProps, ReactNode } from 'react';
import styles from './components.module.css';

/** One status row, in the sidebar and in the onboarding's connect step: a dot, a name and the state in words. */
export function StatusRow({
  id,
  state,
  tone,
  name,
  word,
  nested = false,
  compact = false,
}: {
  readonly id: string;
  readonly state: string;
  readonly tone: ComponentProps<typeof StatusDot>['tone'];
  readonly name: string;
  readonly word: string;
  /** The row belongs to a group above it: it is indented one step, under the group's name. */
  readonly nested?: boolean;
  /** Only the dot shows, in the sidebar's rail: the words are for a screen reader. */
  readonly compact?: boolean;
}): ReactNode {
  const words = (
    <>
      <span>{name}</span> <span id={`${id}-word`}>{word}</span>
    </>
  );
  return (
    <StatusDot
      id={id}
      className={[
        styles.statusLine,
        nested ? styles.statusNested : '',
        compact ? styles.statusCompact : '',
      ]
        .filter(Boolean)
        .join(' ')}
      data-state={state}
      tone={tone}
      label={compact ? <VisuallyHidden>{words}</VisuallyHidden> : words}
    />
  );
}
