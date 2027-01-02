import { Doc } from './documents';

/** What was typed but not sent yet, by chat id. The translator has 0, like in its events. */
interface Draft {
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

/** All of them as one text, to keep them while the app is locked. Files can't be part of that. */
export const packDrafts = () => (drafts.size > 0 ? JSON.stringify([...drafts], (_, value) => (value instanceof File ? undefined : value)) : '');

export function unpackDrafts(packed: string) {
  if (!packed) return;
  for (const [id, { text, images, documents }] of JSON.parse(packed) as [number, Draft][]) keepDraft(id, text, images, documents);
}
