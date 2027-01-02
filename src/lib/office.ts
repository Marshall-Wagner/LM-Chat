// Reads the text of Word, Excel and PowerPoint files. They are ZIP archives with XML files in them.
// Macros are never looked at, and nothing that a file links to is loaded.

import { unzipSync } from 'fflate';
import type { Content } from './files';

/** Unpacked, all XML files together. A small file can unpack to an enormous one. */
const MAX_SIZE = 80 * 1024 * 1024;

/** About one page, in characters */
const PART = 3000;

class Archive {
  private files: Record<string, Uint8Array>;

  constructor(bytes: Uint8Array) {
    let size = 0;
    this.files = unzipSync(bytes, {
      filter: ({ name, originalSize }) => {
        if (!/\.(xml|rels)$/i.test(name)) return false;
        size += originalSize;
        if (size > MAX_SIZE) throw new Error('it is too large');
        return true;
      },
    });
  }

  /** The root of an XML file, or null if there is no such file. */
  xml(path: string): Element | null {
    const bytes = this.files[path];
    if (!bytes) return null;
    const isUtf16 = bytes[0] === 0xff && bytes[1] === 0xfe;
    const text = new TextDecoder(isUtf16 ? 'utf-16le' : 'utf-8').decode(bytes);
    // Office never writes these, and they can make a file expand endlessly.
    if (/<!DOCTYPE/i.test(text.slice(0, 2000))) throw new Error('it is damaged');
    const root = new DOMParser().parseFromString(text, 'application/xml').documentElement;
    if (root.getElementsByTagName('parsererror').length > 0) throw new Error('it is damaged');
    return root;
  }

  /** Which files the one at `path` uses, by their id */
  links(path: string) {
    const at = path.lastIndexOf('/') + 1;
    const links = new Map<string, { type: string; path: string }>();
    for (const link of all(this.xml(`${path.slice(0, at)}_rels/${path.slice(at)}.rels`), 'Relationship')) {
      if (link.getAttribute('TargetMode') === 'External') continue;
      const target = new URL(link.getAttribute('Target') ?? '', `file:///${path}`).pathname.slice(1);
      links.set(link.getAttribute('Id') ?? '', { type: link.getAttribute('Type')?.split('/').pop() ?? '', path: decodeURIComponent(target) });
    }
    return links;
  }

  /** The main file. It doesn't always have the usual name. */
  main() {
    for (const { type, path } of this.links('').values()) if (type === 'officeDocument') return path;
    throw new Error('it is damaged');
  }
}

// Names are compared without their prefix, which differs between programs.
const all = (root: Element | null, name: string) => (root ? [...root.getElementsByTagNameNS('*', name)] : []);
const child = (e: Element | null, name: string) => [...(e?.children ?? [])].find((c) => c.localName === name) ?? null;
/** An attribute with any prefix, such as r:id */
const attribute = (e: Element | null, name: string) => [...(e?.attributes ?? [])].find((a) => a.localName === name)?.value;
const tidy = (text: string) => text.replace(/[ \t]+$/gm, '').replace(/\n{3,}/g, '\n\n').trim();
const inOneLine = (text: string) => text.replace(/\s*\n\s*/g, ' ').trim();
const row = (cells: string[]) => cells.join(' | ').replace(/[ |]+$/, '');

export function readWord(bytes: Uint8Array): Content {
  const archive = new Archive(bytes);
  const main = archive.main();
  const blocks = wordBlocks(child(archive.xml(main), 'body'));
  for (const { type, path } of archive.links(main).values()) {
    const kind = { footnotes: 'footnote', endnotes: 'endnote' }[type];
    if (!kind) continue;
    for (const note of all(archive.xml(path), kind)) {
      // The lines above the notes are in there as well, with a type.
      const text = attribute(note, 'type') ? '' : wordBlocks(note).join(' ').trim();
      if (text) blocks.push(`[${kind} ${attribute(note, 'id')}] ${text}`);
    }
  }
  const pages = [''];
  for (const block of blocks) {
    const last = pages[pages.length - 1];
    if (last && last.length + block.length > PART) pages.push(block);
    else pages[pages.length - 1] = last ? `${last}\n${block}` : block;
  }
  return { unit: 'part', pages: pages.map(tidy) };
}

/** Paragraphs, and tables with one row per line */
function wordBlocks(parent: Element | null): string[] {
  return [...(parent?.children ?? [])].flatMap((e) => {
    switch (e.localName) {
      case 'p': {
        const isItem = !!child(child(e, 'pPr'), 'numPr');
        return [`${isItem ? '- ' : ''}${wordText(e)}`];
      }
      case 'tbl':
        return ['', ...[...e.children].filter((r) => r.localName === 'tr').map((r) => row([...r.children].filter((c) => c.localName === 'tc').map((c) => inOneLine(wordBlocks(c).join('\n'))))), ''];
      case 'sdt':
      case 'sdtContent':
      case 'ins':
      case 'moveTo':
      case 'customXml':
        return wordBlocks(e);
      default:
        return [];
    }
  });
}

