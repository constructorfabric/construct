import { Download, RefreshCw, RotateCw } from 'lucide-react';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import type { UpdateState } from '../app-update-protocol';
import { t } from '../translation';
import { MenuItem } from './components/MenuItem';

function check(): void {
  void window.constructAgent.checkForUpdate();
}

/** The sidebar's item for the app's update; nothing when the build does not update. */
export function UpdateItem({ compact }: { readonly compact: boolean }): ReactNode {
  const [state, setState] = useState<UpdateState>({ kind: 'off' });
  useEffect(() => {
    let current = true;
    const stop = window.constructAgent.onUpdateState(setState);
    void window.constructAgent.getUpdateState().then((read) => {
      if (current) {
        setState(read);
      }
    });
    return () => {
      current = false;
      stop();
    };
  }, []);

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
            void window.constructAgent.installUpdate();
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
