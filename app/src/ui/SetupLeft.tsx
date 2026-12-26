import type { ReactNode } from 'react';
import type { SetupStatus } from '../dashboard-setup-protocol';
import { t } from '../translation';

/** How many sessions a run has read and how many are left, and that it waits for Construct to be open. */
export function SetupLeft({
  id,
  progress,
  className,
}: {
  readonly id: string;
  readonly progress: SetupStatus['progress'];
  readonly className: string | undefined;
}): ReactNode {
  return (
    <>
      {progress !== undefined && (
        <p id={id} className={className}>
          {progress.read < progress.total
            ? t('DashboardSetup.Left', {
                read: progress.read,
                total: progress.total,
                left: progress.total - progress.read,
              })
            : t('DashboardSetup.AllRead', { total: progress.total })}
        </p>
      )}
      <p id={`${id}-pause`} className={className}>
        {t('DashboardSetup.Pauses')}
      </p>
    </>
  );
}
