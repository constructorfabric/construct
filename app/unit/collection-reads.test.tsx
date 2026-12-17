import { isValidElement } from 'react';
import type { ReactElement, ReactNode } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import type { AllowedReads, CollectionSettings } from '../src/agent-settings';
import { ScreenDetails } from '../src/ui/CollectionSettingsForm';
import { ScreenReads, chatsWith, chatAppIds, draftKey, hasChats } from '../src/ui/ScreenReads';

const on: CollectionSettings = {
  enabled: true,
  claudeCode: true,
  codex: true,
  chatgpt: true,
  claudeApp: true,
  screen: true,
};

const nothing: AllowedReads = { apps: [], hosts: [] };

const seen: AllowedReads = {
  apps: [
    { bundleId: 'com.example.Zulip', name: 'Zulip', on: true, chats: ['Ann', 'Bob'] },
    { bundleId: 'com.example.Mail', name: 'Mail', on: false, chats: [] },
    { bundleId: 'com.google.Chrome', name: 'Google Chrome', on: true, chats: [] },
  ],
  hosts: [
    { host: 'chat.example.com', on: true, chats: [] },
    { host: 'example.org', on: false, chats: ['Team'] },
  ],
};

function details(settings: CollectionSettings, shown: AllowedReads): string {
  return renderToStaticMarkup(
    <ScreenDetails
      settings={settings}
      status={null}
      reads={shown}
      drafts={{}}
      onDraft={vi.fn()}
      onReads={vi.fn()}
    />,
  );
}

function reads(drafts: Readonly<Record<string, string>> = {}) {
  const onChange = vi.fn();
  const onDraft = vi.fn();
  const opened = [
    'screen-read-app-com.example.Zulip',
    'screen-read-host-chat.example.com',
    'screen-read-host-example.org',
  ];
  const tree = ScreenReads({ reads: seen, drafts, onDraft, onChange, opened, onOpen: vi.fn() });
  return { tree, onChange, onDraft };
}

function props(node: ReactNode): Record<string, unknown> | null {
  return isValidElement(node) ? (node.props as Record<string, unknown>) : null;
}

/** The element with `id` in a tree of elements that a component without state returned. */
function byId(node: ReactNode, id: string): ReactElement<Record<string, unknown>> {
  const found: ReactElement<Record<string, unknown>>[] = [];
  const walk = (child: ReactNode): void => {
    if (Array.isArray(child)) {
      child.forEach(walk);
      return;
    }
    const own = props(child);
    if (own === null) {
      return;
    }
    if (own.id === id) {
      found.push(child as ReactElement<Record<string, unknown>>);
    }
    walk(own.children as ReactNode);
  };
  walk(node);
  if (found.length !== 1) {
    throw new Error(`${found.length} elements have the id ${id}`);
  }
  const [element] = found;
  if (element === undefined) {
    throw new Error(`no element has the id ${id}`);
  }
  return element;
}

