import { readdirSync } from 'node:fs';
import type { Node } from 'typescript/ast';
import * as ts from 'typescript/ast/is';
import { API } from 'typescript/sync';
import { afterAll, expect, it } from 'vitest';
import { readMethods } from '../src/ui/queries/bridge';

// The parser runs in a process of its own, one for all the files.
const compiler = new API();
afterAll(() => {
  compiler.close();
});

function scan(file: string, visit: (node: Node) => void) {
  using parsed = compiler.createSourceFileFromFile(file);
  function walk(node: Node) {
    visit(node);
    node.forEachChild(walk);
  }
  walk(parsed.sourceFile);
}

it('accounts for each preload invocation and subscription and keeps raw IPC behind the adapter', () => {
  const invocations = new Set<string>();
  const notifications = new Set<string>();
  scan('src/preload.ts', (node) => {
    if (
      !ts.isVariableDeclaration(node) ||
      node.name.getText() !== 'api' ||
      !node.initializer ||
      !ts.isObjectLiteralExpression(node.initializer)
    )
      return;
    for (const member of node.initializer.properties) {
      if (!ts.isPropertyAssignment(member)) throw new Error('Classify the new preload member');
      const target = member.initializer.getText().includes('ipcRenderer.invoke')
        ? invocations
        : notifications;
      target.add(member.name.getText());
    }
  });
  const queries = new Set<string>();
  const mutations = new Set<string>();
  const listeners = new Set<string>();
  const files = [
    'src/renderer.tsx',
    ...readdirSync('src/ui', { recursive: true, encoding: 'utf8' })
      .filter((file) => /\.tsx?$/.test(file))
      .map((file) => 'src/ui/' + file),
  ];
  for (const file of files) {
    if (file === 'src/ui/queries/bridge.ts') continue;
    scan(file, (node) => {
      if (ts.isIdentifier(node) && node.text === 'constructAgent')
        throw new Error('Use the typed Query adapter in ' + file);
      if (!ts.isPropertyAccessExpression(node)) return;
      const owner = node.expression.getText();
      if (owner === 'reads()') {
        const query = ts.findAncestor(
          node,
          (parent) =>
            (ts.isPropertyAssignment(parent) && parent.name.getText() === 'queryFn') ||
            (ts.isCallExpression(parent) &&
              ['useNativeView', 'useSnapshot'].includes(parent.expression.getText())),
        );
        if (!query) throw new Error('Read outside Query in ' + file + ': ' + node.name.text);
        queries.add(node.name.text);
      }
      if (owner === 'events()') listeners.add(node.name.text);
      if (owner === 'actions()' || owner === 'api') {
        expect(file).toMatch(/^src\/ui\/queries\//);
        if (
          !file.endsWith('/commands.ts') &&
          !ts.findAncestor(
            node,
            (parent) => ts.isPropertyAssignment(parent) && parent.name.getText() === 'mutationFn',
          )
        )
          throw new Error('Command outside mutation in ' + file + ': ' + node.name.text);
        mutations.add(node.name.text);
      }
    });
  }
  expect(queries).toEqual(new Set(readMethods));
  expect(new Set([...queries, ...mutations])).toEqual(invocations);
  expect([...mutations].filter((name) => queries.has(name))).toEqual(['memoryVault']);
  expect(listeners).toEqual(notifications);
});
