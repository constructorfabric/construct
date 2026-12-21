import {
  Activity,
  Brain,
  ChartColumn,
  Compass,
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
