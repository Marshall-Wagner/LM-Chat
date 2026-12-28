// Splits the text of a message into parts that are shown differently.

/**
 * reply: written by a model, with all formatting.
 * typed: written by the user. Shown as it is, except for code blocks, tables and quotes.
 * plain: what an agent did. Shown as it is, with the output of commands as quotes.
 */
export type Style = 'reply' | 'typed' | 'plain';

type Align = 'center' | 'right' | undefined;

export type Block =
  | { kind: 'text'; text: string }
  | { kind: 'quote'; text: string }
  | { kind: 'code'; text: string; language: string }
  | { kind: 'heading'; text: string; level: number }
  | { kind: 'rule' }
  | { kind: 'list'; ordered: boolean; start: number; items: Item[] }
  | { kind: 'table'; head: string[]; rows: string[][]; align: Align[] };

interface Item {
  text: string;
  /** Set for items with a box to tick. */
  done?: boolean;
}

/** Looks for one kind of block at a line. `next` is the first line after it. */
type Reader = (lines: string[], at: number) => { block: Block; next: number } | undefined;

export function splitBlocks(content: string, style: Style): Block[] {
  const lines = content.split(/\r?\n/);
  const blocks: Block[] = [];
  let text: string[] = [];
  let i = 0;
  while (i < lines.length) {
    const found = firstFound(READERS[style], lines, i);
    if (!found) {
      text.push(lines[i++]);
      continue;
    }
    // The stylesheet sets the space around blocks, so empty lines there are left out.
    while (text.length > 0 && isBlank(text[text.length - 1])) text.pop();
    if (text.length > 0) blocks.push({ kind: 'text', text: text.join('\n') });
    text = [];
    blocks.push(found.block);
    i = found.next;
    while (i < lines.length && isBlank(lines[i])) i++;
  }
  if (text.length > 0) blocks.push({ kind: 'text', text: text.join('\n') });
  return blocks;
}

function firstFound(readers: Reader[], lines: string[], at: number) {
  for (const read of readers) {
    const found = read(lines, at);
    if (found) return found;
  }
}

const isBlank = (line: string) => !line.trim();

const FENCE = /^\s*(`{3,}|~{3,})([^`]*)$/;

