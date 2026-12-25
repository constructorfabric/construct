import {
  Accordion,
  AccordionContent,
  AccordionItem,
  AccordionTrigger,
  Badge,
  Card,
  CardContent,
  Input,
  Item,
  ItemActions,
  ItemContent,
  ItemDescription,
  ItemFooter,
  ItemGroup,
  ItemMedia,
  ItemSeparator,
  ItemTitle,
  Switch,
  Text,
} from '@gears-frontx/ui-kit';
import { Code, Monitor, Search, Sparkles } from 'lucide-react';
import { useState } from 'react';
import type { ComponentType, ReactNode } from 'react';
import type { AgentStatus } from '../agent-status';
import type {
  AllowedReads,
  CollectionInput,
  CollectionSettings,
  ReadsInput,
  SettingsResult,
} from '../agent-settings';
import { resumeReason, resumesAt } from '../resume-label';
import { t } from '../translation';
import styles from './app.module.css';
import { Section } from './components/Section';
import { SwitchRow } from './components/SwitchRow';
import { OutcomeMessage } from './ModelSettingsForm';
import { sampleDataOn } from './sample-data';
import { ScreenGrants } from './ScreenGrants';
import { ScreenReads } from './ScreenReads';

function notInstalled(status: AgentStatus | null, source: string): boolean {
  return (
    status?.state === 'running' &&
    (status.connectors ?? []).some((c) => c.name === source && c.notInstalled)
  );
}

type ToolKey = 'claude-code' | 'codex' | 'chatgpt' | 'claude-app' | 'screen';

/** The tools in the design's groups; the agent's own are the only ones listed. */
type GroupKey = 'coding' | 'assistants' | 'computer';

type Tone = 'blue' | 'purple' | 'teal';

/** Each group has an icon in one of the design's category colours. */
const groups: readonly {
  readonly key: GroupKey;
  readonly tools: readonly ToolKey[];
  readonly icon: ComponentType;
  readonly tone: Tone;
}[] = [
  { key: 'coding', tools: ['claude-code', 'codex'], icon: Code, tone: 'blue' },
  { key: 'assistants', tools: ['chatgpt', 'claude-app'], icon: Sparkles, tone: 'purple' },
  { key: 'computer', tools: ['screen'], icon: Monitor, tone: 'teal' },
];

/** The tool's own colour and mark, as the design draws its tile. */
const brand: Record<ToolKey, { readonly color: string; readonly mark: string }> = {
  'claude-code': { color: '#d97757', mark: 'CC' },
  codex: { color: '#111827', mark: 'Cx' },
  chatgpt: { color: '#10a37f', mark: 'GPT' },
  'claude-app': { color: '#d97757', mark: 'C' },
  screen: { color: '#1a73e8', mark: 'Aw' },
};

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

/** The permissions and the lists of what is read, under the screen switch; nothing while it is off. */
export function ScreenDetails({
  settings,
  status,
  reads,
  drafts,
  onDraft,
  onReads,
  opened = [],
  onOpen = () => undefined,
}: {
  readonly settings: CollectionSettings;
  readonly status: AgentStatus | null;
  readonly reads: AllowedReads;
  readonly drafts: Readonly<Record<string, string>>;
  readonly onDraft: (key: string, text: string) => void;
  readonly onReads: (input: ReadsInput) => void;
  /** The rows whose chats are open, see `ScreenReads`. */
  readonly opened?: readonly string[];
  readonly onOpen?: (key: string) => void;
}): ReactNode {
  if (!settings.enabled || !settings.screen) {
    return null;
  }
  return (
    <>
      <ScreenGrants status={status} />
      <ScreenReads
        reads={reads}
        drafts={drafts}
        onDraft={onDraft}
        onChange={onReads}
        opened={opened}
        onOpen={onOpen}
      />
    </>
  );
}

/** The line under the master switch while a pause has a resume time: when, or that it is overdue. */
function resumeText(settings: CollectionSettings, resumeRefused: string | null): string | null {
  const { resumeAt } = settings;
  if (settings.enabled || resumeAt === undefined) {
    return null;
  }
  const now = new Date();
  if (resumeAt > now.getTime()) {
    return resumesAt(resumeAt, now);
  }
  const reason = resumeReason(resumeAt, now, resumeRefused);
  return reason === null ? t('Resume.Resuming') : t('Resume.ResumingBecause', { reason });
}

