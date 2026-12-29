/** What was typed but not sent yet, by chat id. The translator has 0, like in its events. */
interface Draft {
  text: string;
  images: string[];
}

const drafts = new Map<number, Draft>();

export const draftOf = (id: number): Draft => drafts.get(id) ?? { text: '', images: [] };

export function keepDraft(id: number, text: string, images: string[] = []) {
  if (text || images.length > 0) drafts.set(id, { text, images });
  else drafts.delete(id);
}

/** All of them as one text, to keep them while the app is locked. */
export const packDrafts = () => (drafts.size > 0 ? JSON.stringify([...drafts]) : '');

export function unpackDrafts(packed: string) {
  if (!packed) return;
  for (const [id, { text, images }] of JSON.parse(packed) as [number, Draft][]) keepDraft(id, text, images);
}
