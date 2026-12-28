import { Fragment, ReactNode, memo } from 'react';

type Align = 'center' | 'right' | undefined;

type Block =
  | { kind: 'text'; text: string }
  | { kind: 'quote'; text: string }
  | { kind: 'table'; head: string[]; rows: string[][]; align: Align[] };

/** Shows the text of a message: attached images, quotes (lines starting with "> "), tables and text. */
export default memo(function MessageText({ content, fullWidth = false }: { content: string; fullWidth?: boolean }) {
  return content.split(/(!\[image \d+\]\(data:image\/[^)]+\))/g).map((part, i) => {
    const m = part.match(/^!\[image \d+\]\((data:image\/[^)]+)\)$/);
    if (m) {
      return <img key={i} src={m[1]} alt="attached" style={{ maxWidth: fullWidth ? '100%' : 280, borderRadius: 8, margin: '4px 0', display: 'block' }} />;
    }
    return <Fragment key={i}>{showBlocks(part)}</Fragment>;
  });
});

function showBlocks(text: string): ReactNode {
  return splitBlocks(text).map((block, i) => {
    if (block.kind === 'text') return <span key={i}>{block.text}</span>;
    if (block.kind === 'quote') return <blockquote key={i}>{showBlocks(block.text)}</blockquote>;
    const { head, rows, align } = block;
    // Models sometimes write rows that are longer or shorter than the first one.
    const columns = Array.from({ length: Math.max(head.length, ...rows.map((r) => r.length)) }, (_, c) => c);
    return (
      <div key={i} className="table">
        <table>
          <thead>
            <tr>{columns.map((c) => <th key={c} style={{ textAlign: align[c] }}>{showCell(head[c] ?? '')}</th>)}</tr>
          </thead>
          <tbody>
            {rows.map((row, r) => (
              <tr key={r}>{columns.map((c) => <td key={c} style={{ textAlign: align[c] }}>{showCell(row[c] ?? '')}</td>)}</tr>
            ))}
          </tbody>
        </table>
      </div>
    );
  });
}

const QUOTE = /^>(?: |$)/;

function splitBlocks(content: string): Block[] {
  const lines = content.split(/\r?\n/);
  const blocks: Block[] = [];
  let text: string[] = [];
  const endText = () => {
    if (text.length > 0) blocks.push({ kind: 'text', text: text.join('\n') });
    text = [];
  };

  let fence = ''; // what started the code block we are in; nothing in there is a table or a quote
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    const mark = line.match(/^\s*(`{3,}|~{3,})(.*)$/);
    if (fence) {
      if (mark?.[1].startsWith(fence) && !mark[2].trim()) fence = '';
    } else if (mark && !mark[2].includes('`')) {
      fence = mark[1];
    } else if (QUOTE.test(line)) {
      const quoted: string[] = [];
      while (i < lines.length && QUOTE.test(lines[i])) quoted.push(lines[i++].replace(/^> ?/, ''));
      if (text.length > 0) text.push(''); // keeps an empty line above the quote
      endText();
      blocks.push({ kind: 'quote', text: quoted.join('\n').trimEnd() });
      if (lines[i] === '') i++;
      continue;
    } else if (line.includes('|') && isDivider(lines[i + 1])) {
      const head = splitRow(line);
      const align = splitRow(lines[i + 1]).map((c): Align => (!c.endsWith(':') ? undefined : c.startsWith(':') ? 'center' : 'right'));
      const rows: string[][] = [];
      for (i += 2; lines[i]?.includes('|'); i++) rows.push(splitRow(lines[i]));
      while (text.length > 0 && !text[text.length - 1].trim()) text.pop();
      endText();
      blocks.push({ kind: 'table', head, rows, align });
      while (i < lines.length && !lines[i].trim()) i++;
      continue;
    }
    text.push(line);
    i++;
  }
  endText();
  return blocks;
}

/** The line below the first row of a table, such as |---|:-:|. */
const isDivider = (line = '') => line.includes('|') && splitRow(line).every((cell) => /^:?-+:?$/.test(cell));

/** The cells of a table row. A | after a backslash or inside `code` belongs to the text. */
function splitRow(line: string): string[] {
  const cells = [''];
  for (const [piece] of line.trim().replace(/^\|/, '').matchAll(/\\\||(`+)(?!`).*?(?<!`)\1(?!`)|[^|\\`]+|[^]/g)) {
    if (piece === '|') cells.push('');
    else cells[cells.length - 1] += piece.replace(/\\\|/g, '|');
  }
  if (cells.length > 1 && !cells[cells.length - 1].trim()) cells.pop(); // after the last |
  return cells.map((cell) => cell.trim());
}

const CODE = /(`+)(?!`)(.+?)(?<!`)\1(?!`)/;
const BOLD = /\*\*(?!\s)(.+?)(?<!\s)\*\*(?!\*)/;
const ITALIC = /(?<![\w*])\*(?![\s*])([^*]+)(?<!\s)\*(?![\w*])/;
const STYLED = new RegExp(`${CODE.source}|${BOLD.source}|${ITALIC.source}|<br ?/?>`, 'gi');

/** Code, bold, italic and line breaks, which models often use in tables. */
function showCell(text: string): ReactNode {
  const shown: ReactNode[] = [];
  let end = 0;
  for (const m of text.matchAll(STYLED)) {
    const [all, , code, bold, italic] = m;
    shown.push(text.slice(end, m.index));
    if (code) shown.push(<code key={m.index}>{code}</code>);
    else if (bold) shown.push(<strong key={m.index}>{showCell(bold)}</strong>);
    else if (italic) shown.push(<em key={m.index}>{showCell(italic)}</em>);
    else shown.push(<br key={m.index} />);
    end = m.index + all.length;
  }
  shown.push(text.slice(end));
  return shown;
}
