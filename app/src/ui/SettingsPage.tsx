import { Alert, Button, Heading, Tabs, TabsList, TabsTrigger } from '@gears-frontx/ui-kit';
import { Smartphone } from 'lucide-react';
import { useContext, useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import type { AgentStatus } from '../agent-status';
import { withCollectionReply } from '../agent-settings';
import type { SettingsResult } from '../agent-settings';
import { t } from '../translation';
import styles from './app.module.css';
import { CollectionSettingsForm } from './CollectionSettingsForm';
import { DelayedLoader } from './components/DelayedLoader';
import { DashboardSetupSection, goToModelEvent } from './DashboardSetupSection';
import { BrowserChatSection, browserChatAvailable } from './BrowserChatSection';
import { ChatHarnessSection } from './ChatHarnessSection';
import { MemoryClientSection } from './MemoryClientSection';
import { PhonePairingPage } from './PhonePairingPage';
import { Section } from './components/Section';
import { PrivacySection } from './PrivacySection';
import { ActiveVault } from './VaultSettings';
import { YourDataSection } from './YourDataSection';
import type { Chat } from './useChat';
import { useDashboardSetup } from './useDashboardSetup';
import type { Erasing } from './useErasing';

const tabs = ['collection', 'model', 'dashboard', 'data', 'privacy'] as const;
type SettingsTab = (typeof tabs)[number];

/** The tab last chosen, kept while the app runs: the page opens on it again. */
let lastTab: SettingsTab = 'collection';

export function SettingsPage({
  chat,
  erasing,
  status,
  onOpenDashboard,
  onPairingClosed,
  onAskConsent,
}: {
  readonly chat: Chat;
  readonly erasing: Erasing;
  /** The agent's latest status, which the app polls; the permissions are read from it. */
  readonly status: AgentStatus | null;
  readonly onOpenDashboard: () => void;
  readonly onPairingClosed: (failed: boolean) => void;
  /** Asks the first-start question about `sources`; `switchOn` is the saved collection switch. */
  readonly onAskConsent: (sources: readonly string[], switchOn: boolean) => void;
}): ReactNode {
  const [loaded, setLoaded] = useState<SettingsResult | null>(null);
  const [pairing, setPairing] = useState(false);
  const vault = useContext(ActiveVault);
  const available = tabs.filter((name) => name !== 'privacy' || vault !== null);
  const [tab, setTab] = useState<SettingsTab>(available.includes(lastTab) ? lastTab : 'collection');
  const showTab = (next: SettingsTab): void => {
    lastTab = next;
    setTab(next);
  };
  const setup = useDashboardSetup();
  const { look } = erasing;

  // "Go to the model" in the Dashboard tab: the Model tab opens, and its first field takes the focus.
  useEffect(() => {
    const open = (): void => {
      showTab('model');
    };
    window.addEventListener(goToModelEvent, open);
    return () => {
      window.removeEventListener(goToModelEvent, open);
    };
  }, []);

  // Each visit looks at the gear: an erasure may be running that the app has not seen.
  useEffect(look, [look]);

  // The menu bar icon pauses and resumes collection: the settings are read again after it does.
  const [trayChanges, setTrayChanges] = useState(0);
  useEffect(
    () =>
      window.constructAgent.onCollectionChanged(() => {
        setTrayChanges((count) => count + 1);
      }),
    [],
  );

  useEffect(() => {
    let cancelled = false;
    void window.constructAgent.getSettings().then((result) => {
      if (!cancelled) {
        // A read that fails after the first one leaves the page as it was.
        setLoaded((current) => (current === null || result.ok ? result : current));
      }
    });
    return () => {
      cancelled = true;
    };
    // An erasure switches collection off: the settings are read again after each answer of the agent.
  }, [erasing.answers, trayChanges]);

  const panels: Partial<Record<SettingsTab, ReactNode>> =
    loaded?.ok === true
      ? {
          collection: (
            <CollectionSettingsForm
              settings={loaded.collection}
              reads={loaded.reads}
              supportsScreen={loaded.supportsScreen}
              status={status}
              notice={loaded.notice}
              resumeRefused={loaded.resumeRefused}
              answered={loaded.answered}
              onAsk={() => onAskConsent(loaded.sources, loaded.collection.enabled)}
              onSettings={(reply) => setLoaded((current) => withCollectionReply(current, reply))}
            />
          ),
          model: (
            <>
              <ChatHarnessSection
                harness={loaded.harness}
                settings={loaded.model}
                flowModels={loaded.flowModels}
                spendCap={loaded.spendCapUsdPerHour}
                onHarness={(harness) =>
                  setLoaded((current) => (current?.ok ? { ...current, harness } : current))
                }
                onSettings={(model) =>
                  setLoaded((current) => (current?.ok ? { ...current, model } : current))
                }
                onFlowModels={(flowModels) =>
                  setLoaded((current) => (current?.ok ? { ...current, flowModels } : current))
                }
                onSpendCap={(spendCapUsdPerHour) =>
                  setLoaded((current) =>
                    current?.ok ? { ...current, spendCapUsdPerHour } : current,
                  )
                }
              />
              {browserChatAvailable() && <BrowserChatSection />}
            </>
          ),
          dashboard: (
            <DashboardSetupSection
              setup={setup}
              modelSet={
                loaded.model.apiKeySet && loaded.model.baseUrl !== '' && loaded.model.model !== ''
              }
              claudeCode={loaded.harness === 'claude-code'}
              collecting={loaded.answered && loaded.collection.enabled}
              onOpenDashboard={onOpenDashboard}
            />
          ),
          data: (
            <>
              <Section
                titleId="phones-title"
                card
                title={t('PhonePairing.Title')}
                description={t('PhonePairing.Description')}
                actions={
                  <Button
                    id="phone-pairing-open"
                    icon={<Smartphone />}
                    onClick={() => setPairing(true)}
                  >
                    {t('PhonePairing.Open')}
                  </Button>
                }
              />
              <MemoryClientSection target="claude-code" />
              <MemoryClientSection target="claude-app" />
              <MemoryClientSection target="codex" />
              <YourDataSection chat={chat} erasure={erasing} />
            </>
          ),
        }
      : {};
  // The lock policy comes from the supervisor. It remains available even
  // when worker settings or dashboard setup cannot be read.
  const withSettings = (content: ReactNode): ReactNode => {
    if (loaded !== null && !loaded.ok) {
      return (
        <Alert variant="destructive">
          {t('SettingsPage.Unavailable', { reason: loaded.error })}
        </Alert>
      );
    }
    // A failed setup read must bypass the loader's minimum display time.
    if (loaded?.ok && setup.view.kind === 'unavailable') return content;
    return (
      <DelayedLoader
        waiting={loaded === null || setup.view.kind === 'loading'}
        id="settings-loading"
        label={t('SettingsPage.Loading')}
      >
        {content}
      </DelayedLoader>
    );
  };
  const panel =
    tab === 'privacy' ? <PrivacySection /> : vault ? withSettings(panels[tab]) : panels[tab];
  const sections = (vault || loaded?.ok) && (
    <Tabs
      value={tab}
      onValueChange={(value) => {
        showTab(value as SettingsTab);
      }}
    >
      <TabsList variant="line" aria-label={t('SettingsPage.Tabs')} className={styles.settingsTabs}>
        {available.map((name) => (
          <TabsTrigger key={name} value={name} id={`settings-tab-${name}`}>
            {t(`SettingsPage.Tab.${name}`)}
          </TabsTrigger>
        ))}
      </TabsList>
      <div role="tabpanel" aria-labelledby={`settings-tab-${tab}`} className={styles.settingsPanel}>
        {panel}
      </div>
    </Tabs>
  );
  if (pairing) {
    return <PhonePairingPage onBack={() => setPairing(false)} onClosed={onPairingClosed} />;
  }

  return (
    <>
      <Heading typography="display" render={<h1 />}>
        {t('SettingsPage.Title')}
      </Heading>
      {vault ? sections : withSettings(sections)}
    </>
  );
}
