import { t } from '../translation';

/** A tool's name for people; one the app has no name for is shown as the agent sent it. */
export function connectorName(name: string): string {
  return name === 'claude-code'
    ? t('StatusPage.Connector.claude-code')
    : name === 'codex'
      ? t('StatusPage.Connector.codex')
      : name === 'chatgpt'
        ? t('StatusPage.Connector.chatgpt')
        : name === 'claude-app'
          ? t('StatusPage.Connector.claude-app')
          : name === 'screen-text'
            ? t('StatusPage.Connector.screen-text')
            : name === 'chat'
              ? t('StatusPage.Connector.chat')
              : name === 'time-tracker'
                ? t('StatusPage.Connector.time-tracker')
                : name;
}

/** What the profile gives as the tool of a fact that any AI tool added through Construct's own. */
export const aiToolsSource = 'mcp.manage_facts';

/**
 * What a "Learned from" row calls where a fact came from: the tool's name for people; one the app
 * has no name for is shown as the agent sent it.
 */
export function learnedSourceName(tool: string): string {
  return tool === aiToolsSource
    ? t('MemoryPage.Learned.Source.mcp.manage_facts')
    : connectorName(tool);
}
