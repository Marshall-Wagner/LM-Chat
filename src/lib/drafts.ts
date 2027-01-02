import { Doc } from './documents';
import { listQueues, restoreQueues } from './queue';

/** What was typed but not sent yet, by chat id. The translator has 0, like in its events. */
export interface Draft {
  text: string;
  images: string[];
  documents: Doc[];
}

const drafts = new Map<number, Draft>();

export const draftOf = (id: number): Draft => drafts.get(id) ?? { text: '', images: [], documents: [] };

export function keepDraft(id: number, text: string, images: string[] = [], documents: Doc[] = []) {
  if (text || images.length + documents.length > 0) drafts.set(id, { text, images, documents });
  else drafts.delete(id);
}

/** All of them and the queued messages as one text, to keep them while the app is locked. Files can't be part of that. */
export function packDrafts() {
  const queued = listQueues();
  if (drafts.size + queued.length === 0) return '';
  return JSON.stringify({ drafts: [...drafts], queued }, (_, value) => (value instanceof File ? undefined : value));
}

export function unpackDrafts(packed: string) {
  if (!packed) return;
  const saved = JSON.parse(packed);
  // Version 0.2.0 only had the drafts.
  const { drafts, queued } = (Array.isArray(saved) ? { drafts: saved, queued: [] } : saved) as { drafts: [number, Draft][]; queued: [number, Draft[]][] };
  for (const [id, { text, images, documents }] of drafts) keepDraft(id, text, images, documents);
  restoreQueues(queued);
}