function wordText(e: Element): string {
  let text = '';
  for (const c of e.children) {
    switch (c.localName) {
      case 't': text += c.textContent ?? ''; break;
      case 'tab': text += '\t'; break;
      case 'br':
      case 'cr': text += '\n'; break;
      case 'noBreakHyphen': text += '-'; break;
      case 'footnoteReference': text += `[footnote ${attribute(c, 'id')}]`; break;
      case 'endnoteReference': text += `[endnote ${attribute(c, 'id')}]`; break;
      case 'txbxContent': text += `\n${wordBlocks(c).join('\n')}\n`; break;
      // Formatting, deleted text, and the second copy of text boxes for old versions of Word
      case 'pPr':
      case 'rPr':
      case 'del':
      case 'moveFrom':
      case 'Fallback': break;
      default: text += wordText(c);
    }
  }
  return text;
}

export function readPowerPoint(bytes: Uint8Array): Content {
  const archive = new Archive(bytes);
  const main = archive.main();
  const links = archive.links(main);
  const pages: string[] = [];
  const titles: string[] = [];
  for (const id of all(child(archive.xml(main), 'sldIdLst'), 'sldId')) {
    const path = links.get(id.getAttributeNS('http://schemas.openxmlformats.org/officeDocument/2006/relationships', 'id') ?? id.getAttributeNS('http://purl.oclc.org/ooxml/officeDocument/relationships', 'id') ?? '')?.path;
    const slide = path ? archive.xml(path) : null;
    if (!path || !slide) continue;
    const notes = [...archive.links(path).values()].find((l) => l.type === 'notesSlide');
    const said = notes ? tidy(slideBlocks(archive.xml(notes.path), true).join('\n')) : '';
    pages.push(tidy([...slideBlocks(slide), ...(said ? ['', `Notes: ${said}`] : [])].join('\n')));
    titles.push(slide.getAttribute('show') === '0' ? 'hidden' : '');
  }
  return { unit: 'slide', pages, titles };
}

/** With `onlyBody`, just the notes themselves and not the number or header of their page */
function slideBlocks(e: Element | null, onlyBody = false): string[] {
  return [...(e?.children ?? [])].flatMap((c) => {
    switch (c.localName) {
      case 'sp': {
        const place = all(c, 'ph')[0];
        const type = place?.getAttribute('type') ?? '';
        if (onlyBody ? type !== 'body' : ['sldNum', 'dt', 'ftr', 'hdr'].includes(type)) return [];
        const paragraphs = slideParagraphs(child(c, 'txBody'));
        return paragraphs.length > 0 ? [...paragraphs, ''] : [];
      }
      case 'tbl':
        return [...all(c, 'tr').map((r) => row([...r.children].filter((t) => t.localName === 'tc').map((t) => inOneLine(slideParagraphs(child(t, 'txBody')).join('\n'))))), ''];
      case 'Fallback':
        return [];
      default:
        return slideBlocks(c, onlyBody);
    }
  });
}

const slideParagraphs = (body: Element | null) =>
  [...(body?.children ?? [])]
    .filter((p) => p.localName === 'p')
    .map((p) => [...p.children].map((r) => (r.localName === 'br' ? '\n' : all(r, 't').map((t) => t.textContent).join(''))).join(''))
    .filter((text) => text.trim());

