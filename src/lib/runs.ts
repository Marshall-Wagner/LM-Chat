import { useCallback, useEffect, useRef, useState } from 'react';
import {
  Approval,
  PlainMessage,
  answerApproval,
  listMessages,
  onAgentApproval,
  onAgentDoing,
  onAgentStep,
  onChatChunk,
  onFallback,
  onThinking,
  stopAllReplies,
  stopReply,
} from './api';
import { setPaused } from './queue';

type Toast = (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;

/** A reply that is being written. */
export interface Run {
  since: number;
  /** The message it answers, and how many messages came before that one. */
  request: string;
  before: number;
  text: string;
  /** Busy with something other than writing. */
  working: boolean;
  thinking: boolean;
  doing: string;
  steps: string[];
  approval: Approval | null;
}

/**
 * Keeps track of messages and of replies being written. This lives above the chat
 * view, so a reply goes on when the user looks at something else.
 */
export function useRuns(onToast: Toast) {
  const [runs, setRuns] = useState<Record<number, Run>>({});
  // The same chats as in `runs`, but always up to date.
  const busy = useRef(new Set<number>());
  const isBusy = useCallback((id: number) => busy.current.has(id), []);
  // Only the open chat, to not keep every image in memory.
  const [open, setOpen] = useState<{ id: number; messages: PlainMessage[] } | null>(null);

  useEffect(() => {
    // After a reload of the window nothing here knows about earlier replies.
    stopAllReplies().catch(() => undefined);
    const update = (id: number, change: (run: Run) => Partial<Run>) =>
      setRuns((all) => (all[id] ? { ...all, [id]: { ...all[id], ...change(all[id]) } } : all));
    const listeners = [
      onChatChunk((e) => update(e.conversation_id, (r) => ({ text: r.text + e.delta, working: false }))),
      onThinking((e) => update(e.conversation_id, () => ({ thinking: true, working: true }))),
      onAgentDoing((e) => update(e.conversation_id, () => ({ doing: e.label, thinking: false, working: true }))),
      onAgentStep((e) =>
        update(e.conversation_id, (r) => ({ steps: [...r.steps, e.label], doing: '', thinking: false, working: true }))
      ),
      onAgentApproval((e) => update(e.conversation_id, () => ({ approval: { ...e.question, id: e.id }, working: false }))),
      onFallback((e) => {
        // Drop any partial reply from the provider that failed.
        update(e.conversation_id, () => ({ text: '', thinking: false, working: true }));
        onToast('warn', `Fell back after error from ${e.from}: ${shorten(e.error, 120)}`);
      }),
    ];
    return () => listeners.forEach((l) => l.then((unlisten) => unlisten()));
  }, [onToast]);

  const load = useCallback(
    (id: number) => {
      setOpen({ id, messages: [] });
      listMessages(id)
        .then((messages) => setOpen((o) => (o?.id === id ? { id, messages } : o)))
        .catch((e) => onToast('err', String(e)));
    },
    [onToast]
  );

  /** Read the messages again, after some were added from elsewhere. */
  const refresh = useCallback((id: number) => {
    listMessages(id)
      .then((messages) => setOpen((o) => (o?.id === id ? { id, messages } : o)))
      .catch(() => undefined);
  }, []);

  /** Resolves when the reply is done, to whether the message is part of the chat now. */
  const start = useCallback(
    async (id: number, request: string, before: number, send: () => Promise<void>) => {
      const fresh: Run = {
        since: Date.now(), request, before, text: '', working: true, thinking: false, doing: '', steps: [], approval: null,
      };
      busy.current.add(id);
      setRuns((all) => ({ ...all, [id]: fresh }));
      await send().catch((e) => {
        onToast('err', shorten(String(e), 300));
        setPaused(id, true);
      });
      const messages = await listMessages(id).catch(() => null);
      if (messages) setOpen((o) => (o?.id === id ? { id, messages } : o));
      busy.current.delete(id);
      setRuns(({ [id]: _done, ...rest }) => rest);
      return !messages || messages.length > before;
    },
    [onToast]
  );

  const answer = useCallback(
    (id: number, approval: Approval, choice: 'once' | 'all' | 'no') => {
      setRuns((all) => (all[id] ? { ...all, [id]: { ...all[id], approval: null, working: true, thinking: false } } : all));
      answerApproval(id, approval.id, choice).catch((e) => onToast('err', String(e)));
    },
    [onToast]
  );

  /** Stops the reply, and the queue as well. */
  const stop = useCallback(
    (id: number) => {
      setPaused(id, true);
      stopReply(id).catch((e) => onToast('err', String(e)));
    },
    [onToast]
  );

  return { runs, isBusy, messages: open?.messages ?? [], load, refresh, start, stop, answer };
}

function shorten(s: string, n: number) {
  return s.length > n ? s.slice(0, n) + '…' : s;
}
