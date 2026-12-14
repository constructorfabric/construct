import { Button, Input, Switch, Text } from '@gears-frontx/ui-kit';
import { X } from 'lucide-react';
import type { FormEvent, ReactNode } from 'react';
import { MAX_CHAT_CHARS, MAX_CHATS } from '../agent-settings';
import type { AllowedReads, ReadsInput } from '../agent-settings';
import { t } from '../translation';
import styles from './app.module.css';

/** The browsers whose websites are listed by host; their own application switch decides nothing. */
const browserIds: readonly string[] = ['com.google.Chrome', 'com.apple.Safari'];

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
 * What Construct may read from the screen: the applications seen in front lately and the websites
 * of the browsers, each with its switch and the chats typed for it. It holds no state of its own:
 * what is typed, and the change a switch or a chat makes, go to the caller.
 */
export function ScreenReads({
  reads,
  drafts,
  onDraft,
  onChange,
}: {
  readonly reads: AllowedReads;
  /** The chat typed so far for each entry, by `draftKey`. */
  readonly drafts: Readonly<Record<string, string>>;
  readonly onDraft: (key: string, text: string) => void;
  readonly onChange: (input: ReadsInput) => void;
}): ReactNode {
  const apps: readonly Row[] = reads.apps
    .filter((app) => !browserIds.includes(app.bundleId))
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

  const chatEditor = (row: Row): ReactNode => {
    const key = draftKey(row.kind, row.id);
    const base = `screen-read-${row.kind}-${row.id}`;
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
      <details className={styles.readsChats} id={`${base}-chats`}>
        <summary>
          {row.chats.length === 0
            ? t('ScreenReads.AllChats')
            : t('ScreenReads.SomeChats', { count: row.chats.length })}
        </summary>
        {row.chats.length === 0 && (
          <Text tone="muted" className={styles.detail} id={`${base}-chats-hint`}>
            {t('ScreenReads.ChatsHint')}
          </Text>
        )}
        {row.chats.length > 0 && (
          <ul className={styles.readsChatList} aria-label={t('ScreenReads.Chats')}>
            {row.chats.map((chat, index) => (
              <li key={chat} className={styles.readsChat}>
                <Text>{chat}</Text>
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
      </details>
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
          {rows.map((row) => {
            const base = `screen-read-${row.kind}-${row.id}`;
            return (
              <li key={row.id} className={styles.readsRow} id={base}>
                <div className={styles.readsName}>
                  <Text className={styles.grantName} id={`${base}-label`}>
                    {row.name}
                  </Text>
                  {row.kind === 'app' && (
                    <Text tone="muted" typography="meta" className={styles.detail}>
                      {row.id}
                    </Text>
                  )}
                </div>
                <Switch
                  id={`${base}-switch`}
                  checked={row.on}
                  aria-labelledby={`${base}-label`}
                  onCheckedChange={(on) => {
                    onChange(row.update({ on }));
                  }}
                />
                {chatEditor(row)}
              </li>
            );
          })}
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