describe('the applications and websites Construct may read', () => {
  it('show only while collection is on and the screen switch is on', () => {
    expect(details({ ...on, screen: false }, seen)).toBe('');
    expect(details({ ...on, enabled: false }, seen)).toBe('');
    expect(details(on, seen)).toContain('id="screen-reads"');
  });

  it('say so when nothing was seen yet', () => {
    const markup = details(on, nothing);
    expect(markup).toContain('id="screen-reads-empty"');
    expect(markup).toContain('Nothing seen yet.');
    expect(markup).not.toContain('screen-reads-apps');
  });

  it('lists the applications with a switch each, and the browsers only as hosts', () => {
    const markup = renderToStaticMarkup(<>{reads().tree}</>);
    expect(markup).toContain('Zulip');
    expect(markup).toContain('com.example.Mail');
    expect(markup).not.toContain('Google Chrome');
    expect(markup).not.toContain('screen-read-app-com.google.Chrome');
    // One switch for each of the two applications and each of the two hosts.
    expect(markup.match(/role="switch"/g)).toHaveLength(4);
    expect(markup).toContain('Websites in Chrome and Safari');
    expect(markup).toContain('chat.example.com');
    expect(markup).toContain('example.org');
  });

  it('shows each switch as the agent says', () => {
    const markup = renderToStaticMarkup(<>{reads().tree}</>);
    const checkedOf = (label: string): string | undefined =>
      markup.match(
        new RegExp(`role="switch"[^>]*aria-checked="(\\w+)"[^>]*aria-labelledby="${label}-label"`),
      )?.[1];
    expect(checkedOf('screen-read-app-com.example.Zulip')).toBe('true');
    expect(checkedOf('screen-read-app-com.example.Mail')).toBe('false');
    expect(checkedOf('screen-read-host-chat.example.com')).toBe('true');
    expect(checkedOf('screen-read-host-example.org')).toBe('false');
  });

  it('send the update of one application when its switch is turned on or off', () => {
    const { tree, onChange } = reads();
    const zulip = byId(tree, 'screen-read-app-com.example.Zulip-switch').props;
    const mail = byId(tree, 'screen-read-app-com.example.Mail-switch').props;
    (zulip.onCheckedChange as (on: boolean) => void)(false);
    (mail.onCheckedChange as (on: boolean) => void)(true);
    expect(onChange.mock.calls).toEqual([
      [{ apps: [{ bundleId: 'com.example.Zulip', name: 'Zulip', on: false }] }],
      [{ apps: [{ bundleId: 'com.example.Mail', name: 'Mail', on: true }] }],
    ]);
  });

  it('send the update of one host when its switch is turned on or off', () => {
    const { tree, onChange } = reads();
    const host = byId(tree, 'screen-read-host-example.org-switch').props;
    (host.onCheckedChange as (on: boolean) => void)(true);
    expect(onChange).toHaveBeenCalledWith({ hosts: [{ host: 'example.org', on: true }] });
  });

  it('say every chat is read when none is typed, and count the chats when some are', () => {
    const markup = renderToStaticMarkup(<>{reads().tree}</>);
    expect(markup).toContain('Chats: all');
    expect(markup).toContain('No chat is typed, so every chat is read.');
    expect(markup).toContain('Chats: 2');
    expect(markup).toContain('Chats: 1');
    expect(markup).toContain('Remove Ann');
    expect(markup).toContain('Remove Team');
  });

  it('send the chat typed for an application when it is added', () => {
    const key = draftKey('app', 'com.example.Zulip');
    const { tree, onChange, onDraft } = reads({ [key]: '  Carl ' });
    const preventDefault = vi.fn();
    const form = byId(tree, 'screen-read-app-com.example.Zulip-chat-form');
    (form.props.onSubmit as (event: { preventDefault: () => void }) => void)({ preventDefault });
    expect(preventDefault).toHaveBeenCalled();
    expect(onChange).toHaveBeenCalledWith({
      apps: [{ bundleId: 'com.example.Zulip', name: 'Zulip', chats: ['Ann', 'Bob', 'Carl'] }],
    });
    expect(onDraft).toHaveBeenCalledWith(key, '');
  });

  it('send the chat typed for a host when it is added', () => {
    const key = draftKey('host', 'chat.example.com');
    const { tree, onChange } = reads({ [key]: 'Standup' });
    const form = byId(tree, 'screen-read-host-chat.example.com-chat-form');
    (form.props.onSubmit as (event: { preventDefault: () => void }) => void)({
      preventDefault: vi.fn(),
    });
    expect(onChange).toHaveBeenCalledWith({
      hosts: [{ host: 'chat.example.com', chats: ['Standup'] }],
    });
  });

  it('send nothing for an empty or repeated chat, and keep Add off', () => {
    for (const draft of ['  ', 'ann']) {
      const key = draftKey('app', 'com.example.Zulip');
      const { tree, onChange } = reads({ [key]: draft });
      const form = byId(tree, 'screen-read-app-com.example.Zulip-chat-form');
      (form.props.onSubmit as (event: { preventDefault: () => void }) => void)({
        preventDefault: vi.fn(),
      });
      expect(onChange).not.toHaveBeenCalled();
      expect(byId(tree, 'screen-read-app-com.example.Zulip-chat-add').props.disabled).toBe(true);
    }
  });

  it('send the chats without the one removed', () => {
    const { tree, onChange } = reads();
    const markup = renderToStaticMarkup(<>{tree}</>);
    expect(markup).toContain('aria-label="Remove Ann"');
    const button = byId(tree, 'screen-read-app-com.example.Zulip-chat-remove-0');
    (button.props.onClick as () => void)();
    expect(onChange).toHaveBeenCalledWith({
      apps: [{ bundleId: 'com.example.Zulip', name: 'Zulip', chats: ['Bob'] }],
    });
  });
});

describe('chatsWith', () => {
  it.each([
    ['an empty text', '  '],
    ['a repeated chat in another case', 'ann'],
  ])('gives nothing for %s', (_name, typed) => {
    expect(chatsWith(['Ann'], typed)).toBeNull();
  });

  it('gives nothing past 100 chats or 200 characters', () => {
    expect(
      chatsWith(
        Array.from({ length: 100 }, (_, i) => `c${i}`),
        'new',
      ),
    ).toBeNull();
    expect(chatsWith([], 'x'.repeat(201))).toBeNull();
    expect(chatsWith([], 'x'.repeat(200))).toHaveLength(1);
  });
});

describe('hasChats', () => {
  const app = (id: string, name: string, chats: readonly string[] = []) =>
    hasChats({ kind: 'app', id, name, chats });
  const host = (name: string, chats: readonly string[] = []) =>
    hasChats({ kind: 'host', id: name, name, chats });

  it('is true for each messenger, by its English name or its bundle id', () => {
    for (const name of [
      'Telegram',
      'Slack',
      'WhatsApp',
      'Messages',
      'Discord',
      'Microsoft Teams',
      'Signal',
      'Zulip',
      'Viber',
      'Mattermost',
      'Element',
      'Skype',
    ]) {
      expect(app('com.example.x', name), name).toBe(true);
    }
    expect(app('com.apple.MobileSMS', 'Сообщения')).toBe(true);
    expect(app('com.microsoft.teams2', 'Teams (work or school)')).toBe(true);
  });

  it('is true for each bundle id on the list, whatever the name', () => {
    for (const id of chatAppIds) {
      expect(app(id, 'Unrelated'), id).toBe(true);
    }
  });

  it('is false for an application with no chats, unless some are typed', () => {
    expect(app('com.apple.finder', 'Finder')).toBe(false);
    expect(app('com.apple.mail', 'Mail')).toBe(false);
    expect(app('com.apple.mail', 'Mail', ['Ann'])).toBe(true);
  });

  it('is true for each chat website and the three patterns', () => {
    for (const name of [
      'web.telegram.org',
      'app.slack.com',
      'web.whatsapp.com',
      'teams.microsoft.com',
      'teams.cloud.microsoft',
      'teams.live.com',
      'discord.com',
      'messenger.com',
      'chat.example.com',
      'acme.slack.com',
      'zulip.example.com',
      'acme.zulipchat.com',
    ]) {
      expect(host(name), name).toBe(true);
    }
  });

  it('is false for other websites, and for a host that only contains zulip', () => {
    expect(host('example.org')).toBe(false);
    expect(host('zulipfan.example')).toBe(false);
    expect(host('example.org', ['Team'])).toBe(true);
  });
});
