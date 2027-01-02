import type { Unit } from './documents';

/** The text of a file */
export interface Content {
  unit: Unit;
  /** The text of each page, slide, sheet or part */
  pages: string[];
  titles?: string[];
}

export interface FileContent extends Content {
  /** Of the first pages, as data URLs, if it is a scan and they were asked for */
  pictures: string[];
  isScan: boolean;
}

/** For the dialog that picks files */
export const DOCUMENT_TYPES = '.pdf,.docx,.docm,.xlsx,.xlsm,.csv,.pptx,.pptm';
export const DOCUMENT_NAMES = 'PDF, Word, Excel, PowerPoint and CSV files';

/** How many pages of a PDF can become pictures. Each costs 1000 tokens or more. */
export const MAX_PICTURES = 8;

const MAX_SIZE = 200 * 1024 * 1024;

const endingOf = (file: File) => file.name.toLowerCase().match(/\.([a-z]+)$/)?.[1] ?? '';
export const isPdf = (file: File) => file.type === 'application/pdf' || endingOf(file) === 'pdf';

/** Formats from before 2007, which are something else entirely */
const OLD: Record<string, string> = { doc: 'docx', xls: 'xlsx', ppt: 'pptx' };

export const isDocument = (file: File) => file.type === 'application/pdf' || `${DOCUMENT_TYPES},`.includes(`.${endingOf(file)},`) || endingOf(file) in OLD;

/** `draws` is whether pictures of scanned pages are any use. Errors say what is wrong in words for the user. */
export async function readDocument(file: File, draws: boolean, onProgress: (text: string) => void): Promise<FileContent> {
  const ending = endingOf(file);
  onProgress(`Reading ${file.name}`);
  if (ending in OLD) throw new Error(`${file.name} is in an old format. Open it and save it as .${OLD[ending]}, then attach that.`);
  if (file.size > MAX_SIZE) throw new Error(`${file.name} is larger than 200 MB.`);
  const bytes = new Uint8Array(await file.arrayBuffer());
  // Loaded when they are needed, because they are large.
  if (isPdf(file)) {
    const { readPdf } = await import('./pdf');
    return readPdf(file.name, bytes, draws, (page, count) => onProgress(`Reading ${file.name}, page ${page} of ${count}`));
  }
  const content = ending === 'csv' ? readCsv(bytes) : await readOffice(file.name, ending, bytes);
  if (!content.pages.some(Boolean)) throw new Error(`${file.name} has no text in it.`);
  return { ...content, pictures: [], isScan: false };
}

/** Pages of a PDF as data URLs, for what can only be seen, such as diagrams */
export async function drawPages(file: File, numbers: number[], onProgress: (text: string) => void) {
  onProgress(`Reading ${file.name}`);
  const { drawPdf } = await import('./pdf');
  return drawPdf(file.name, new Uint8Array(await file.arrayBuffer()), numbers, (page) => onProgress(`Making a picture of page ${page}`));
}

async function readOffice(name: string, ending: string, bytes: Uint8Array): Promise<Content> {
  // With a password, they are packed in a file of the old kind.
  if (bytes[0] === 0xd0 && bytes[1] === 0xcf) throw new Error(`${name} is protected with a password. Save a copy without one and attach that.`);
  const office = await import('./office');
  try {
    return (ending.startsWith('doc') ? office.readWord : ending.startsWith('xls') ? office.readExcel : office.readPowerPoint)(bytes);
  } catch (e) {
    throw new Error(`${name} could not be read: ${e instanceof Error ? e.message : String(e)}.`);
  }
}

function readCsv(bytes: Uint8Array): Content {
  const isUtf16 = bytes[0] === 0xff && bytes[1] === 0xfe;
  let text: string;
  try {
    text = new TextDecoder(isUtf16 ? 'utf-16le' : 'utf-8', { fatal: true }).decode(bytes);
  } catch {
    text = new TextDecoder('windows-1252').decode(bytes); // what Excel writes in many countries
  }
  return { unit: 'sheet', pages: [text.replace(/\r\n?/g, '\n').trim()] };
}

/** All of it as plain text, for the translator */
export function plainText({ pages, titles, unit }: Content) {
  return pages
    .map((text, i) => (unit === 'sheet' && pages.length > 1 && text && titles?.[i] ? `${titles[i]}\n${text}` : text))
    .filter(Boolean)
    .join('\n\n');
}
