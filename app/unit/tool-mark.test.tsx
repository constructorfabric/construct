import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { ToolMark } from '../src/ui/ToolMark';

const mark = (tool: string): string => renderToStaticMarkup(<ToolMark tool={tool} />);

describe('the mark of a tool', () => {
  it('is its own letters and colour, by its key or by its name', () => {
    expect(mark('claude-code')).toContain('CC');
    expect(mark('claude-code')).toContain('#d97757');
    expect(mark('Claude Code')).toBe(mark('claude-code'));
    expect(mark('ChatGPT')).toBe(mark('chatgpt'));
  });

  it('is the first letter of a tool the app has no mark for', () => {
    expect(mark('Zulip')).toMatch(/>Z</);
    expect(mark('zulip')).toMatch(/>Z</);
  });

  it('is an icon for the source that stands for all AI tools', () => {
    expect(mark('mcp.manage_facts')).toContain('<svg');
  });

  it('is hidden from a screen reader: the name is beside it', () => {
    expect(mark('Zulip')).toContain('aria-hidden="true"');
  });
});
