import { events, reads } from './queries/bridge';
import { useCommands } from './queries/commands';
import { Download, RefreshCw, RotateCw } from 'lucide-react';
import { useSnapshot } from './queries/snapshot';
import type { ReactNode } from 'react';

import { t } from '../translation';
import { MenuItem } from './components/MenuItem';

/** The sidebar's item for the app's update; nothing when the build does not update. */
export function UpdateItem({ compact }: { readonly compact: boolean }): ReactNode {
  const commands = useCommands();
  const check = (): void => {
    void commands.checkForUpdate();
  };
  const state = useSnapshot('update', reads().getUpdateState, events().onUpdateState) ?? {
    kind: 'off' as const,
  };
  const common = { id: 'sidebar-update', compact };
  switch (state.kind) {
    case 'off':
      return null;
    case 'ready':
      return (
        <MenuItem
          {...common}
          icon={<RotateCw aria-hidden />}
          label={t('Update.Restart')}
          onSelect={() => {
            void commands.installUpdate();
          }}
        />
      );
    case 'downloading':
      return (
        <MenuItem
          {...common}
          icon={<Download aria-hidden />}
          label={t('Update.Downloading', { version: state.version })}
          onSelect={check}
        />
      );
    case 'available':
      return (
        <MenuItem
          {...common}
          icon={<Download aria-hidden />}
          label={t('Update.Available', { version: state.version })}
          onSelect={check}
        />
      );
    default:
      return (
        <MenuItem
          {...common}
          icon={<RefreshCw aria-hidden />}
          label={
            state.kind === 'checking'
              ? t('Update.Checking')
              : state.kind === 'current'
                ? t('Update.Current')
                : state.kind === 'failed'
                  ? t('Update.Failed')
                  : t('Update.Check')
          }
          hint={state.kind === 'failed' ? state.reason : undefined}
          onSelect={check}
        />
      );
  }
}
