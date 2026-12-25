import { actions, unavailable } from './bridge';
import { useQueryClient, type QueryClient } from '@tanstack/react-query';
import { currentClient } from './client';

const failed = { result: 'failed', error: 'unreachable', checks: [] } as const;

/** Imperative commands also work in cleanup callbacks and ordered multi-step operations.
 * Keep arguments and results out of mutation state, including credentials, QR offers and images.
 * Remove each settled record immediately, even if its caller has gone away. */
export function commandsFor(client: QueryClient, api: ReturnType<typeof actions>) {
  function bind<A extends unknown[], T>(send: (...args: A) => Promise<T>, fallback: NoInfer<T>) {
    return async (...args: A): Promise<T> => {
      if (!currentClient(client)) return fallback;
      const cache = client.getMutationCache();
      let result: T = fallback;
      const mutation = cache.build(client, {
        mutationFn: async () => {
          if (!currentClient(client)) return;
          try {
            const reply = send(...args);
            // Electron has copied the input. Drop references to forms and screenshots while waiting.
            args.length = 0;
            result = await reply;
          } catch {
            throw new Error('Command unavailable');
          }
        },
      });
      try {
        await mutation.execute(undefined);
        return currentClient(client) ? result : fallback;
      } catch {
        return fallback;
      } finally {
        cache.remove(mutation);
      }
    };
  }
  return {
    saveModel: bind(api.saveModel, unavailable),
    removeKey: bind(api.removeKey, unavailable),
    saveHarness: bind(api.saveHarness, unavailable),
    saveFlowModel: bind(api.saveFlowModel, unavailable),
    saveSpendCap: bind(api.saveSpendCap, unavailable),
    saveCollection: bind(api.saveCollection, unavailable),
    saveReads: bind(api.saveReads, unavailable),
    answerCollection: bind(api.answerCollection, unavailable),
    connectMemoryClient: bind(api.connectMemoryClient, unavailable),
    disconnectMemoryClient: bind(api.disconnectMemoryClient, unavailable),
    eraseEverything: bind(api.eraseEverything, unavailable),
    deleteMemoryFact: bind(api.deleteMemoryFact, unavailable),
    changeDashboardProject: bind(api.changeDashboardProject, unavailable),
    forgetDashboardActivity: bind(api.forgetDashboardActivity, unavailable),
    startDashboardSetup: bind(api.startDashboardSetup, unavailable),
    cancelDashboardSetup: bind(api.cancelDashboardSetup, unavailable),
    sendMessage: bind(api.sendMessage, unavailable),
    deleteConversation: bind(api.deleteConversation, unavailable),
    openPhonePairing: bind(api.openPhonePairing, unavailable),
    closePhonePairing: bind(api.closePhonePairing, unavailable),
    unpairPhone: bind(api.unpairPhone, unavailable),
    sendFeedback: bind(api.sendFeedback, unavailable),
    testModel: bind(api.testModel, failed),
    runMemoryCheck: bind(api.runMemoryCheck, failed),
    openLink: bind(api.openLink, false),
    openPane: bind(api.openPane, false),
    copyText: bind(api.copyText, false),
    openInBrowser: bind(api.openInBrowser, false),
    openInPanel: bind(api.openInPanel, false),
    goBrowser: bind(api.goBrowser, 'refused'),
    goGlasshouse: bind(api.goGlasshouse, 'refused'),
    cancelMemoryCheck: bind(api.cancelMemoryCheck, undefined),
    stopAnswer: bind(api.stopAnswer, undefined),
    stopAllAnswers: bind(api.stopAllAnswers, undefined),
    openFeedback: bind(api.openFeedback, undefined),
    saveFeedbackDraft: bind(api.saveFeedbackDraft, undefined),
    sizeFeedback: bind(api.sizeFeedback, undefined),
    closeFeedback: bind(api.closeFeedback, undefined),
    setFeedbackPage: bind(api.setFeedbackPage, undefined),
    checkForUpdate: bind(api.checkForUpdate, undefined),
    installUpdate: bind(api.installUpdate, undefined),
    hideGlasshouse: bind(api.hideGlasshouse, undefined),
    stepGlasshouse: bind(api.stepGlasshouse, undefined),
    selectGlasshouseTab: bind(api.selectGlasshouseTab, undefined),
    closeGlasshouseTab: bind(api.closeGlasshouseTab, undefined),
    hideBrowser: bind(api.hideBrowser, undefined),
    toggleBookmark: bind(api.toggleBookmark, undefined),
    stepBrowser: bind(api.stepBrowser, undefined),
    newBrowserTab: bind(api.newBrowserTab, undefined),
    selectBrowserTab: bind(api.selectBrowserTab, undefined),
    closeBrowserTab: bind(api.closeBrowserTab, undefined),
    hideLinkPanel: bind(api.hideLinkPanel, undefined),
    stepLinkPanel: bind(api.stepLinkPanel, undefined),
    closeLinkPanel: bind(api.closeLinkPanel, undefined),
    setBrowserChat: (enabled: boolean) => bind(api.setBrowserChat, !enabled)(enabled),
    showBrowser: bind<
      Parameters<typeof api.showBrowser>,
      Awaited<ReturnType<typeof api.showBrowser>> | null
    >(api.showBrowser, null),
    showGlasshouse: bind<
      Parameters<typeof api.showGlasshouse>,
      Awaited<ReturnType<typeof api.showGlasshouse>> | null
    >(api.showGlasshouse, null),
    showLinkPanel: bind<
      Parameters<typeof api.showLinkPanel>,
      Awaited<ReturnType<typeof api.showLinkPanel>> | null
    >(api.showLinkPanel, null),
  };
}

const bindings = new WeakMap<QueryClient, ReturnType<typeof commandsFor>>();
export function useCommands() {
  const client = useQueryClient();
  const cached = bindings.get(client);
  if (cached) return cached;
  const commands = commandsFor(client, actions());
  bindings.set(client, commands);
  return commands;
}
