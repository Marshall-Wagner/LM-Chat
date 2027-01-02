import { estimateTokens } from './defaults';

/** What a document consists of. Word files have no fixed pages, so they are cut into parts of about one. */
export type Unit = 'page' | 'slide' | 'sheet' | 'part';

/** A document that is attached but not sent yet */
export interface Doc {
  name: string;
  unit: Unit;
  /** The text of each page, slide, sheet or part */
  pages: string[];
  /** Names of the sheets, or "hidden" */
  titles?: string[];
  /** Which pages to send, as typed, such as "1-5, 8" */
  chosen: string;
  /** PDFs only, to send pages as pictures. Gone after LM Chat was locked. */
  file?: File;
}

/**
 * Sent documents are kept in the text of the message, so models, backups and the Android app
 * need nothing special for them. Documents.kt reads them as well.
 */
const DOCUMENT = /<document name="([^"\n]*)" (page|slide|sheet|part)s="([^"\n]*)">\n([\s\S]*?)\n<\/document>/;

interface SentDocument {
  name: string;
  /** Like "pages 1-5 of 12" */
  pages: string;
  text: string;
}

/** Separates a message into its documents and everything else. */
export function splitDocuments(content: string) {
  // With groups, split also returns what they matched.
  const parts = content.split(DOCUMENT);
  return parts.flatMap<string | SentDocument>((part, i) => {
    if (i % 5 === 0) return part.trim() ? [part.trim()] : [];
    if (i % 5 > 1) return [];
    const [unit, pages, text] = parts.slice(i + 1, i + 4);
    return [{ name: part, pages: pages === '1 of 1' ? `1 ${unit}` : `${/^\d+ of/.test(pages) ? unit : `${unit}s`} ${pages}`, text }];
  });
}

/** The numbers of the chosen pages. Null if it can't be understood or there are no such pages. */
export function chosenPages({ chosen, pages }: Doc): number[] | null {
  const numbers = new Set<number>();
  for (const part of chosen.split(',')) {
    const [, from, to = from] = part.trim().match(/^(\d{1,6})(?:\s*[-\u2013]\s*(\d{1,6}))?$/) ?? [];
    if (!from || +from < 1 || +from > +to || +to > pages.length) return null;
    for (let n = +from; n <= +to; n++) numbers.add(n);
  }
  return [...numbers].sort((a, b) => a - b);
}

/** Like "1-5, 8" */
function listPages(numbers: number[]) {
  const ranges: [number, number][] = [];
  for (const n of numbers) {
    const last = ranges[ranges.length - 1];
    if (last && last[1] === n - 1) last[1] = n;
    else ranges.push([n, n]);
  }
  return ranges.map(([from, to]) => (from === to ? `${from}` : `${from}-${to}`)).join(', ');
}

/** Less than this is not worth sending, in tokens. */
const SMALL = 200;

/**
 * Writes a document for a message, with as much of the chosen pages as fits into `room` tokens.
 * Null if the choice makes no sense.
 */
export function writeDocument(doc: Doc, room: number) {
  const wanted = chosenPages(doc);
  if (!wanted) return null;
  const sent: number[] = [];
  const texts: string[] = [];
  let tokens = 40; // around the text
  let isWhole = true;
  for (const n of wanted) {
    const title = doc.titles?.[n - 1];
    const heading = `[${doc.unit[0].toUpperCase()}${doc.unit.slice(1)} ${n}${title ? `: ${title}` : ''}]\n`;
    // Without the space, the text could end the document early.
    const text = heading + (doc.pages[n - 1].replace(/<(?=\/?document\b)/gi, '< ') || '(no text here)');
    const size = estimateTokens(text) + 1;
    if (tokens + size > room) {
      isWhole = false;
      const left = room - tokens - 20;
      if (left >= SMALL) {
        sent.push(n);
        texts.push(`${text.slice(0, Math.floor((text.length * left) / size))}\n[The rest of this ${doc.unit} is left out]`);
        tokens = room;
      }
      break;
    }
    sent.push(n);
    texts.push(text);
    tokens += size;
  }
  if (sent.length === 0) return { text: '', tokens: 0, last: 0, isWhole: false };
  const name = doc.name.replace(/["<>\s]+/g, ' ').trim();
  return {
    text: `<document name="${name}" ${doc.unit}s="${listPages(sent)} of ${doc.pages.length}">\n${texts.join('\n\n')}\n</document>`,
    tokens,
    /** The last page that is sent, maybe only its beginning. 0 if nothing fits. */
    last: sent[sent.length - 1],
    isWhole,
  };
}

/** Writes several documents, which share the room. Null for those with a wrong choice of pages. */
export function writeDocuments(docs: Doc[], room: number) {
  return docs.map((doc) => {
    const written = writeDocument(doc, room);
    room = Math.max(0, room - (written?.tokens ?? 0));
    return written;
  });
}
