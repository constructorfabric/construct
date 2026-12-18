import {
  Alert,
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@gears-frontx/ui-kit';
import {
  Activity,
  Brain,
  ChartColumn,
  Compass,
  Fingerprint,
  Globe,
  Lightbulb,
  PanelLeftClose,
  Plus,
  Settings,
} from 'lucide-react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import symbol from './components/construct-symbol.png';
import styles from './vault.module.css';

// A non-interactive shell keeps the framing of the app without mounting a
// chat, opening a web view or reading any private state before authentication.
export function VaultBackdrop(): ReactNode {
  return (
    <div aria-hidden="true" inert className={styles.backdrop}>
      <div>
        <strong>
          <img src={symbol} width="24" height="24" alt="" />
          {t('App.Browser')}
          <PanelLeftClose size={16} />
        </strong>
        <span>
          <Plus />
          {t('ConversationList.New')}
        </span>
        <span>
          <Compass />
          {t('App.Browser')}
        </span>
        <span>
          <Lightbulb />
          {t('App.Suggestions')}
        </span>
        <span>
          <Globe />
          {t('App.Glasshouse')}
        </span>
        <span>
          <ChartColumn />
          {t('App.Dashboard')}
        </span>
        <span>
          <Brain />
          {t('App.Memory')}
        </span>
        <span>
          <Activity />
          {t('App.Status')}
        </span>
        <span>
          <Settings />
          {t('App.Settings')}
        </span>
      </div>
      <img src={symbol} width="96" height="96" alt="" />
    </div>
  );
}

export function VaultWelcome({
  choose,
  existing,
  busy,
  failure,
}: {
  readonly existing: boolean;
  readonly choose: (enabled: boolean) => void;
  readonly busy: boolean;
  readonly failure: string;
}): ReactNode {
  return (
    <Dialog
      open
      disablePointerDismissal
      onOpenChange={(open) => {
        if (!open && !busy && !existing) choose(false);
      }}
    >
      <DialogContent className={styles.welcome} showCloseButton={false}>
        <span aria-hidden className={styles.fingerprint}>
          <Fingerprint size={30} strokeWidth={1.6} />
        </span>
        <DialogTitle>{t('Vault.First')}</DialogTitle>
        <DialogDescription>
          {t(existing ? 'Vault.UpgradeHint' : 'Vault.FirstHint')}
        </DialogDescription>
        {failure && (
          <Alert role="alert" variant="destructive">
            {failure}
          </Alert>
        )}
        <div className={styles.actions}>
          <Button disabled={busy} variant="ghost" onClick={() => choose(false)}>
            {t('Vault.Skip')}
          </Button>
          <Button disabled={busy} icon={<Fingerprint />} onClick={() => choose(true)}>
            {t('Vault.Enable')}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