export function CollectionSettingsForm({
  settings,
  reads,
  supportsScreen,
  status,
  notice,
  resumeRefused,
  answered,
  onAsk,
  onSettings,
}: {
  readonly settings: CollectionSettings;
  /** The applications and websites Construct may read from the screen. */
  readonly reads: AllowedReads;
  /** Whether this computer can collect the time in apps and websites; when not, nothing of it shows. */
  readonly supportsScreen: boolean;
  readonly status: AgentStatus | null;
  readonly notice: string | null;
  /** Why a timed pause did not end when it was due, when the agent says so. */
  readonly resumeRefused: string | null;
  /** Whether the person has answered the first-start question; until then nothing is read. */
  readonly answered: boolean;
  /** Asks the first-start question: before it is answered, switching collection on asks it. */
  readonly onAsk: () => void;
  readonly onSettings: (reply: {
    readonly collection: CollectionSettings;
    readonly reads: AllowedReads;
    readonly notice: string | null;
    readonly resumeRefused: string | null;
  }) => void;
}): ReactNode {
  const [error, setError] = useState<string | null>(null);
  const [drafts, setDrafts] = useState<Readonly<Record<string, string>>>({});
  const [opened, setOpened] = useState<readonly string[]>([]);

  // A switch is saved the moment it is toggled, and shows what the agent answers, not what was asked.
  const settle = (result: SettingsResult): void => {
    if (result.ok) {
      setError(null);
      onSettings(result);
    } else {
      setError(result.error);
    }
  };
  const save = async (input: CollectionInput): Promise<void> => {
    settle(await window.constructAgent.saveCollection(input));
  };
  const saveReads = async (input: ReadsInput): Promise<void> => {
    settle(await window.constructAgent.saveReads(input));
  };

  const [query, setQuery] = useState('');
  const [open, setOpen] = useState<readonly string[]>([]);
  const sample = sampleDataOn();
  // Nothing is read before the first-start question is answered, whatever the switches say.
  const collecting = answered && settings.enabled;
  const off = !collecting;

  // A tool's name, the note under it, and its own switch. Under a master switch that is off a tool
  // shows off and cannot be changed; its own saved value stays.
  const toolModel = (
    tool: ToolKey,
  ): {
    readonly label: string;
    readonly note?: string;
    readonly checked: boolean;
    readonly onChange: (on: boolean) => void;
  } => {
    switch (tool) {
      case 'claude-code':
        return {
          label: t('CollectionSettingsForm.ClaudeCode'),
          checked: collecting && settings.claudeCode,
          onChange: (claudeCode) => void save({ claudeCode }),
        };
      case 'codex':
        return {
          label: t('CollectionSettingsForm.Codex'),
          checked: collecting && settings.codex,
          onChange: (codex) => void save({ codex }),
        };
      case 'chatgpt':
        return {
          label: t('CollectionSettingsForm.ChatGpt'),
          note: notInstalled(status, 'chatgpt')
            ? t('CollectionSettingsForm.NotInstalled')
            : undefined,
          checked: collecting && settings.chatgpt,
          onChange: (chatgpt) => void save({ chatgpt }),
        };
      case 'claude-app':
        return {
          label: t('CollectionSettingsForm.ClaudeApp'),
          note: notInstalled(status, 'claude-app')
            ? t('CollectionSettingsForm.NotInstalled')
            : t('CollectionSettingsForm.ClaudeAppHint'),
          checked: collecting && settings.claudeApp,
          onChange: (claudeApp) => void save({ claudeApp }),
        };
      case 'screen':
        return {
          label: t('CollectionSettingsForm.Screen'),
          note: t('CollectionSettingsForm.ScreenHint'),
          checked: collecting && settings.screen,
          onChange: (screen) => void save({ screen }),
        };
    }
  };

  // What Construct reads is true of the tool; what it may not do is sample text until the agent says it.
  const card = (tool: ToolKey): ReactNode => {
    const model = toolModel(tool);
    const id = `collection-${tool}`;
    return (
      <div id={`${id}-tool`}>
        <Item size="sm" className={styles.toolCard} data-idle={model.checked ? undefined : ''}>
          <ItemMedia className={styles.toolTile}>
            <span
              className={styles.toolMark}
              style={{ background: brand[tool].color }}
              aria-hidden="true"
            >
              {brand[tool].mark}
            </span>
          </ItemMedia>
          <ItemContent>
            <ItemTitle>
              <span id={`${id}-label`}>{model.label}</span>
              <Badge variant="outline">{t('CollectionSettingsForm.ReadOnly')}</Badge>
            </ItemTitle>
            {model.note === undefined ? null : (
              <ItemDescription id={`${id}-hint`}>{model.note}</ItemDescription>
            )}
          </ItemContent>
          <ItemActions>
            <Switch
              id={id}
              checked={model.checked}
              disabled={off}
              aria-labelledby={`${id}-label`}
              aria-describedby={model.note === undefined ? undefined : `${id}-hint`}
              onCheckedChange={model.onChange}
            />
          </ItemActions>
          <ItemFooter className={styles.toolFooter}>
            <dl id={`${id}-permissions`} className={styles.permissions}>
              <Text tone="muted" typography="meta" render={<dt />}>
                {t('CollectionSettingsForm.ReadsLabel')}
              </Text>
              <Text typography="meta" render={<dd />}>
                {t(`CollectionSettingsForm.Reads.${tool}`)}
              </Text>
              <Text tone="muted" typography="meta" render={<dt />}>
                {t('CollectionSettingsForm.ActsLabel')}
              </Text>
              <Text tone="muted" typography="meta" render={<dd />}>
                {t('CollectionSettingsForm.ActsNothing')}
              </Text>
              {sample && (
                <>
                  <Text tone="muted" typography="meta" render={<dt />}>
                    {t('CollectionSettingsForm.CantLabel')}
                  </Text>
                  <Text typography="meta" render={<dd />}>
                    {t(`CollectionSettingsForm.Sample.Cant.${tool}`)}
                  </Text>
                </>
              )}
            </dl>
          </ItemFooter>
        </Item>
        {tool === 'screen' && (
          <ScreenDetails
            settings={{ ...settings, enabled: collecting }}
            status={status}
            reads={reads}
            drafts={drafts}
            opened={opened}
            onOpen={(key) => {
              setOpened((current) =>
                current.includes(key) ? current.filter((k) => k !== key) : [...current, key],
              );
            }}
            onDraft={(key, text) => {
              setDrafts((current) => ({ ...current, [key]: text }));
            }}
            onReads={(input) => void saveReads(input)}
          />
        )}
      </div>
    );
  };

  const searching = query.trim() !== '';
  const shown = groups
    .map((group) => ({
      ...group,
      tools: group.tools.filter(
        (tool) => (tool !== 'screen' || supportsScreen) && matches(tool, group.key, query),
      ),
    }))
    .filter((group) => group.tools.length > 0);
  const countOn = (tools: readonly ToolKey[]): number =>
    tools.filter((tool) => toolModel(tool).checked).length;

  const resume = resumeText(settings, resumeRefused);

  return (
    <Section
      titleId="collection-section-title"
      hideTitle
      title={t('CollectionSettingsForm.Title')}
      notice={notice}
      noticeId="collection-notice"
      after={
        error === null ? null : (
          <OutcomeMessage id="collection-error" outcome={{ kind: 'error', text: error }} />
        )
      }
    >
      <Card size="sm">
        <CardContent>
          <SwitchRow
            id="collection-enabled"
            label={t('CollectionSettingsForm.All')}
            description={t('CollectionSettingsForm.AllHint')}
            checked={collecting}
            onChange={(enabled) => {
              if (answered) {
                void save({ enabled });
              } else {
                onAsk();
              }
            }}
          />
          {!answered && (
            <Text id="collection-unanswered" tone="muted" render={<p />}>
              {t('CollectionSettingsForm.Unanswered')}
            </Text>
          )}
          {resume !== null && (
            <Text id="collection-resume" tone="muted" render={<p />}>
              {resume}
            </Text>
          )}
        </CardContent>
      </Card>
      <Input
        id="collection-search"
        type="search"
        className={styles.toolSearch}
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
      {shown.length > 0 && (
        <Card size="sm">
          <CardContent className={styles.groupsBody}>
            {/* While searching, every group with a match is open; otherwise the person's choice. */}
            <Accordion
              multiple
              value={searching ? shown.map((group) => group.key) : [...open]}
              onValueChange={(next) => {
                if (!searching) {
                  setOpen(next.map(String));
                }
              }}
            >
              {shown.map((group) => {
                const Icon = group.icon;
                const on = countOn(group.tools);
                return (
                  <AccordionItem
                    key={group.key}
                    value={group.key}
                    id={`collection-${group.key}-group`}
                  >
                    <AccordionTrigger className={styles.groupTrigger}>
                      <span className={styles.groupChip} data-tone={group.tone} aria-hidden="true">
                        <Icon />
                      </span>
                      <span className={styles.groupTitle}>
                        <Text typography="label" render={<span />}>
                          {t(`CollectionSettingsForm.Group.${group.key}`)}
                        </Text>
                        <Text typography="meta" tone="muted" render={<span />}>
                          {searching
                            ? t('CollectionSettingsForm.Found', {
                                count: group.tools.length,
                                total: groups.find((g) => g.key === group.key)?.tools.length ?? 0,
                              })
                            : `${
                                group.tools.length === 1
                                  ? t('CollectionSettingsForm.OneTool')
                                  : t('CollectionSettingsForm.Tools', { count: group.tools.length })
                              } · ${
                                on === 0
                                  ? t('CollectionSettingsForm.NoneOn')
                                  : t('CollectionSettingsForm.SomeOn', { count: on })
                              }`}
                        </Text>
                      </span>
                    </AccordionTrigger>
                    <AccordionContent>
                      <ItemGroup className={styles.toolList}>
                        {group.tools.map((tool, index) => (
                          <div key={tool}>
                            {index > 0 && <ItemSeparator />}
                            {card(tool)}
                          </div>
                        ))}
                      </ItemGroup>
                    </AccordionContent>
                  </AccordionItem>
                );
              })}
            </Accordion>
          </CardContent>
        </Card>
      )}
    </Section>
  );
}
