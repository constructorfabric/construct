/** The tools the app has a mark for. */
export type ToolKey = 'claude-code' | 'codex' | 'chatgpt' | 'claude-app' | 'screen';

/** The tool's own colour and mark, as the design draws its tile. */
export const toolBrand: Readonly<
  Record<ToolKey, { readonly color: string; readonly mark: string }>
> = {
  'claude-code': { color: '#d97757', mark: 'CC' },
  codex: { color: '#111827', mark: 'Cx' },
  chatgpt: { color: '#10a37f', mark: 'GPT' },
  'claude-app': { color: '#d97757', mark: 'C' },
  screen: { color: '#1a73e8', mark: 'Aw' },
};
