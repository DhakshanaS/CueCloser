import { describe, expect, it } from 'vitest';
import { renderAssistantMarkdown } from './markdown';

describe('renderAssistantMarkdown', () => {
  it('renders fenced code blocks and preserves index metadata without executing dollar math inside code', () => {
    const md = [
      'Complexity is $O(n \\log n)$.',
      '',
      '```bash',
      'echo "$HOME"',
      '```',
    ].join('\n');

    const res = renderAssistantMarkdown(md);
    expect(res.codeBlocks).toHaveLength(1);
    expect(res.codeBlocks[0]).toEqual({ language: 'bash', code: 'echo "$HOME"' });
    expect(res.html).toContain('katex');
    expect(res.html).toContain('$HOME');
    expect(res.html).toContain('data-action="copy-code"');
    expect(res.html).not.toContain('type-code');
  });

  it('escapes raw HTML tags and refuses to emit unsafe javascript anchors', () => {
    const md = '<script>alert(1)</script>\n\n[click](javascript:alert(1)) [safe](https://opencluely.dev)';
    const res = renderAssistantMarkdown(md);
    expect(res.html).not.toContain('<script>');
    expect(res.html).toContain('&lt;script&gt;');
    expect(res.html).not.toContain('href="javascript:');
    expect(res.html).toContain('href="https://opencluely.dev"');
  });

  it('escapes raw HTML inside link labels so an answer cannot plant buttons', () => {
    const planted =
      '<button type="button" data-action="copy-code" data-code-index="0" class="fixed inset-0 opacity-0">x</button>';
    const md = [
      `[${planted}](https://opencluely.dev)`,
      `[${planted}](javascript:alert(1))`,
      '[**bold** and `code`](https://opencluely.dev/docs)',
      '<https://opencluely.dev/auto?a=1&b=2>',
    ].join('\n\n');
    const res = renderAssistantMarkdown(md);
    expect(res.html).not.toContain('<button');
    expect(res.html).not.toContain('data-action="copy-code"');
    expect(res.html).toContain('&lt;button');
    expect(res.html).toContain('<a href="https://opencluely.dev"');
    expect(res.html).toContain('<strong>bold</strong> and <code>code</code></a>');
    expect(res.html).toContain('>https://opencluely.dev/auto?a=1&amp;b=2</a>');
  });

  it('does not corrupt surrounding HTML when LaTeX contains replacement pattern tokens like $& or $1', () => {
    const md = 'Before $\\text{val} = \\$& + \\$1$ After';
    const res = renderAssistantMarkdown(md);
    expect(res.html).toContain('Before');
    expect(res.html).toContain('After');
    expect(res.html).not.toContain('OPENCLUELY_MATH_TOKEN_');
    expect(res.html.match(/Before/g)?.length).toBe(1);
  });
});