/** The line that ends a code block, or the number of lines if nothing does. */
function endOfCode(lines: string[], at: number, mark: string) {
  let end = at + 1;
  while (end < lines.length) {
    const line = lines[end].trim();
    if (line.startsWith(mark) && /^(?:`+|~+)$/.test(line)) break;
    end++;
  }
  return end;
}

const readCode: Reader = (lines, at) => {
  const fence = lines[at].match(FENCE);
  if (!fence) return;
  const end = endOfCode(lines, at, fence[1]);
  const code = outdentCode(lines.slice(at + 1, end), indentOf(lines[at]));
  return { block: { kind: 'code', text: code.join('\n'), language: fence[2].trim() }, next: end + 1 };
};

const QUOTE = /^>(?: |$)/;

const readQuote: Reader = (lines, at) => {
  let next = at;
  while (next < lines.length && QUOTE.test(lines[next])) next++;
  if (next === at) return;
  const text = lines.slice(at, next).map((line) => line.replace(/^> ?/, '')).join('\n').trimEnd();
  return { block: { kind: 'quote', text }, next };
};

const readHeading: Reader = (lines, at) => {
  const m = lines[at].match(/^ {0,3}(#{1,6})[ \t]+(.+)$/);
  const text = m?.[2].trim().replace(/[ \t]#+$/, '').trim();
  return m && text ? { block: { kind: 'heading', text, level: m[1].length }, next: at + 1 } : undefined;
};

/** A line across, such as --- or * * *. PowerShell's "----  -----" below column names is not one. */
const isRule = (line: string) => /^([-*_])(?:\1{2,}|(?: \1){2,})$/.test(line.trim());

const readRule: Reader = (lines, at) => (isRule(lines[at]) ? { block: { kind: 'rule' }, next: at + 1 } : undefined);

const ITEM = /^([ \t]*)([-*+]|\d{1,9}[.)])(?:([ \t]+)(.*))?$/;

const readList: Reader = (lines, at) => {
  const base = indentOf(lines[at]);
  const number = parseInt(lines[at], 10);
  const ordered = !Number.isNaN(number);
  // Models indent by 2, 3 or 4 spaces, whatever the length of the number or dash.
  const isInside = (line: string) => indentOf(line) >= base + 2;
  const items: Item[] = [];
  let next = at;
  let i = at;
  while (i < lines.length) {
    const m = lines[i].match(ITEM);
    if (!m || isRule(lines[i]) || isInside(lines[i]) || /\d/.test(m[2]) !== ordered) break;
    const [, , mark, space = ' ', first = ''] = m;

    // Everything below that belongs to the item, and how far all of it is indented.
    let indent = base + mark.length + Math.min(space.length, 4);
    let end = i + 1;
    let fence = first.match(FENCE);
    if (fence) end = afterCode(lines, i, fence[1]);
    while (end < lines.length) {
      let line = end;
      while (line < lines.length && isBlank(lines[line])) line++;
      if (line === lines.length || !isInside(lines[line])) break;
      indent = Math.min(indent, indentOf(lines[line]));
      fence = lines[line].match(FENCE);
      end = fence ? afterCode(lines, line, fence[1]) : line + 1;
    }

    const text = outdentAll([first, ...lines.slice(i + 1, end)], indent).join('\n');
    const box = text.match(/^\[([ xX])\][ \t]+/);
    items.push(box ? { text: text.slice(box[0].length), done: box[1] !== ' ' } : { text });
    next = i = end;
    while (i < lines.length && isBlank(lines[i])) i++;
  }
  return items.length > 0 ? { block: { kind: 'list', ordered, start: ordered ? number : 1, items }, next } : undefined;
};

/** The first line after a code block. If it has no end (yet), only its first line counts. */
function afterCode(lines: string[], at: number, mark: string) {
  const end = endOfCode(lines, at, mark);
  return end < lines.length ? end + 1 : at + 1;
}

const leadingSpace = (line: string) => line.slice(0, line.length - line.trimStart().length).replace(/\t/g, '    ');
const indentOf = (line: string) => leadingSpace(line).length;
const outdent = (line: string, by: number) => (by > 0 ? leadingSpace(line).slice(by) + line.trimStart() : line);

/** Takes the same away from every line, because in code the difference between them matters. */
function outdentCode(code: string[], by: number) {
  const same = code.reduce((least, line) => (isBlank(line) ? least : Math.min(least, indentOf(line))), by);
  return code.map((line) => outdent(line, same));
}

function outdentAll(lines: string[], by: number) {
  const all: string[] = [];
  for (let i = 0; i < lines.length; i++) {
    all.push(outdent(lines[i], by));
    const fence = lines[i].match(FENCE);
    const end = fence ? afterCode(lines, i, fence[1]) - 1 : i;
    if (end > i) {
      for (const line of outdentCode(lines.slice(i + 1, end), by)) all.push(line);
      all.push(outdent(lines[end], by));
      i = end;
    }
  }
  return all;
}

const readTable: Reader = (lines, at) => {
  if (!lines[at].includes('|') || !isDivider(lines[at + 1])) return;
  const align = splitRow(lines[at + 1]).map((c): Align => (!c.endsWith(':') ? undefined : c.startsWith(':') ? 'center' : 'right'));
  let next = at + 2;
  while (lines[next]?.includes('|')) next++;
  return { block: { kind: 'table', head: splitRow(lines[at]), rows: lines.slice(at + 2, next).map(splitRow), align }, next };
};

/** The line below the first row of a table, such as |---|:-:|. */
const isDivider = (line = '') => line.includes('|') && splitRow(line).every((cell) => /^:?-+:?$/.test(cell));

/** The cells of a table row. A | after a backslash or inside `code` belongs to the text. */
function splitRow(line: string): string[] {
  const cells = [''];
  for (const [piece] of line.trim().replace(/^\|/, '').matchAll(/\\\||(?<!`)(`+)(?!`).*?(?<!`)\1(?!`)|[^|\\`]+|[^]/g)) {
    if (piece === '|') cells.push('');
    else cells[cells.length - 1] += piece.replace(/\\\|/g, '|');
  }
  if (cells.length > 1 && !cells[cells.length - 1].trim()) cells.pop(); // after the last |
  return cells.map((cell) => cell.trim());
}

const READERS: Record<Style, Reader[]> = {
  reply: [readCode, readQuote, readTable, readHeading, readRule, readList],
  typed: [readCode, readQuote, readTable],
  plain: [readQuote],
};

// Formatting inside a line. Stars and underscores also turn up in file names, sums and
// code, so they only count at the edges of words, and not in src/*.ts or src/**/a.ts.
export const INLINE = new RegExp(
  [
    /(?<![`\\])(?<ticks>`+)(?!`)(?<code>.{1,1000}?)(?<!`)\k<ticks>(?!`)/,
    /(?<![\w:\\])\\(?<escaped>[*_#`~|$>])/, // not in C:\_folder
    // Not with invisible characters, which can make an address look like another one.
    /!?\[(?<label>(?:[^[\]\n]|\[[^[\]\n]*\])*)\]\((?<address>(?:https?:\/\/|mailto:)[^\s()\u200b-\u206f]+(?:\([^\s()\u200b-\u206f]*\)[^\s()\u200b-\u206f]*)*)(?: "[^"\n]*")?\)/,
    /(?<![\w*\\])\*\*(?![\s/])(?<bold>.{1,1000}?)(?<!\s)\*\*(?![*\d])/,
    /(?<![\w\\])__(?!\s|[a-z\d_]+__|[A-Z\d_]+__)(?<bold2>.{1,1000}?)(?<!\s)__(?!\w)/, // not __init__
    /(?<![~\\])~~(?![\s~])(?<struck>.{1,1000}?)(?<!\s)~~(?!~)/,
    /(?<![\w*\\])\*(?![\s*./])(?<italic>[^*\n]+)(?<!\s)\*(?![\w*])/,
    /(?<![\w\\])_(?![\s_])(?<italic2>[^_\n]+)(?<!\s)_(?!\w)/,
    /(?<url>https?:\/\/[!#-)+-;=?-_a-~]+)/, // up to a space, a quotation mark, * or a letter such as é or 中
    /<[bB][rR] ?\/?>/,
  ].map((r) => r.source).join('|'),
  'g'
);

/** Whether this leads to a website, and to the one it seems to: a@b.example is b.example. */
export function isWebAddress(address: string) {
  try {
    const { protocol, username, password } = new URL(address);
    return /^https?:$/.test(protocol) && !username && !password;
  } catch {
    return false;
  }
}

/** The length of the address at the start of a text, without what belongs to the sentence: "(see https://a.b)." */
export function endOfAddress(text: string) {
  const open = { ')': 0, ']': 0 };
  let end = 0;
  for (; end < text.length; end++) {
    const c = text[end];
    if (c === '(') open[')']++;
    else if (c === '[') open[']']++;
    else if ((c === ')' || c === ']') && --open[c] < 0) break;
  }
  while (end > 0 && ".,;:!?'|".includes(text[end - 1])) end--;
  return end;
}