export function readExcel(bytes: Uint8Array): Content {
  const archive = new Archive(bytes);
  const main = archive.main();
  const book = archive.xml(main);
  const links = archive.links(main);
  const linked = (type: string) => [...links.values()].filter((l) => l.type === type).map((l) => archive.xml(l.path))[0] ?? null;

  // Most texts are in a list of their own. Help for reading Japanese, in rPh, doesn't belong to them.
  const richText = (e: Element | null) => all(e, 't').filter((t) => t.parentElement?.localName !== 'rPh').map((t) => t.textContent).join('');
  const texts = all(linked('sharedStrings'), 'si').map(richText);
  const styles = linked('styles');
  const own = new Map(all(child(styles, 'numFmts'), 'numFmt').map((f) => [f.getAttribute('numFmtId'), f.getAttribute('formatCode') ?? '']));
  const formats = all(child(styles, 'cellXfs'), 'xf').map((xf) => {
    const id = xf.getAttribute('numFmtId') ?? '0';
    return kindOf(own.get(id) ?? BUILT_IN[id] ?? '');
  });
  const starts1904 = ['1', 'true'].includes(child(book, 'workbookPr')?.getAttribute('date1904') ?? '');

  const valueOf = (cell: Element) => {
    const value = child(cell, 'v')?.textContent ?? '';
    const formula = child(cell, 'f')?.textContent;
    if (!value && formula) return `=${formula}`; // never calculated, because another program wrote the file
    switch (cell.getAttribute('t')) {
      case 's': return texts[Number(value)] ?? '';
      case 'inlineStr': return richText(child(cell, 'is'));
      case 'b': return value === '1' ? 'TRUE' : 'FALSE';
      case 'str':
      case 'd':
      case 'e': return value;
      default: return value === '' ? '' : inFormat(Number(value), formats[Number(cell.getAttribute('s') ?? 0)] ?? '', starts1904);
    }
  };

  const pages: string[] = [];
  const titles: string[] = [];
  for (const sheet of all(child(book, 'sheets'), 'sheet')) {
    const link = links.get(attribute(sheet, 'id') ?? '');
    if (link?.type !== 'worksheet') continue; // some only have a chart
    const rows = all(archive.xml(link.path), 'row').map((r) => {
      const cells: string[] = [];
      for (const cell of r.children) {
        if (cell.localName !== 'c') continue;
        // Empty cells are left out of the file, so the position has to come from the name, such as C7.
        const column = columnOf(cell.getAttribute('r')) ?? cells.length;
        while (cells.length < column) cells.push('');
        cells.push(inOneLine(valueOf(cell)));
      }
      return row(cells);
    });
    pages.push(rows.filter(Boolean).join('\n'));
    titles.push((sheet.getAttribute('name') ?? '') + (['hidden', 'veryHidden'].includes(sheet.getAttribute('state') ?? '') ? ' (hidden)' : ''));
  }
  return { unit: 'sheet', pages, titles };
}

/** 2 for C7. Excel has 16384 columns at most. */
function columnOf(name: string | null) {
  const letters = name?.match(/^[A-Z]{1,3}/)?.[0];
  if (!letters) return null;
  return Math.min([...letters].reduce((n, c) => n * 26 + c.charCodeAt(0) - 64, 0), 16384) - 1;
}

/** Formats that files only mention by their number. Those that depend on the country are all dates. */
const BUILT_IN: Record<string, string> = { 9: '0%', 10: '0.00%', 18: 'h:mm', 19: 'h:mm', 20: 'h:mm', 21: 'h:mm:ss', 22: 'd h:mm', 45: 'mm:ss', 46: '[h]:mm:ss', 47: 'mm:ss' };
for (const n of [14, 15, 16, 17, ...range(27, 36), ...range(50, 58)]) BUILT_IN[n] = 'd';

function range(from: number, to: number) {
  return Array.from({ length: to - from + 1 }, (_, i) => from + i);
}

type Kind = '' | 'percent' | 'date' | 'time' | 'both' | 'duration';

/** What a number means. Excel saves dates as the number of days since 1900. */
function kindOf(format: string): Kind {
  // Only the part for positive numbers, without fixed texts
  const plain = format.replace(/"[^"]*"|\\.|_./g, '').split(';')[0];
  if (/\[(h+|m+|s+)\]/i.test(plain)) return 'duration';
  const code = plain.replace(/\[[^\]]*\]/g, '').replace(/general/gi, '');
  const hasTime = /[hs]/i.test(code);
  const hasDate = /[dy]/i.test(code) || (/m/i.test(code) && !hasTime);
  if (hasDate || hasTime) return hasDate && hasTime ? 'both' : hasDate ? 'date' : 'time';
  return code.includes('%') ? 'percent' : '';
}

function inFormat(value: number, kind: Kind, starts1904: boolean) {
  // Like Excel, which hides that 0.1 + 0.2 is 0.30000000000000004
  const number = (n: number) => String(Number(n.toPrecision(15)));
  if (!Number.isFinite(value)) return '';
  if (kind === '') return number(value);
  if (kind === 'percent') return `${number(value * 100)}%`;
  const two = (n: number) => String(n).padStart(2, '0');
  if (kind === 'duration') {
    const seconds = Math.round(value * 86400);
    return `${Math.floor(seconds / 3600)}:${two(Math.floor(seconds / 60) % 60)}:${two(seconds % 60)}`;
  }
  // Excel believes that there was a 29 February 1900.
  const days = starts1904 ? value + 1462 : value < 60 ? value + 1 : value;
  const at = new Date(Date.UTC(1899, 11, 30) + Math.round(days * 86400) * 1000);
  if (value < 0 || Number.isNaN(at.getTime())) return number(value);
  const text = at.toISOString();
  const time = text.slice(11, text.slice(17, 19) === '00' ? 16 : 19);
  return kind === 'date' ? text.slice(0, 10) : kind === 'time' ? time : `${text.slice(0, 10)} ${time}`;
}
