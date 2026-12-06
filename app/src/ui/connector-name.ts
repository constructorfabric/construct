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
            : name;
}

/**
 * What a "Learned from" row calls where a fact came from: the tool's name for people; one the app
 * has no name for is shown as the agent sent it.
 */
export function learnedSourceName(tool: string): string {
  return tool === 'mcp.manage_facts'
    ? t('MemoryPage.Learned.Source.mcp.manage_facts')
    : connectorName(tool);
}

/** Whether Settings → Collection has a switch for this source, so its row can link there. */
export function isCollectedTool(tool: string): boolean {
  return ['claude-code', 'codex', 'chatgpt', 'claude-app', 'screen-text'].includes(tool);
}
