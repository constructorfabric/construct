import {
  SidebarMenuAction,
  SidebarMenuButton,
  SidebarMenuItem,
  Tooltip,
  TooltipContent,
  TooltipTrigger,
  VisuallyHidden,
} from '@gears-frontx/ui-kit';
import type { ReactNode } from 'react';
import styles from './components.module.css';

export interface MenuItemAction {
  /** The name a screen reader gives the action: its icon says nothing. */
  readonly label: string;
  readonly icon: ReactNode;
  readonly onSelect: () => void;
}

interface MenuItemProps {
  readonly id?: string;
  readonly icon: ReactNode;
  readonly label: string;
  /** The page or the row the person is on: it is filled and marked as the current one. */
  readonly active?: boolean;
  /** What `aria-current` says of an active item: a page of the menu, or one row of a list. */
  readonly ariaCurrent?: 'page' | 'true';
  /** A button at the end of the item, beside the item's own button. */
  readonly action?: MenuItemAction;
  /** Switches the action off, while the item stays usable. */
  readonly actionDisabled?: boolean;
  /** A word with a sign beside the label, for what the item is doing now. */
  readonly status?: string;
  /** How many things wait in the page this item opens; nothing shows for none. */
  readonly count?: number;
  /** Text for a tooltip that a hover or the keyboard focus opens, for a label that may be cut. */
  readonly hint?: string;
  /** Only the icon shows, in the sidebar's rail: the label is in the tooltip and for a screen reader. */
  readonly compact?: boolean;
  readonly onSelect: () => void;
}

/**
 * One item of the sidebar: an icon and a label, on the grid every sidebar row shares. A label
 * longer than the item ends with an ellipsis; `hint` shows the whole of it.
 */
export function MenuItem({
  id,
  icon,
  label,
  active = false,
  ariaCurrent = 'page',
  action,
  actionDisabled = false,
  status,
  count = 0,
  hint,
  compact = false,
  onSelect,
}: MenuItemProps): ReactNode {
  const tip = hint ?? (compact ? label : undefined);
  const button = (
    <SidebarMenuButton
      isActive={active}
      render={
        <button
          id={id}
          type="button"
          className={styles.row}
          aria-current={active ? ariaCurrent : undefined}
          onClick={onSelect}
        />
      }
    >
      {icon}
      {compact ? (
        <VisuallyHidden>{count > 0 ? `${label}, ${count}` : label}</VisuallyHidden>
      ) : (
        <span className={styles.rowLabel}>{label}</span>
      )}
      {count > 0 && (
        <span
          className={compact ? styles.rowCountCompact : styles.rowCount}
          data-row-count
          aria-hidden={compact ? true : undefined}
          aria-label={compact ? undefined : String(count)}
        >
          {count}
        </span>
      )}
      {status === undefined ? null : (
        <span className={styles.rowStatus} data-row-status>
          <span className={styles.rowStatusSign} aria-hidden />
          {status}
        </span>
      )}
    </SidebarMenuButton>
  );
  return (
    <SidebarMenuItem>
      {tip === undefined ? (
        button
      ) : (
        <Tooltip>
          <TooltipTrigger render={button} />
          <TooltipContent side="right">{tip}</TooltipContent>
        </Tooltip>
      )}
      {action === undefined ? null : (
        <SidebarMenuAction
          className={styles.action}
          aria-label={action.label}
          disabled={actionDisabled}
          onClick={action.onSelect}
        >
          {action.icon}
        </SidebarMenuAction>
      )}
    </SidebarMenuItem>
  );
}
