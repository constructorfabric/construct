import {
  Alert,
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarMenu,
  SidebarProvider,
} from '@gears-frontx/ui-kit';
import {
  Activity,
  Brain,
  ChartColumn,
  Globe,
  MessageSquare,
  PanelRight,
  Settings,
} from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { CSSProperties, ReactNode } from 'react';
import { t } from '../translation';
import { ChatPage } from './ChatPage';
import type { ThreadPositions } from './ChatPage';
import { ConsentDialog } from './ConsentDialog';
import { AgentStatusLine } from './components/AgentStatusLine';
import { ConnectorIndicators } from './components/ConnectorIndicators';
import { MenuItem } from './components/MenuItem';
import { PageFrame } from './components/PageFrame';
import { ConversationList } from './ConversationList';
import { DashboardPage } from './DashboardPage';
import { GlasshousePage } from './GlasshousePage';
import { ProctorPage } from './ProctorPage';
import { LinkPanel } from './LinkPanel';
import splitStyles from './link-panel.module.css';
import { MemoryPage } from './MemoryPage';
import { SettingsPage } from './SettingsPage';
import { StatusPage } from './StatusPage';
import { useAgentStatus } from './useAgentStatus';
import { useChat } from './useChat';
import { useConsentQuestion } from './useConsentQuestion';
import { useErasing } from './useErasing';
import { useLinkPanel } from './useLinkPanel';

type Page = 'chat' | 'dashboard' | 'memory' | 'glasshouse' | 'proctor' | 'status' | 'settings';

const pages = [
  { page: 'chat', icon: MessageSquare, label: 'App.Chat' },
  { page: 'dashboard', icon: ChartColumn, label: 'App.Dashboard' },
  { page: 'memory', icon: Brain, label: 'App.Memory' },
  { page: 'glasshouse', icon: Globe, label: 'App.Glasshouse' },
  { page: 'proctor', icon: PanelRight, label: 'App.Proctor' },
  { page: 'status', icon: Activity, label: 'App.Status' },
  { page: 'settings', icon: Settings, label: 'App.Settings' },
] as const satisfies readonly { page: Page; icon: LucideIcon; label: string }[];

export function App(): ReactNode {
  // A page is a piece of state: the app has no addresses to navigate to.
  const [page, setPage] = useState<Page>('chat');
  const { status, refresh } = useAgentStatus();
  const state = status?.state ?? 'unknown';
  const chat = useChat(state === 'running');
  // Where each conversation was scrolled to, kept here because the chat page is gone on other pages.
  const threadPositions = useRef<ThreadPositions>(new Map());
  const erasing = useErasing(chat.reload);
  // A link of a chat answer opens beside the chat; the page stays while another page is open.
  const linkPanel = useLinkPanel();
  // On first start nothing is collected until the person answers; allowing opens the Time tracker.
  const consent = useConsentQuestion(status?.state === 'running' ? status.pid : null);
  // A deep link asked for a page: show the Glasshouse page, which is where it opened.
  useEffect(() => window.constructAgent.onGlasshouseRequested(() => setPage('glasshouse')), []);
  // A Proctor link opens the exam there: show that page.
  useEffect(() => window.constructAgent.onProctorRequested(() => setPage('proctor')), []);
  // The model may have been set in Settings a moment ago; the chat page must not say otherwise.
  useEffect(() => {
    if (page === 'chat') {
      refresh();
    }
  }, [page, refresh]);
  // Only an agent that says so has no model; one that cannot be reached is not "without a model".
  const modelSet = status?.state !== 'running' || status.model !== 'not set';
  // Only an agent that tells the gear's state and says it is not ready has no profile to give.
  const profileAvailable =
    status?.state !== 'running' ||
    status.construct === undefined ||
    status.construct.state === 'ready';
  // Kept here: a poll that fails drops the group, and it must come back as the person left it.
  const [collectionOpen, setCollectionOpen] = useState(true);
  const [needsMove, setNeedsMove] = useState(false);
  const [pairingCloseFailed, setPairingCloseFailed] = useState(false);
  useEffect(() => {
    void window.constructAgent.getNeedsMove().then(setNeedsMove);
  }, []);

  return (
    // `defaultOpen` keeps the sidebar from reading its cookie; it never collapses on its own, and
    // the Ctrl/Cmd+B shortcut writes the cookie without any visible effect.
    <SidebarProvider defaultOpen style={{ '--sidebar-width': '14rem' } as CSSProperties}>
      <Sidebar collapsible="none" role="navigation" aria-label={t('App.Navigation')}>
        <SidebarContent>
          <SidebarGroup>
            <SidebarGroupContent>
              <SidebarMenu>
                {pages.map(({ page: target, icon: Icon, label }) => (
                  <MenuItem
                    key={target}
                    icon={<Icon aria-hidden />}
                    label={t(label)}
                    active={page === target}
                    onSelect={() => setPage(target)}
                  />
                ))}
              </SidebarMenu>
            </SidebarGroupContent>
          </SidebarGroup>
          {page === 'chat' ? <ConversationList chat={chat} /> : null}
        </SidebarContent>
        <SidebarFooter>
          <AgentStatusLine state={state} />
          {status?.state === 'running' &&
          (status.connectors !== undefined || status.screen !== undefined) ? (
            <ConnectorIndicators
              connectors={status.connectors ?? []}
              screen={status.screen}
              open={collectionOpen}
              onOpenChange={setCollectionOpen}
            />
          ) : null}
        </SidebarFooter>
      </Sidebar>
      <PageFrame
        layout={page === 'chat' || page === 'glasshouse' || page === 'proctor' ? 'chat' : 'page'}
        spacing={page === 'settings' ? 'wide' : 'normal'}
        banner={
          needsMove || pairingCloseFailed ? (
            <>
              {needsMove && (
                <Alert id="needs-move" role="alert">
                  {t('App.NeedsMove')}
                </Alert>
              )}
              {pairingCloseFailed && (
                <Alert variant="destructive" role="alert">
                  {t('PhonePairing.CloseFailed')}
                </Alert>
              )}
            </>
          ) : null
        }
      >
        {page === 'chat' ? (
          // The chat stays in the same place of the tree, so opening a link keeps what is typed.
          <div className={linkPanel.open ? splitStyles.split : splitStyles.single}>
            <ChatPage
              chat={chat}
              positions={threadPositions.current}
              modelSet={modelSet}
              profileAvailable={profileAvailable}
              onOpenSettings={() => {
                setPage('settings');
              }}
            />
            {linkPanel.open ? <LinkPanel state={linkPanel} /> : null}
          </div>
        ) : page === 'status' ? (
          <StatusPage status={status} />
        ) : page === 'dashboard' ? (
          <DashboardPage status={status} onOpenSettings={() => setPage('settings')} />
        ) : page === 'glasshouse' ? (
          <GlasshousePage />
        ) : page === 'proctor' ? (
          <ProctorPage />
        ) : page === 'memory' ? (
          <MemoryPage onOpenSettings={() => setPage('settings')} />
        ) : (
          <SettingsPage
            chat={chat}
            erasing={erasing}
            status={status}
            onOpenDashboard={() => setPage('dashboard')}
            onPairingClosed={setPairingCloseFailed}
          />
        )}
      </PageFrame>
      {consent.sources === null ? null : (
        <ConsentDialog
          sources={consent.sources}
          switchOn={consent.switchOn}
          status={status}
          onAnswered={(collecting) => {
            consent.done();
            if (collecting) {
              setPage('dashboard');
            }
          }}
        />
      )}
    </SidebarProvider>
  );
}
