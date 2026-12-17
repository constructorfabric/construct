import { Button, Input, Switch, Text } from '@gears-frontx/ui-kit';
import { ChevronDown, X } from 'lucide-react';
import type { FormEvent, ReactNode } from 'react';
import { MAX_CHAT_CHARS, MAX_CHATS } from '../agent-settings';
import type { AllowedReads, ReadsInput } from '../agent-settings';
import { t } from '../translation';
import styles from './app.module.css';

/** The browsers whose websites are listed by host; their own application switch decides nothing. */
const browserIds: readonly string[] = ['com.google.Chrome', 'com.apple.Safari'];

/**
 * The AI assistants whose chats are a source of their own above, so their windows are not listed here.
 * The agent drops the same ids on its side (`NEVER_READ` in `allowed.rs`); this list also hides the
 * entries stored before that, which the agent's answer still carries.
 */
const assistantIds: readonly string[] = [
  'com.anthropic.claudefordesktop',
  'com.openai.chat',
  'com.openai.codex',
];

/**
 * The messengers whose windows are chats, by the name the application has in English and by its
 * bundle id: macOS shows the name in the language of the system, the bundle id never changes.
 */
const chatApps: readonly string[] = [
  'telegram',
  'slack',
  'whatsapp',
  'messages',
  'discord',
  'microsoft teams',
  'signal',
  'zulip',
  'viber',
  'mattermost',
  'element',
  'skype',
];

/** The bundle ids, in lower case: a row's id is compared in lower case. */
export const chatAppIds: readonly string[] = [
  'ru.keepcoder.telegram',
  'com.tdesktop.telegram',
  'com.tinyspeck.slackmacgap',
  'net.whatsapp.whatsapp',
  'com.apple.mobilesms',
  'com.hnc.discord',
  'com.microsoft.teams',
  'com.microsoft.teams2',
  'org.whispersystems.signal-desktop',
  'org.zulip.zulip-electron',
  'com.viber.osx',
  'mattermost.desktop',
  'im.riot.app',
  'com.skype.skype',
];

/** The websites whose pages are chats. */
const chatHosts: readonly string[] = [
  'web.telegram.org',
  'app.slack.com',
  'web.whatsapp.com',
  'teams.microsoft.com',
  'teams.cloud.microsoft',
  'teams.live.com',
  'discord.com',
  'messenger.com',
];

/** The chats with `draft` added, or `null` when there is nothing to add: empty, already there or too many. */
export function chatsWith(chats: readonly string[], draft: string): readonly string[] | null {
  const chat = draft.trim();
  const known = chats.some((c) => c.toLowerCase() === chat.toLowerCase());
  if (chat === '' || chat.length > MAX_CHAT_CHARS || known || chats.length >= MAX_CHATS) {
    return null;
  }
  return [...chats, chat];
}

/** The key of a typed chat, by the kind of the entry and its id. */
export const draftKey = (kind: 'app' | 'host', id: string): string => `${kind}:${id}`;

interface Row {
  readonly kind: 'app' | 'host';
  readonly id: string;
  readonly name: string;
  readonly on: boolean;
  readonly chats: readonly string[];
  readonly update: (change: {
    readonly on?: boolean;
    readonly chats?: readonly string[];
  }) => ReadsInput;
}

/**
 * Whether a row can hold chats: a messenger, a chat website, or one that already has chats typed.
 * The websites are the `chatHosts` list plus three patterns: a host that starts with `chat.`, a
 * Slack workspace (`<name>.slack.com`) and a Zulip server (`zulip` as a label of the host or
 * `zulipchat.com`).
 */
export function hasChats(row: Pick<Row, 'kind' | 'id' | 'name' | 'chats'>): boolean {
  if (row.chats.length > 0) {
    return true;
  }
  const name = row.name.toLowerCase();
  if (row.kind === 'app') {
    return chatApps.includes(name) || chatAppIds.includes(row.id.toLowerCase());
  }
  return (
    chatHosts.includes(name) ||
    name.startsWith('chat.') ||
    name.endsWith('.slack.com') ||
    name.split('.').includes('zulip') ||
    name.endsWith('.zulipchat.com')
  );
}

/** The tones a row's mark takes, the same one for the same name. */
const tones = ['blue', 'purple', 'teal', 'brown'] as const;

function tone(name: string): (typeof tones)[number] {
  let sum = 0;
  for (const char of name) {
    sum = (sum + (char.codePointAt(0) ?? 0)) % tones.length;
  }
  return tones[sum] ?? 'blue';
}

/** The letter a row's mark shows: the first of the name, past a leading `www.`. */
const mark = (name: string): string =>
  name
    .replace(/^www\./i, '')
    .charAt(0)
    .toUpperCase();

/**
 * What Construct may read from the screen: the applications seen in front lately and the websites
 * of the browsers, each with its switch, and the chats typed for a messenger or a chat website.
 * It holds no state of its own: what is typed, what is open, and the change a switch or a chat
 * makes, go to the caller.
 */
