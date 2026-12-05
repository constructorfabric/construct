import { Badge, Heading, Input, Text } from '@gears-frontx/ui-kit';
import { Search } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import type { AgentStatus } from '../agent-status';
import type { CollectionInput, CollectionSettings } from '../agent-settings';
import { t } from '../translation';
import styles from './app.module.css';
import { Section } from './components/Section';
import { SwitchRow } from './components/SwitchRow';
import { OutcomeMessage } from './ModelSettingsForm';
import { sampleDataOn } from './sample-data';
import { ScreenGrants } from './ScreenGrants';

function notInstalled(status: AgentStatus | null, source: string): boolean {
  return (
    status?.state === 'running' &&
    (status.connectors ?? []).some((c) => c.name === source && c.notInstalled)
  );
}

type ToolKey = 'claude-code' | 'codex' | 'chatgpt' | 'claude-app' | 'screen';

/** The tools in the design's groups; the agent's own are the only ones listed. */
type GroupKey = 'coding' | 'assistants' | 'computer';

const groups: readonly {
  readonly key: GroupKey;
  readonly tools: readonly ToolKey[];
}[] = [
  { key: 'coding', tools: ['claude-code', 'codex'] },
  { key: 'assistants', tools: ['chatgpt', 'claude-app'] },
  { key: 'computer', tools: ['screen'] },
];

/** Whether a tool matches the search, by its name, its group or what it reads. */
function matches(tool: ToolKey, group: GroupKey, query: string): boolean {
  const q = query.trim().toLocaleLowerCase();
  const text = [
    t(`CollectionSettingsForm.${tool === 'screen' ? 'Screen' : toolLabel[tool]}`),
    t(`CollectionSettingsForm.Group.${group}`),
    t(`CollectionSettingsForm.Reads.${tool}`),
  ]
    .join(' ')
    .toLocaleLowerCase();
  return q === '' || text.includes(q);
}

const toolLabel = {
  'claude-code': 'ClaudeCode',
  codex: 'Codex',
  chatgpt: 'ChatGpt',
  'claude-app': 'ClaudeApp',
} as const;

export function CollectionSettingsForm({
  settings,
  supportsScreen,
  status,
  notice,
  onSettings,
}: {
  readonly settings: CollectionSettings;
  /** Whether this computer can collect the time in apps and websites; when not, nothing of it shows. */
  readonly supportsScreen: boolean;
  readonly status: AgentStatus | null;
  readonly notice: string | null;
  readonly onSettings: (reply: {
    readonly collection: CollectionSettings;
    readonly notice: string | null;
  }) => void;
}): ReactNode {
  const [error, setError] = useState<string | null>(null);

  // A switch is saved the moment it is toggled, and shows what the agent answers, not what was asked.
  const save = async (input: CollectionInput): Promise<void> => {
    const result = await window.constructAgent.saveCollection(input);
    if (result.ok) {
      setError(null);
      onSettings(result);
    } else {
      setError(result.error);
    }
  };

  const [query, setQuery] = useState('');
  const sample = sampleDataOn();

  // What Construct reads is true of the tool; what it may not do is sample text until the agent says it.
  const permissions = (tool: ToolKey): ReactNode => (
    <div id={`collection-${tool}-permissions`} className={styles.permissions}>
      <Badge variant="outline">{t('CollectionSettingsForm.ReadOnly')}</Badge>
      <Text tone="muted" className={styles.detail}>
        {t('CollectionSettingsForm.Reads', { what: t(`CollectionSettingsForm.Reads.${tool}`) })}
      </Text>
      {sample && (
        <Text tone="muted" className={styles.detail}>
          {t('CollectionSettingsForm.Sample.Cant', {
            what: t(`CollectionSettingsForm.Sample.Cant.${tool}`),
          })}
        </Text>
      )}
    </div>
  );

  const row = (tool: ToolKey): ReactNode => {
    const off = !settings.enabled;
    switch (tool) {
      case 'claude-code':
        return (
          <SwitchRow
            id="collection-claude-code"
            label={t('CollectionSettingsForm.ClaudeCode')}
            checked={settings.enabled && settings.claudeCode}
            disabled={off}
            onChange={(claudeCode) => void save({ claudeCode })}
          />
        );
      case 'codex':
        return (
          <SwitchRow
            id="collection-codex"
            label={t('CollectionSettingsForm.Codex')}
            checked={settings.enabled && settings.codex}
            disabled={off}
            onChange={(codex) => void save({ codex })}
          />
        );
      case 'chatgpt':
        return (
          <SwitchRow
            id="collection-chatgpt"
            label={t('CollectionSettingsForm.ChatGpt')}
            description={
              notInstalled(status, 'chatgpt') ? t('CollectionSettingsForm.NotInstalled') : undefined
            }
            checked={settings.enabled && settings.chatgpt}
            disabled={off}
            onChange={(chatgpt) => void save({ chatgpt })}
          />
        );
      case 'claude-app':
        return (
          <SwitchRow
            id="collection-claude-app"
            label={t('CollectionSettingsForm.ClaudeApp')}
            description={
              notInstalled(status, 'claude-app')
                ? t('CollectionSettingsForm.NotInstalled')
                : t('CollectionSettingsForm.ClaudeAppHint')
            }
            checked={settings.enabled && settings.claudeApp}
            disabled={off}
            onChange={(claudeApp) => void save({ claudeApp })}
          />
        );
      case 'screen':
        return (
          <>
            <SwitchRow
              id="collection-screen"
              label={t('CollectionSettingsForm.Screen')}
              description={t('CollectionSettingsForm.ScreenHint')}
              checked={settings.enabled && settings.screen}
              disabled={off}
              onChange={(screen) => void save({ screen })}
            />
            {settings.enabled && settings.screen && <ScreenGrants status={status} />}
          </>
        );
    }
  };

  const shown = groups
    .map((group) => ({
      ...group,
      tools: group.tools.filter(
        (tool) => (tool !== 'screen' || supportsScreen) && matches(tool, group.key, query),
      ),
    }))
    .filter((group) => group.tools.length > 0);

  return (
    <Section
      titleId="collection-section-title"
      title={t('CollectionSettingsForm.Title')}
      notice={notice}
      noticeId="collection-notice"
      after={
        error === null ? null : (
          <OutcomeMessage id="collection-error" outcome={{ kind: 'error', text: error }} />
        )
      }
    >
      <SwitchRow
        id="collection-enabled"
        label={t('CollectionSettingsForm.All')}
        description={t('CollectionSettingsForm.AllHint')}
        checked={settings.enabled}
        onChange={(enabled) => void save({ enabled })}
      />
      <Input
        id="collection-search"
        type="search"
        icon={<Search aria-hidden />}
        aria-label={t('CollectionSettingsForm.Search')}
        placeholder={t('CollectionSettingsForm.SearchPlaceholder')}
        value={query}
        onValueChange={setQuery}
      />
      {shown.length === 0 && (
        <Text id="collection-no-match" tone="muted" render={<p />}>
          {t('CollectionSettingsForm.NoMatch', { search: query.trim() })}
        </Text>
      )}
      {shown.map((group) => (
        <div key={group.key} className={styles.tools}>
          <Heading typography="heading-2" render={<h3 />}>
            {t(`CollectionSettingsForm.Group.${group.key}`)}
          </Heading>
          {/* Under a master switch that is off a tool shows off and cannot be changed; its own saved value stays. */}
          {group.tools.map((tool) => (
            <div key={tool} id={`collection-${tool}-tool`}>
              {row(tool)}
              {permissions(tool)}
            </div>
          ))}
        </div>
      ))}
    </Section>
  );
}
