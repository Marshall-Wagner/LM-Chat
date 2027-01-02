import { Counts } from './api';

const WORDS: [keyof Counts, string, string][] = [
  ['chats', 'chat', 'chats'],
  ['messages', 'message', 'messages'],
  ['translations', 'translation', 'translations'],
  ['personas', 'assistant', 'assistants'],
  ['servers', 'server', 'servers'],
  ['deleted', 'deleted', 'deleted'],
];

/** As in "2 chats, 1 message". Empty if there is nothing. */
export function listCounts(counts: Counts) {
  return WORDS.filter(([key]) => counts[key] > 0)
    .map(([key, one, more]) => `${counts[key].toLocaleString()} ${counts[key] === 1 ? one : more}`)
    .join(', ');
}