export function ScreenReads({
  reads,
  drafts,
  onDraft,
  onChange,
  opened,
  onOpen,
}: {
  readonly reads: AllowedReads;
  /** The chat typed so far for each entry, by `draftKey`. */
  readonly drafts: Readonly<Record<string, string>>;
  readonly onDraft: (key: string, text: string) => void;
  readonly onChange: (input: ReadsInput) => void;
  /** The rows whose chats are open, by the element id of the row. */
  readonly opened: readonly string[];
  /** Opens what is closed, or closes what is open, by the same key. */
  readonly onOpen: (key: string) => void;
}): ReactNode {
  const apps: readonly Row[] = reads.apps
    .filter((app) => !browserIds.includes(app.bundleId) && !assistantIds.includes(app.bundleId))
    .map((app) => ({
      kind: 'app',
      id: app.bundleId,
      name: app.name,
      on: app.on,
      chats: app.chats,
      update: (change) => ({ apps: [{ bundleId: app.bundleId, name: app.name, ...change }] }),
    }));
  const hosts: readonly Row[] = reads.hosts.map((host) => ({
    kind: 'host',
    id: host.host,
    name: host.host,
    on: host.on,
    chats: host.chats,
    update: (change) => ({ hosts: [{ host: host.host, ...change }] }),
  }));

  const chatPanel = (row: Row, base: string): ReactNode => {
    const key = draftKey(row.kind, row.id);
    const draft = drafts[key] ?? '';
    const added = chatsWith(row.chats, draft);
    const submit = (event: FormEvent): void => {
      event.preventDefault();
      if (added !== null) {
        onChange(row.update({ chats: added }));
        onDraft(key, '');
      }
    };
    return (
      <div className={styles.readsChats} id={`${base}-chats`}>
        {row.chats.length === 0 ? (
          <Text tone="muted" typography="meta" id={`${base}-chats-hint`}>
            {t('ScreenReads.ChatsHint')}
          </Text>
        ) : (
          <ul className={styles.readsChatList} aria-label={t('ScreenReads.Chats')}>
            {row.chats.map((chat, index) => (
              <li key={chat} className={styles.readsChat}>
                <Text typography="meta">{chat}</Text>
                <Button
                  id={`${base}-chat-remove-${index}`}
                  type="button"
                  variant="ghost"
                  size="sm"
                  icon={<X />}
                  aria-label={t('ScreenReads.RemoveChat', { chat })}
                  onClick={() => {
                    onChange(row.update({ chats: row.chats.filter((c) => c !== chat) }));
                  }}
                />
              </li>
            ))}
          </ul>
        )}
        <form className={styles.readsChatForm} id={`${base}-chat-form`} onSubmit={submit}>
          <Input
            id={`${base}-chat`}
            aria-label={t('ScreenReads.ChatName')}
            placeholder={t('ScreenReads.ChatName')}
            value={draft}
            maxLength={MAX_CHAT_CHARS}
            autoComplete="off"
            onValueChange={(text) => {
              onDraft(key, text);
            }}
          />
          <Button
            id={`${base}-chat-add`}
            type="submit"
            variant="outline"
            size="sm"
            disabled={added === null}
          >
            {t('ScreenReads.AddChat')}
          </Button>
        </form>
      </div>
    );
  };

  const row = (entry: Row): ReactNode => {
    const base = `screen-read-${entry.kind}-${entry.id}`;
    const chats = hasChats(entry);
    const open = opened.includes(base);
    return (
      <li key={entry.id} className={styles.readsRow} id={base} data-off={entry.on ? undefined : ''}>
        <span className={styles.readsMark} data-tone={tone(entry.name)} aria-hidden="true">
          {mark(entry.name)}
        </span>
        <Text
          className={styles.readsName}
          id={`${base}-label`}
          title={entry.kind === 'app' ? entry.id : undefined}
        >
          {entry.name}
        </Text>
        {chats ? (
          <Button
            id={`${base}-chats-toggle`}
            type="button"
            variant="ghost"
            size="sm"
            className={styles.readsChatsToggle}
            aria-expanded={open}
            aria-controls={open ? `${base}-chats` : undefined}
            onClick={() => {
              onOpen(base);
            }}
          >
            {entry.chats.length === 0
              ? t('ScreenReads.AllChats')
              : t('ScreenReads.SomeChats', { count: entry.chats.length })}
            <ChevronDown aria-hidden="true" data-open={open ? '' : undefined} />
          </Button>
        ) : (
          // Keeps the switch in the last column of the grid on a row with no chats button.
          <span className={styles.readsSpacer} />
        )}
        <Switch
          id={`${base}-switch`}
          checked={entry.on}
          aria-labelledby={`${base}-label`}
          onCheckedChange={(on) => {
            onChange(entry.update({ on }));
          }}
        />
        {chats && open && chatPanel(entry, base)}
      </li>
    );
  };

  const group = (key: 'apps' | 'hosts', rows: readonly Row[]): ReactNode => {
    if (rows.length === 0) {
      return null;
    }
    return (
      <section className={styles.readsGroup} aria-labelledby={`screen-reads-${key}-title`}>
        <Text typography="label" id={`screen-reads-${key}-title`}>
          {t(`ScreenReads.${key === 'apps' ? 'Apps' : 'Hosts'}`)}
        </Text>
        <Text tone="muted" typography="meta" className={styles.detail}>
          {t(`ScreenReads.${key === 'apps' ? 'AppsHint' : 'HostsHint'}`)}
        </Text>
        <ul className={styles.readsList} id={`screen-reads-${key}`}>
          {rows.map(row)}
        </ul>
      </section>
    );
  };

  return (
    <div className={styles.reads} id="screen-reads">
      {apps.length === 0 && hosts.length === 0 ? (
        <Text id="screen-reads-empty" tone="muted" className={styles.detail}>
          {t('ScreenReads.Empty')}
        </Text>
      ) : (
        <>
          {group('apps', apps)}
          {group('hosts', hosts)}
        </>
      )}
    </div>
  );
}
