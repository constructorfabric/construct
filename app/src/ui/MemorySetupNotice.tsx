import { Alert, Button } from '@gears-frontx/ui-kit';
import type { ReactNode } from 'react';
import type { SetupStatus } from '../dashboard-setup-protocol';
import { t } from '../translation';

/** Says that a dashboard setup emptied Memory and has not filled it again, and leads to the setup. */
export function MemorySetupNotice({
  memory,
  onOpenSetup,
}: {
  readonly memory: SetupStatus['memory'];
  readonly onOpenSetup: () => void;
}): ReactNode {
  if (memory === undefined) {
    return null;
  }
  return (
    <Alert
      id="memory-setup"
      variant={memory === 'incomplete' ? 'destructive' : 'default'}
      role="status"
    >
      <span>{t(`MemoryPage.Setup.${memory}`)}</span>{' '}
      <Button id="memory-open-setup" type="button" variant="link" onClick={onOpenSetup}>
        {t('MemoryPage.Setup.Open')}
      </Button>
    </Alert>
  );
}
