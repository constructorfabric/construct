import { Button, Tooltip, TooltipContent, TooltipTrigger } from '@gears-frontx/ui-kit';
import { PanelLeftClose, PanelLeftOpen } from 'lucide-react';
import type { ReactNode } from 'react';
import { t } from '../../translation';

/** The button that narrows the sidebar to a rail of icons and widens it again. */
export function SidebarToggle({
  collapsed,
  controls,
  onToggle,
}: {
  readonly collapsed: boolean;
  /** The id of the sidebar the button narrows. */
  readonly controls: string;
  readonly onToggle: () => void;
}): ReactNode {
  const label = t(collapsed ? 'App.ExpandSidebar' : 'App.CollapseSidebar');
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            id="sidebar-toggle"
            variant="ghost"
            size="sm"
            icon={collapsed ? <PanelLeftOpen /> : <PanelLeftClose />}
            aria-label={label}
            aria-expanded={!collapsed}
            aria-controls={controls}
            onClick={onToggle}
          />
        }
      />
      <TooltipContent side="right">{label}</TooltipContent>
    </Tooltip>
  );
}
