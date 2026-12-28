import { events } from './queries/bridge';
import { DashboardVisible } from './useRecommendations';
import { useCommands } from './queries/commands';
import {
  Alert,
  Button,
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarHeader,
  SidebarInset,
  SidebarMenu,
  SidebarProvider,
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from '@gears-frontx/ui-kit';
import {
  Activity,
  Brain,
  ChartColumn,
  Compass,
  Globe,
  Lightbulb,
  Lock,
  MessageSquareWarning,
  Plus,
  Settings,
} from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import { createContext, useContext, useCallback, useEffect, useRef, useState } from 'react';
import type { CSSProperties, ReactNode } from 'react';
import type { TrayTarget } from '../agent-settings';
import { t } from '../translation';
import { constructPage } from '../construct-pages';
import { useNeedsMove, useTrayShow, useUserName } from './queries/shell';
import { VaultCommand } from './queries/vault';
import { ActiveVault } from './VaultSettings';
import { AskBar, ChatDock, ChatTab, onMac } from './ChatDock';
import type { ChatMode } from './ChatDock';
import { ChatPage } from './ChatPage';
import { isNarrow, readDockPrefs, writeDockPrefs } from './chat-dock-prefs';
import type { DockPrefs } from './chat-dock-prefs';
import type { ThreadPositions } from './ChatPage';
import styles from './app.module.css';
import { AgentStatusLine } from './components/AgentStatusLine';
import symbol from './components/construct-symbol.png';
import { MenuItem } from './components/MenuItem';
import { PageFrame } from './components/PageFrame';
import { SidebarToggle } from './components/SidebarToggle';
import { UpdateItem } from './UpdateItem';
import { ChatProvider, useChatNavigation } from './ChatProvider';
import { ConversationList } from './ConversationList';
import { DashboardPage } from './DashboardPage';
import { GlasshousePage } from './GlasshousePage';
import { LinkPanel } from './LinkPanel';
import splitStyles from './link-panel.module.css';
import { MemoryPage } from './MemoryPage';
import { Onboarding } from './Onboarding';
import { SettingsPage, showSettingsTab } from './SettingsPage';
import type { SettingsTab } from './SettingsPage';
import { StartingConstruct } from './StartingConstruct';
import { StatusPage } from './StatusPage';
import { SuggestionsPage } from './SuggestionsPage';
import { useAgentStatus } from './useAgentStatus';
import { useConsentQuestion } from './useConsentQuestion';
import { useErasing } from './useErasing';
import { useLinkPanel } from './useLinkPanel';
import { useNarrow } from './useNarrow';
import { SuggestionAgent, useAgentOwner, type AgentReach } from './queries/suggestions';
import { useSuggestions, type Suggestions } from './useSuggestions';
import { WebBrowserPage } from './WebBrowserPage';
import { useOnboarding } from './useOnboarding';

/** The pages that stand beside the chat; the chat is a place of its own, not one of them. */
type Page =
  | 'browser'
  | 'dashboard'
  | 'memory'
  | 'suggestions'
  | 'glasshouse'
  | 'status'
  | 'settings';

// New chat comes first in the menu and is not a page, see `ChatMode`. Plan and Projects have no
// real data yet, so they are not in the menu.
const pages = [
  { page: 'browser', icon: Compass, label: 'App.Browser' },
  { page: 'glasshouse', icon: Globe, label: 'App.Glasshouse' },
  { page: 'dashboard', icon: ChartColumn, label: 'App.Dashboard' },
  { page: 'memory', icon: Brain, label: 'App.Memory' },
  { page: 'suggestions', icon: Lightbulb, label: 'App.Suggestions' },
  { page: 'status', icon: Activity, label: 'App.Status' },
  { page: 'settings', icon: Settings, label: 'App.Settings' },
] as const satisfies readonly { page: Page; icon: LucideIcon; label: string }[];

// Drafts survive page changes. Typing in one only redraws the suggestion page,
// while the workspace subscribes to the count used by the sidebar.
const SuggestionDetails = createContext<Suggestions | null>(null);
const ClearSuggestions = createContext<() => void>(() => {});
const SuggestionCount = createContext(0);

export function SuggestionProvider({
  reach,
  children,
}: {
  readonly reach: AgentReach;
  readonly children: ReactNode;
}): ReactNode {
  const agent = useAgentOwner(reach);
  const suggestions = useSuggestions(agent);
  return (
    <SuggestionAgent.Provider value={agent}>
      <ClearSuggestions.Provider value={suggestions.clear}>
        <SuggestionCount.Provider value={suggestions.newCount}>
          <SuggestionDetails.Provider value={suggestions}>{children}</SuggestionDetails.Provider>
        </SuggestionCount.Provider>
      </ClearSuggestions.Provider>
    </SuggestionAgent.Provider>
  );
}

export function WorkspaceSuggestions({
  onOpenThing,
}: {
  readonly onOpenThing: (id: string) => void;
}): ReactNode {
  const suggestions = useContext(SuggestionDetails);
  if (!suggestions) throw new Error('Suggestions require a workspace');
  return (
    <SuggestionsPage
      state={suggestions.state}
      onDismiss={suggestions.dismiss}
      onClose={suggestions.close}
      onChoose={suggestions.choose}
      onReply={suggestions.reply}
      onInstruct={suggestions.instruct}
      drafts={suggestions.drafts}
      onDraft={suggestions.setDraft}
      onOpenThing={onOpenThing}
    />
  );
}

export function App(): ReactNode {
  const vault = useContext(ActiveVault);
  const agent = useAgentStatus();
  const { status } = agent;
  const consent = useConsentQuestion(status?.state === 'running' ? status.pid : null);
  // Choose the first page before mounting it. If the first read fails, let
  // the workspace open while the normal background retries continue.
  const [started, setStarted] = useState(false);
  const waiting = status === null || (status.state === 'running' && consent.pending);
  useEffect(() => {
    if (!waiting) setStarted(true);
  }, [waiting]);
  if (vault && !started && waiting) return <StartingConstruct />;
  const reach =
    status?.state === 'running' ? status.pid : status?.state === 'stopped' ? 'absent' : 'waiting';
  return (
    <SuggestionProvider reach={reach}>
      <ChatProvider running={status?.state === 'running'}>
        <Workspace agent={agent} consent={consent} />
      </ChatProvider>
    </SuggestionProvider>
  );
}

function Workspace({
  agent: { status, refresh },
  consent,
}: {
  readonly agent: ReturnType<typeof useAgentStatus>;
  readonly consent: ReturnType<typeof useConsentQuestion>;
}): ReactNode {
  const commands = useCommands();
  // Unlock opens Memory with the sidebar expanded. Other platforms start on the
  // Browser page with the saved chat preference. Choosing a chat opens it as a page.
  const vault = useContext(ActiveVault);
  const [page, setPage] = useState<Page>(vault ? 'memory' : 'browser');
  const narrow = useNarrow();
  const [dockPrefs, setDockPrefs] = useState<DockPrefs>(readDockPrefs);
  const [chatMode, setChatMode] = useState<ChatMode>(() =>
    consent.sources !== null
      ? 'page'
      : vault || isNarrow() || !readDockPrefs().open
        ? 'closed'
        : 'side',
  );
  const rememberDock = (change: Partial<DockPrefs>): void => {
    const next = { ...dockPrefs, ...change };
    setDockPrefs(next);
    // A window too narrow for a column opens and closes the chat for that moment only.
    if (!narrow || change.width !== undefined) {
      writeDockPrefs(next);
    }
  };
  // How the chat is shown: an open column is the whole page where the window is too narrow.
  const shownMode: ChatMode = narrow && chatMode === 'side' ? 'page' : chatMode;
  // The chat was closed for want of room (at the start, or by a page chosen, in a narrow window):
  // it comes back as a column when there is room again, if the person had it open.
  const closedForRoom = useRef(isNarrow());
  useEffect(() => {
    if (!narrow && closedForRoom.current) {
      closedForRoom.current = false;
      if (dockPrefs.open) {
        setChatMode((mode) => (mode === 'closed' ? 'side' : mode));
      }
    }
  }, [narrow, dockPrefs.open]);
  // Counts the times the chat was asked to take the cursor.
  const [focusToken, setFocusToken] = useState(0);
  const userName = useUserName();
  const vaultCommand = useContext(VaultCommand);
  // The Browser page and Glasshouse open with the sidebar collapsed each time, to give a web page
  // the room; the other pages keep the person's choice.
  const [collapsed, setCollapsed] = useState(false);
  const [browserCollapsed, setBrowserCollapsed] = useState(true);
  const chatIsPage = shownMode === 'page';
  const ofWeb = (page === 'glasshouse' || page === 'browser') && !chatIsPage;
  const compact = ofWeb ? browserCollapsed : collapsed;
  // The thing of Memory a suggestion's link opened; the sidebar's own Memory item opens the list.
  const [memoryThing, setMemoryThing] = useState<string | null>(null);
  // A ticket of the tracker is open in the browser window beside the page, which keeps its day, its
  // view and its tabs.
  const [ticketOnPage, setTicketOnPage] = useState(false);
  // A late first-run response must respect navigation since launch.
  const navigated = useRef(false);
  // The page the feedback says the person was on.
  const shownLabel = chatIsPage
    ? t('App.Chat')
    : t(pages.find((entry) => entry.page === page)?.label ?? 'App.Chat');
  useEffect(() => {
    void commands.setFeedbackPage(shownLabel);
  }, [shownLabel]);
  const openPage = (target: Page): void => {
    navigated.current = true;
    setMemoryThing(null);
    setTicketOnPage(false);
    if ((target === 'glasshouse' || target === 'browser') && (page !== target || chatIsPage)) {
      setBrowserCollapsed(true);
    }
    setPage(target);
    // The chat becomes a column beside the page, and stays open for the next run; where there is
    // no room for one, it steps aside.
    if (narrow && chatMode !== 'closed') {
      closedForRoom.current = true;
    } else if (!narrow && chatMode === 'page') {
      rememberDock({ open: true });
    }
    setChatMode((mode) => (narrow ? 'closed' : mode === 'page' ? 'side' : mode));
  };
  /** Shows Settings on the tab that the button or the item pressed is about. */
  const openSettings = (tab: SettingsTab): void => {
    showSettingsTab(tab);
    openPage('settings');
  };
  // A web address that the system handed to the app opened in the Browser page: show it.
  const showOpenedAddress = useRef<() => void>(() => undefined);
  showOpenedAddress.current = () => {
    openPage('browser');
  };
  useEffect(
    () =>
      events().onBrowserOpened(() => {
        showOpenedAddress.current();
      }),
    [],
  );
  const showChat = (mode: ChatMode): void => {
    navigated.current = true;
    // As the page the chat has the window beside it itself.
    if (mode === 'page') {
      setTicketOnPage(false);
    }
    setChatMode(mode);
    if (mode === 'side') {
      closedForRoom.current = false;
      rememberDock({ open: true });
    }
    setFocusToken((token) => token + 1);
  };
  const closeChat = (): void => {
    setChatMode('closed');
    closedForRoom.current = false;
    rememberDock({ open: false });
  };
  // A chat that is shown stays as it is; one that was closed comes back as a column.
  const openChat = (): void => {
    showChat(chatMode === 'closed' ? 'side' : chatMode);
  };
  const state = status?.state ?? 'unknown';
  const chat = useChatNavigation();
  const newSuggestions = useContext(SuggestionCount);
  // Where each conversation was scrolled to, kept here because the chat page is gone on other pages.
  const threadPositions = useRef<ThreadPositions>(new Map());
  useEffect(() => {
    const positions = threadPositions.current;
    if (positions.size === 0) return;
    const keep = new Set(chat.conversations.map(({ id }) => id));
    keep.add(chat.active || chat.activeKey);
    for (const id of positions.keys()) {
      if (!keep.has(id) && !chat.answering.has(id)) positions.delete(id);
    }
  }, [chat.conversations, chat.active, chat.activeKey, chat.answering]);
  const clearSuggestions = useContext(ClearSuggestions);
  const clearChat = chat.clear;
  const clearErased = useCallback(() => {
    clearChat();
    threadPositions.current.clear();
    clearSuggestions();
  }, [clearChat, clearSuggestions]);
  const erasing = useErasing(chat.reload, clearErased);
  // A link of a chat answer opens beside the chat; the page stays while another page is open.
  const linkPanel = useLinkPanel();
  // Glasshouse is a page with a browser of its own, so its address goes to the page, not the panel.
  // The function keeps its identity: the answers of the chat are not drawn again for a new one.
  const openLinkNow = useRef<(address: string) => void>(() => undefined);
  openLinkNow.current = (address) => {
    const target = constructPage(address);
    if (target === 'glasshouse') {
      openPage('glasshouse');
    } else if (target === 'time-tracker' && !chatIsPage) {
      // The tracker is a page of its own: with the chat as a column it opens there, and the chat
      // stays on its right.
      openPage('dashboard');
    } else if (target === null && !chatIsPage) {
      // With the chat as a column the browser is the page beside it: the address opens there, and
      // the chat stays on its right. With the chat as the page, the panel opens beside it.
      void commands.openInBrowser(address).then((opened) => {
        if (opened) {
          openPage('browser');
        }
      });
    } else {
      // The panel stands beside the chat as the page; a page of the app that has none of its own
      // (the plan, the projects) takes the chat there from the column.
      if (!chatIsPage) {
        showChat('page');
      }
      linkPanel.openAddress(address);
    }
  };
  const openLink = useCallback((address: string): void => {
    openLinkNow.current(address);
  }, []);
  // A ticket of the tracker opens in the app's own browser and the tracker stays as it is. On its
  // page, the browser window takes the right of the page area and the tracker keeps the left. As a
  // page of the panel beside the chat, the tracker stays under the browser, which Back and Close
  // end.
  const openTicketOnPage = (address: string): void => {
    if (constructPage(address) === 'glasshouse') {
      openPage('glasshouse');
      return;
    }
    linkPanel.openAddress(address);
    setTicketOnPage(true);
  };
  const openTicketInPanel = (address: string): void => {
    linkPanel.openAddress(address, true);
  };
  const ticketOpen = ticketOnPage && page === 'dashboard' && linkPanel.open && !chatIsPage;
  // A closed chat leaves its bar over the foot of the page, or its tab beside a web page.
  const chatClosed = chatMode === 'closed' && !ticketOpen;
  const closeTicket = (): void => {
    setTicketOnPage(false);
    linkPanel.close();
  };
  // The window ends with its page: a link opened later does not come up as a ticket.
  const panelWasOpen = useRef(false);
  useEffect(() => {
    if (panelWasOpen.current && !linkPanel.open) {
      setTicketOnPage(false);
    }
    panelWasOpen.current = linkPanel.open;
  }, [linkPanel.open]);
  // On first start the chat walks the person through the tools, connecting them and the first
  // read. Nothing is collected until the first step is answered; the end opens Memory.
  const onboarding = useOnboarding(consent.sources, consent.switchOn, status);
  // The first-run walk-through is the chat's, and wants the room of a page.
  const onboardingUp = consent.sources !== null;
  useEffect(() => {
    if (onboardingUp && (!vault || !navigated.current)) {
      setChatMode('page');
    }
  }, [onboardingUp, vault]);
  // An item of the menu bar icon's menu shows its page wherever the window was; the question is
  // the chat's. A target that is not known is left alone.
  const showFromTray = useRef<(target: TrayTarget) => void>(() => undefined);
  showFromTray.current = (target) => {
    switch (target) {
      case 'question':
        showChat('page');
        return;
      case 'status':
        openPage('status');
        return;
      case 'settings':
        openSettings('collection');
        return;
      case 'model':
        openSettings('model');
        return;
      case 'tracker':
        openPage('dashboard');
        return;
      default:
        return;
    }
  };
  useTrayShow(showFromTray);
  // Settings asks the question again when a switch goes on before it is answered, even after Later.
  const askConsent = (sources: readonly string[], switchOn: boolean): void => {
    consent.ask(sources, switchOn);
    if (onboarding.stage === 'later') {
      onboarding.begin();
    }
    showChat('page');
  };
  const openMemory = (): void => {
    consent.done();
    openPage('memory');
  };
  const openTracker = (): void => {
    consent.done();
    openPage('dashboard');
  };
  // The model may have been set in Settings a moment ago; the chat page must not say otherwise.
  useEffect(() => {
    if (chatMode !== 'closed') {
      refresh();
    }
  }, [chatMode, refresh]);
  // Only an agent that says so has no model; one that cannot be reached is not "without a model".
  const modelSet = status?.state !== 'running' || status.model !== 'not set';
  // Only an agent that tells the gear's state and says it is not ready has no profile to give.
  const profileStarting = status?.state === 'running' && status.construct?.state === 'starting';
  const profileAvailable =
    status?.state !== 'running' ||
    status.construct === undefined ||
    status.construct.state === 'ready' ||
    (vault !== null && profileStarting);
  const needsMove = useNeedsMove();
  const [pairingCloseFailed, setPairingCloseFailed] = useState(false);
  // ⌘J (Ctrl+J elsewhere) closes the chat and opens it again, from any page.
  const toggleChat = useRef<() => void>(() => undefined);
  toggleChat.current = () => {
    // The chat gives way to a ticket's window; asking for it ends the window, not the tracker.
    if (ticketOpen) {
      closeTicket();
      if (chatMode === 'closed') {
        openChat();
      }
    } else if (chatMode === 'closed') {
      openChat();
    } else {
      closeChat();
    }
  };
  useEffect(() => {
    const onKey = (event: KeyboardEvent): void => {
      const modifier = onMac() ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
      if (
        modifier &&
        !event.repeat &&
        !event.altKey &&
        !event.shiftKey &&
        event.key.toLowerCase() === 'j'
      ) {
        event.preventDefault();
        toggleChat.current();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
    };
  }, []);
  const banner =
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
    ) : null;

  return (
    // `defaultOpen` keeps the sidebar from reading its cookie. The kit's own collapsing stays off:
    // below its mobile width, which the window reaches, it turns the sidebar into a sheet. The rail
    // takes the kit's icon width instead, and the Ctrl/Cmd+B shortcut writes the cookie without any
    // visible effect.
    <SidebarProvider
      defaultOpen
      style={
        { '--sidebar-width': compact ? 'var(--sidebar-width-icon)' : '15rem' } as CSSProperties
      }
    >
      <Sidebar
        id="sidebar"
        className={styles.sidebar}
        collapsible="none"
        role="navigation"
        aria-label={t('App.Navigation')}
      >
        <SidebarHeader className={styles.sidebarHeader}>
          {compact ? null : (
            <div className={styles.brand}>
              <img className={styles.brandSymbol} src={symbol} alt="" />
              <span className={styles.brandName}>{t('App.Name')}</span>
            </div>
          )}
          {!compact && vault && (vault.privacy?.enabled ?? true) && (
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    id="memory-lock"
                    variant="ghost"
                    size="sm"
                    className={styles.sidebarLock}
                    icon={<Lock />}
                    aria-label={t('Privacy.Sidebar')}
                    aria-keyshortcuts="Meta+Shift+L"
                    onClick={() => void vaultCommand({ action: 'lock' })}
                  />
                }
              />
              <TooltipContent side="bottom">{t('Privacy.Sidebar')} &nbsp;⌘⇧L</TooltipContent>
            </Tooltip>
          )}
          <SidebarToggle
            collapsed={compact}
            controls="sidebar"
            onToggle={() => (ofWeb ? setBrowserCollapsed(!compact) : setCollapsed(!compact))}
          />
        </SidebarHeader>
        <SidebarContent>
          <SidebarGroup>
            <SidebarGroupContent>
              <SidebarMenu>
                <MenuItem
                  id="chat-new"
                  icon={<Plus aria-hidden />}
                  label={t('ConversationList.New')}
                  active={chatIsPage && chat.active === ''}
                  compact={compact}
                  onSelect={() => {
                    chat.newChat();
                    showChat('page');
                  }}
                />
              </SidebarMenu>
            </SidebarGroupContent>
          </SidebarGroup>
          <SidebarGroup>
            <SidebarGroupContent>
              <SidebarMenu>
                {pages.map(({ page: target, icon: Icon, label }) => (
                  <MenuItem
                    key={target}
                    icon={<Icon aria-hidden />}
                    label={t(label)}
                    active={!chatIsPage && page === target}
                    compact={compact}
                    count={target === 'suggestions' ? newSuggestions : 0}
                    onSelect={() => openPage(target)}
                  />
                ))}
              </SidebarMenu>
            </SidebarGroupContent>
          </SidebarGroup>
          {compact ? null : (
            <ConversationList
              chat={chat}
              onOpenChat={() => {
                showChat('page');
              }}
            />
          )}
        </SidebarContent>
        <SidebarFooter>
          <SidebarMenu>
            <UpdateItem compact={compact} />
            {page === 'glasshouse' && !chatIsPage ? null : (
              <MenuItem
                id="sidebar-feedback"
                icon={<MessageSquareWarning aria-hidden />}
                label={t('Feedback.SidebarItem')}
                compact={compact}
                onSelect={() => {
                  void commands.openFeedback();
                }}
              />
            )}
          </SidebarMenu>
          {userName === '' ? null : (
            <div id="sidebar-user" className={styles.user} title={userName}>
              <span className={styles.avatar} aria-hidden>
                {userName.charAt(0)}
              </span>
              {compact ? null : <span className={styles.userName}>{userName}</span>}
            </div>
          )}
          <AgentStatusLine state={state} compact={compact} />
        </SidebarFooter>
      </Sidebar>
      <SidebarInset render={<main className={styles.workspace} />}>
        {chatIsPage ? null : (
          <div className={styles.pageArea}>
            <PageFrame
              layout={ofWeb ? 'chat' : 'page'}
              underBar={chatClosed}
              spacing="normal"
              width={
                page === 'dashboard' ||
                page === 'memory' ||
                page === 'settings' ||
                page === 'status' ||
                page === 'suggestions'
                  ? 'broad'
                  : 'normal'
              }
              banner={banner}
            >
              {page === 'status' ? (
                <StatusPage status={status} />
              ) : page === 'dashboard' ? (
                <DashboardPage
                  status={status}
                  onOpenSettings={() => openSettings('collection')}
                  onOpenLink={openTicketOnPage}
                />
              ) : page === 'browser' ? (
                <WebBrowserPage />
              ) : page === 'glasshouse' ? (
                <GlasshousePage />
              ) : page === 'suggestions' ? (
                <WorkspaceSuggestions
                  onOpenThing={(id) => {
                    openPage('memory');
                    setMemoryThing(id);
                  }}
                />
              ) : page === 'memory' ? (
                <MemoryPage
                  starting={vault !== null && profileStarting}
                  onOpenSettings={() => openSettings('collection')}
                  onOpenSetup={() => openSettings('dashboard')}
                  thing={memoryThing}
                />
              ) : (
                <SettingsPage
                  chat={chat}
                  erasing={erasing}
                  status={status}
                  onOpenDashboard={() => openPage('dashboard')}
                  onPairingClosed={setPairingCloseFailed}
                  onAskConsent={askConsent}
                />
              )}
            </PageFrame>
            {/* The page keeps its day, view and tabs beside the window; closing the window gives it all of the area. */}
            {ticketOpen ? (
              <div className={styles.ticketWindow}>
                <LinkPanel panel={{ ...linkPanel, close: closeTicket }} page={null} />
              </div>
            ) : null}
          </div>
        )}
        {/* The column follows the page in the tree, as it does on the screen, so the keyboard reaches them in that order. While a ticket is open beside the tracker it gives its room to the window; it is only hidden. */}
        <ChatDock
          mode={ticketOpen ? 'closed' : shownMode}
          width={dockPrefs.width}
          banner={banner}
          title={
            chat.conversations.find((conversation) => conversation.id === chat.active)?.title ?? ''
          }
          onExpand={() => {
            showChat('page');
          }}
          onClose={closeChat}
          onResize={(width) => {
            rememberDock({ width });
          }}
        >
          {/* The chat stays in the same place of the tree, so a page or a link never remounts it. */}
          <div className={linkPanel.open && chatIsPage ? splitStyles.split : splitStyles.single}>
            {linkPanel.open && chatIsPage ? (
              <LinkPanel
                panel={linkPanel}
                page={
                  (linkPanel.page ?? linkPanel.parked) === 'time-tracker' ? (
                    <DashboardVisible.Provider value={linkPanel.page !== null}>
                      <DashboardPage
                        status={status}
                        onOpenSettings={() => openSettings('collection')}
                        onOpenLink={openTicketInPanel}
                      />
                    </DashboardVisible.Provider>
                  ) : null
                }
              />
            ) : null}
            <ChatPage
              positions={threadPositions.current}
              modelSet={modelSet}
              profileAvailable={profileAvailable}
              userName={userName}
              focusToken={focusToken}
              asPage={chatIsPage}
              onboarding={
                consent.sources === null ? null : (
                  <Onboarding
                    onboarding={onboarding}
                    onOpenSettings={() => openSettings('model')}
                    status={status}
                    onOpenMemory={openMemory}
                    onOpenTracker={openTracker}
                    onClose={consent.done}
                  />
                )
              }
              onboardingStage={onboarding.stage}
              onScreen={chatMode !== 'closed' && !ticketOpen}
              onOpenLink={openLink}
              onOpenSettings={() => openSettings('model')}
            />
          </div>
        </ChatDock>
        {/* A web page is drawn over the window, so the bar would be under it: a strip beside the page opens the chat there. */}
        {chatClosed ? (
          ofWeb ? (
            <ChatTab onOpen={() => showChat('side')} />
          ) : (
            <AskBar onOpen={() => showChat('side')} />
          )
        ) : null}
      </SidebarInset>
    </SidebarProvider>
  );
}
