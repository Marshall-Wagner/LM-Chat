// Reads PDF files with pdf.js. That happens in the window and not in the Rust part, so a damaged
// or malicious file can't do more than a web page could. Scripts in PDFs never run.

import * as pdfjs from 'pdfjs-dist/legacy/build/pdf.mjs';
import workerUrl from 'pdfjs-dist/legacy/build/pdf.worker.min.mjs?url';
import type { PDFPageProxy } from 'pdfjs-dist';
import type { FileContent } from './files';

/** How many pages of a scan become pictures. Each costs about 1000 tokens. */
const MAX_PICTURES = 8;
/** Longer side of these pictures, in pixels. Enough to read small print. */
const PICTURE_SIZE = 1600;

/** With less text than this per page it is most likely a scan. Some apps add a line of their own to those. */
const SCAN = 40;

/** `draws` is whether pictures of the pages are any use. `onPage` is called before each page. */
export async function readPdf(name: string, data: Uint8Array, draws: boolean, onPage: (page: number, count: number) => void): Promise<FileContent> {
  pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;
  const folder = (part: string) => new URL(`pdf/${part}/`, document.baseURI).href;
  const loading = pdfjs.getDocument({
    data,
    // See pdfFiles in vite.config.ts.
    cMapUrl: folder('cmaps'),
    cMapPacked: true,
    wasmUrl: folder('wasm'),
    useWasm: false, // the window doesn't allow it
    verbosity: pdfjs.VerbosityLevel.ERRORS,
  });
  try {
    const pdf = await loading.promise;
    const pages: string[] = [];
    for (let n = 1; n <= pdf.numPages; n++) {
      onPage(n, pdf.numPages);
      const page = await pdf.getPage(n);
      pages.push(await textOf(page));
      page.cleanup();
    }
    const isScan = pages.reduce((sum, text) => sum + text.length, 0) < SCAN * pages.length;
    const pictures: string[] = [];
    for (let n = 1; isScan && draws && n <= Math.min(pages.length, MAX_PICTURES); n++) pictures.push(await draw(await pdf.getPage(n)));
    return { unit: 'page', pages, pictures, isScan };
  } catch (e) {
    const kind = e instanceof Error ? e.name : '';
    if (kind === 'PasswordException') throw new Error(`${name} is protected with a password. Save a copy without one and attach that.`);
    if (kind === 'InvalidPDFException') throw new Error(`${name} is damaged or not a PDF.`);
    throw new Error(`${name} could not be read: ${e instanceof Error ? e.message : String(e)}`);
  } finally {
    loading.destroy().catch(() => undefined);
  }
}

async function textOf(page: PDFPageProxy) {
  const { items } = await page.getTextContent();
  return items
    .map((item) => ('str' in item ? item.str + (item.hasEOL ? '\n' : '') : ''))
    .join('')
    .replace(/[\x00-\x08\x0b-\x1f\x7f\u00ad]/g, '') // also hyphens that are only for line breaks
    .replace(/[ \t]+$/gm, '')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

async function draw(page: PDFPageProxy) {
  const { width, height } = page.getViewport({ scale: 1 });
  const viewport = page.getViewport({ scale: PICTURE_SIZE / Math.max(width, height) });
  const canvas = document.createElement('canvas');
  canvas.width = Math.ceil(viewport.width);
  canvas.height = Math.ceil(viewport.height);
  await page.render({ canvas, viewport, background: '#fff' }).promise;
  const url = canvas.toDataURL('image/jpeg', 0.85);
  // Gives the memory back right away.
  canvas.width = canvas.height = 0;
  page.cleanup();
  return url;
}
