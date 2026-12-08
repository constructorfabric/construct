import { Button } from '@gears-frontx/ui-kit';
import { ChevronDown, ExternalLink } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './passkey-notice.module.css';

/**
 * What the link panel and the Browser page say while the page waits for a passkey that this window
 * cannot use: one line with the button that opens the page in the system browser, and, behind
 * "Details" beside the button, what does work here and what needs a signed build. In a narrow
 * panel the button goes under the sentence, so the notice is two lines at most. `id` is the id of the notice
 * (`link-panel-passkey`, `browser-passkey`); `onOpenOutside` is the page's own call, which goes
 * through the same gate as any other link to the system browser.
 */
export function PasskeyNotice({
  id,
  openLabel,
  onOpenOutside,
}: {
  readonly id: string;
  readonly openLabel: string;
  readonly onOpenOutside: () => void;
}): ReactNode {
  const [open, setOpen] = useState(false);
  const details = `${id}-details`;
  return (
    <div id={id} className={styles.notice}>
      <div className={styles.row}>
        <p role="status" className={styles.line}>
          {t('LinkPanel.Passkey.Notice')}
        </p>
        <div className={styles.actions}>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={onOpenOutside}
            icon={<ExternalLink />}
          >
            {openLabel}
          </Button>
          <button
            type="button"
            className={styles.toggle}
            aria-expanded={open}
            aria-controls={details}
            onClick={() => {
              setOpen((was) => !was);
            }}
          >
            {t('LinkPanel.Passkey.Details')}
            <ChevronDown className={open ? styles.chevronOpen : styles.chevron} aria-hidden />
          </button>
        </div>
      </div>
      <p id={details} className={styles.details} hidden={!open}>
        {t('LinkPanel.Passkey.DetailsText')}
      </p>
    </div>
  );
}
