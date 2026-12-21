import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import type { IncomingMessage, Server, ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import { agentSocketPath } from '../src/agent-socket';
import type { ElectronApplication, Page } from '@playwright/test';
import { withStandIn } from './fixtures';
import type { Session } from './fixtures';

export const token = 'cd'.repeat(32);

/** One node of the stand-in's profile: a thing, or an entry that hangs on one. */
export interface Node {
  /** The id the host gives the node; by default one that stays with it, like the gear's. */
  readonly id: string;
  readonly kind: string;
  /** The object of the node's fields. */
  readonly value: Record<string, unknown>;
  /** The id of the node that owns this one: an entry has one. */
  readonly owner?: string;
  /** When the gear stored it; a time shortly before now when not given. */
  readonly storedAt?: string;
}

/** A link between two nodes, as the node read lists it for both ends. */
export interface Link {
  readonly from: string;
  readonly to: string;
  readonly kind: string;
  readonly fields?: Record<string, unknown>;
}

/** What the fake host answers, and what it has been asked. */
export interface Host {
  nodes: Node[];
  links: Link[];
  /** The tools each node was learned from, by node id. */
  learned: Record<string, { tool: string; count: number }[]>;
  version: number | null;
  /** The status of every answer; anything but 200 is a gear that is not ready. */
  status: number;
  readonly urls: string[];
  /** The ids of the nodes the page asked to forget, in order. */
  readonly deletes: string[];
  /** The ids of the nodes the page read, in order. */
  readonly nodeReads: string[];
  /** The status the host answers a delete with: 204 deletes the node. */
  deleteStatus: number;
  /** While set, a delete waits for it before it is answered. */
  deleteGate: Promise<void> | null;
  /** While set, a profile read is answered with its body only after it. */
  listGate: Promise<void> | null;
  /** While set, a node read waits for it before it is answered. */
  nodeGate: Promise<void> | null;
  /** How many profile reads have been answered. */
  listAnswered: number;
  /** Whether collection is on, as the stand-in agent says it. */
  collecting: boolean;
  /** The stand-in agent cannot give its settings. */
  settingsFail: boolean;
  /** What the settings route says about an erasure that runs. */
  erasing: boolean;
  readonly port: () => number;
  /** Announces the host the way the agent does, in the runtime directory. */
  readonly announce: () => void;
  /** The host goes away and its file with it. */
  readonly withdraw: () => void;
  readonly stop: () => Promise<void>;
}

/** A moment before now, as the gear writes a time (RFC 3339). */
export const ago = (milliseconds: number): string =>
  new Date(Date.now() - milliseconds).toISOString();

/** A day `days` from today as the gear writes a date (`YYYY-MM-DD`), in local time. */
export function day(days: number): string {
  const date = new Date();
  date.setDate(date.getDate() + days);
  const two = (n: number): string => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
}

export function newHost(session: Pick<Session, 'env'>): Host {
  const file = path.join(
    path.dirname(agentSocketPath(session.env, process.platform)),
    'connection.json',
  );
  const urls: string[] = [];
  const host: Host = {
    nodes: [],
    links: [],
    learned: {},
    version: 1,
    status: 200,
    urls,
    deletes: [],
    nodeReads: [],
    deleteStatus: 204,
    deleteGate: null,
    listGate: null,
    nodeGate: null,
    listAnswered: 0,
    collecting: true,
    settingsFail: false,
    erasing: false,
    port: () => (server.address() as AddressInfo).port,
    announce: () => {
      mkdirSync(path.dirname(file), { recursive: true });
      writeFileSync(file, JSON.stringify({ port: host.port(), token }));
    },
    withdraw: () => {
      rmSync(file, { force: true });
    },
    stop: async () => {
      host.withdraw();
      server.closeAllConnections();
      await new Promise((resolve) => server.close(resolve));
    },
  };
  const fact = (node: Node) => ({
    entity_kind: node.kind,
    fact_id: node.id,
    property: node.kind,
    value: node.value,
    ...(node.owner === undefined ? {} : { owner: node.owner }),
    origin: { kind: 'agent' },
    stored_at: node.storedAt ?? ago(3_600_000),
  });
  const owned = (id: string): Node[] => {
    const found: Node[] = [];
    const walk = (owner: string): void => {
      for (const node of host.nodes.filter((one) => one.owner === owner)) {
        found.push(node);
        walk(node.id);
      }
    };
    walk(id);
    return found;
  };
  const details = (node: Node) => {
    const groups = new Map<string, object[]>();
    for (const link of host.links) {
      const other = link.from === node.id ? link.to : link.to === node.id ? link.from : undefined;
      const neighbour = host.nodes.find((one) => one.id === other);
      if (neighbour === undefined) {
        continue;
      }
      const list = groups.get(link.kind) ?? [];
      list.push({
        direction: link.from === node.id ? 'out' : 'in',
        fields: link.fields ?? {},
        node: fact(neighbour),
      });
      groups.set(link.kind, list);
    }
    return {
      node: fact(node),
      owned: host.nodes.filter((one) => one.owner === node.id).map(fact),
      neighbours: [...groups].map(([link, neighbours]) => ({ link, neighbours })),
      learned_from: host.learned[node.id] ?? [],
    };
  };
  const server: Server = createServer((request, response) => {
    void answer(request, response);
  });
  const answer = async (request: IncomingMessage, response: ServerResponse): Promise<void> => {
    const url = new URL(request.url ?? '', 'http://127.0.0.1');
    urls.push(`${url.pathname}${url.search}`);
    if (request.headers.authorization !== `Bearer ${token}`) {
      response.writeHead(401).end('{}');
      return;
    }
    if (request.method === 'DELETE') {
      const id = decodeURIComponent(url.pathname.split('/').pop() ?? '');
      host.deletes.push(id);
      await host.deleteGate;
      const node = host.nodes.find((one) => one.id === id);
      if (host.deleteStatus === 204 && node !== undefined) {
        // Forget takes the node, what it owns and every link of them; the other ends stay.
        const gone = new Set([id, ...owned(id).map((one) => one.id)]);
        host.nodes = host.nodes.filter((one) => !gone.has(one.id));
        host.links = host.links.filter((link) => !gone.has(link.from) && !gone.has(link.to));
        host.version = (host.version ?? 0) + 1;
      }
      response.writeHead(host.deleteStatus).end();
      return;
    }
    if (url.pathname.endsWith('/settings')) {
      response.writeHead(host.status, { 'Content-Type': 'application/json' });
      response.end(
        JSON.stringify({
          subject_id: 's',
          personalization_enabled: host.collecting,
          erasure_in_progress: host.erasing,
        }),
      );
      return;
    }
    if (host.status !== 200) {
      response.writeHead(host.status).end('{}');
      return;
    }
    if (url.pathname.endsWith('/facts')) {
      // Only the version is read from the facts list.
      response.writeHead(200, { 'Content-Type': 'application/json' });
      response.end(
        JSON.stringify({
          items: [],
          page_info: { next_cursor: null, prev_cursor: null, limit: 1 },
          version: host.version,
        }),
      );
      return;
    }
    const nodePath = '/profile/nodes/';
    if (url.pathname.includes(nodePath)) {
      const id = decodeURIComponent(
        url.pathname.slice(url.pathname.indexOf(nodePath) + nodePath.length),
      );
      host.nodeReads.push(id);
      await host.nodeGate;
      const node = host.nodes.find((one) => one.id === id);
      if (node === undefined) {
        response.writeHead(404, { 'Content-Type': 'application/problem+json' }).end('{}');
        return;
      }
      response.writeHead(200, { 'Content-Type': 'application/json' });
      response.end(JSON.stringify(details(node)));
      return;
    }
    // The profile, as it is now; a gated read tells it later, after what changed meanwhile.
    const kinds = [...new Set(host.nodes.map((node) => node.kind))];
    const body = JSON.stringify({
      subject_id: 's',
      categories: kinds.map((kind) => ({
        entity_kind: kind,
        facts: host.nodes.filter((node) => node.kind === kind).map(fact),
      })),
    });
    await host.listGate;
    host.listAnswered += 1;
    response.writeHead(200, { 'Content-Type': 'application/json' });
    response.end(body);
  };
  server.listen(0, '127.0.0.1');
  return host;
}

export const project = 'construct:t:project-onboarding';
export const priya = 'construct:t:person-priya';

/**
 * The example of the gear's acceptance criteria: Priya Shah works on the Construct Browser
 * onboarding project and promised to send the interview script by Friday.
 */
export function fillOnboarding(host: Host): void {
  host.nodes = [
    {
      id: project,
      kind: 'project',
      value: {
        name: 'Construct Browser onboarding',
        status: 'Active',
        stage: 'UI prototype',
        summary: 'First-run chat that connects tools and builds the plan.',
      },
      storedAt: ago(2 * 3_600_000 + 600_000),
    },
    {
      id: 'construct:t:project-roadmap',
      kind: 'project',
      value: { name: 'Q1 roadmap', status: 'Planning' },
    },
    {
      id: priya,
      kind: 'person',
      value: {
        name: 'Priya Shah',
        profession: 'Product designer',
        description: 'Designs the onboarding screens.',
      },
    },
    {
      id: 'construct:t:person-mia',
      kind: 'person',
      value: { name: 'Mia', space: 'personal', description: 'Runs on weekends.' },
    },
    { id: 'construct:t:team-design', kind: 'team', value: { name: 'Design' } },
    {
      id: 'construct:t:product-browser',
      kind: 'product',
      value: { name: 'Construct Browser', summary: 'A desktop browser with a personal agent.' },
    },
    {
      id: 'construct:t:c-promise',
      kind: 'commitment',
      owner: project,
      value: { kind: 'promise', text: 'Send the interview script', due: day(2) },
    },
    {
      id: 'construct:t:c-action',
      kind: 'commitment',
      owner: project,
      value: { kind: 'action', text: 'Finish the clickable prototype', due: day(-3) },
    },
    {
      id: 'construct:t:c-done',
      kind: 'commitment',
      owner: project,
      value: { kind: 'action', text: 'Add sign-in to Glasshouse', done: true },
    },
    {
      id: 'construct:t:c-follow',
      kind: 'commitment',
      owner: project,
      value: { kind: 'follow-up', text: 'Ask Tom about the beta build', due: day(20) },
    },
    {
      id: 'construct:t:d-1',
      kind: 'decision',
      owner: project,
      value: { text: 'Keep the reading step under 10 seconds', date: day(-3) },
    },
    {
      id: 'construct:t:q-1',
      kind: 'question',
      owner: project,
      value: { text: 'How long can the first read take?', asked_at: day(-5) },
    },
    {
      id: 'construct:t:m-1',
      kind: 'metric',
      owner: project,
      value: { label: 'Time to first answer', value: '7 min' },
    },
  ];
  host.links = [
    {
      from: priya,
      to: project,
      kind: 'works_on',
      fields: { task: 'Loader screens', since: day(-4) },
    },
    { from: priya, to: 'construct:t:team-design', kind: 'member_of' },
    { from: project, to: 'construct:t:product-browser', kind: 'about' },
  ];
  host.learned = {
    [project]: [
      { tool: 'Claude Code', count: 18 },
      { tool: 'Codex', count: 2 },
      { tool: 'mcp.manage_facts', count: 3 },
    ],
    [priya]: [{ tool: 'the chat', count: 1 }],
  };
}

/**
 * Puts a stand-in agent that answers with `answer` on the agent's socket and runs `check` on a
 * new window, with `host` stopped at the end. The host is not announced: the check does that
 * when it wants the gear to be there.
 */
export async function withHostAndAgent(
  session: Session,
  host: Host,
  answer: (line: string) => string | Promise<string>,
  check: (page: Page, app: ElectronApplication) => Promise<void>,
): Promise<void> {
  try {
    await withStandIn(session, answer, async (page, app) => {
      // The real agent is stopped by now and has taken its connection file with it.
      host.withdraw();
      await check(page, app);
    });
  } finally {
    await host.stop();
  }
}

export const openMemory = (page: Page) => page.getByRole('button', { name: 'Memory', exact: true });

/** The header of a thing's page: the one the Back arrow is in, with the title and what goes with it. */
export const thingHeader = (page: Page) =>
  page.locator('header').filter({ has: page.locator('#memory-back') });
