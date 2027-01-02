import { useSyncExternalStore } from 'react';
import type { Draft } from './drafts';

/** Messages that are sent one after another, each when the reply to the one before is done. */
export interface Queue {
  messages: Draft[];
  /** Nothing is sent until the user says so, after Stop, an error, or locking. */
  paused: boolean;
}

// By chat id. Not part of a component, so that a pause counts right away and not after the next update of the window.
let queues: Readonly<Record<number, Queue>> = {};
const listeners = new Set<() => void>();

function change(id: number, queue: Queue | undefined) {
  const { [id]: _old, ...others } = queues;
  queues = queue && queue.messages.length > 0 ? { ...others, [id]: queue } : others;
  listeners.forEach((tell) => tell());
}

const subscribe = (tell: () => void) => {
  listeners.add(tell);
  return () => {
    listeners.delete(tell);
  };
};

export const useQueues = () => useSyncExternalStore(subscribe, () => queues);

/** The message to send next, if there is one and the queue is not paused. */
export const nextIn = (id: number): Draft | undefined => (queues[id]?.paused ? undefined : queues[id]?.messages[0]);

export const addToQueue = (id: number, message: Draft) =>
  change(id, { messages: [...(queues[id]?.messages ?? []), message], paused: queues[id]?.paused ?? false });

export const takeFromQueue = (id: number, message: Draft) =>
  queues[id] && change(id, { ...queues[id], messages: queues[id].messages.filter((m) => m !== message) });

/** For a message that could not be sent. It is the next one again, but waits for the user. */
export const putBack = (id: number, message: Draft) => change(id, { messages: [message, ...(queues[id]?.messages ?? [])], paused: true });

export const clearQueue = (id: number) => change(id, undefined);

export const setPaused = (id: number, paused: boolean) => queues[id] && change(id, { ...queues[id], paused });

/** Pauses all of them. Returns what undoes that. */
export function pauseQueues() {
  const going = Object.keys(queues).map(Number).filter((id) => !queues[id].paused);
  going.forEach((id) => setPaused(id, true));
  return () => going.forEach((id) => setPaused(id, false));
}

/** For keeping them while the app is locked. */
export const listQueues = (): [number, Draft[]][] => Object.entries(queues).map(([id, queue]) => [Number(id), queue.messages]);

/** After unlocking. They stay paused, so that nothing is sent unasked. */
export const restoreQueues = (saved: [number, Draft[]][]) => saved.forEach(([id, messages]) => change(id, { messages, paused: true }));
