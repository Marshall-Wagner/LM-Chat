import { useEffect, useRef } from 'react';
import { vaultLock } from './api';
import { packDrafts } from './drafts';
import { pauseQueues } from './queue';

/** Setting with the minutes until the app locks itself. 0 means never. */
export const LOCK_AFTER = 'lock_after';
export const DEFAULT_LOCK_AFTER = 15;
export const LOCK_CHOICES = [5, 10, 15, 30, 60, 0];

/** The same as in vault.rs. */
export const MIN_PASSPHRASE_LEN = 15;
export const PASSPHRASE_HINT = `At least ${MIN_PASSPHRASE_LEN} characters, for example four random words`;
/** Counts characters like the Rust side, where an emoji is one and not two. */
export const longEnough = (passphrase: string) => [...passphrase].length >= MIN_PASSPHRASE_LEN;

const ACTIVITY = ['pointermove', 'pointerdown', 'keydown', 'wheel'];

const PLACE = 'place';

/**
 * Without `force` nothing happens while a reply is being written. The window is loaded
 * again afterwards, so that nothing readable stays in its memory. `place` is where the
 * user will be after unlocking. It must not contain anything private.
 */
export async function lockApp(place: unknown, force: boolean) {
  // Locking stops replies. That must not send the next message.
  const goOn = pauseQueues();
  let isLocked = false;
  try {
    isLocked = await vaultLock(packDrafts(), force);
  } finally {
    if (!isLocked) goOn();
  }
  if (!isLocked) return;
  sessionStorage.setItem(PLACE, JSON.stringify(place));
  window.location.reload();
}

/** The place given to `lockApp`, once. */
export function takePlace() {
  const place = sessionStorage.getItem(PLACE);
  sessionStorage.removeItem(PLACE);
  return place && JSON.parse(place);
}

/** Locks the app when nobody has used it for some minutes. A reply being written counts as use. */
export function useIdleLock(minutes: number, writing: boolean, lock: (force: boolean) => void) {
  const last = useRef(0);
  const now = useRef({ writing, lock });
  useEffect(() => {
    now.current = { writing, lock };
  });

  useEffect(() => {
    if (minutes <= 0) return;
    const used = () => {
      last.current = Date.now();
    };
    used();
    ACTIVITY.forEach((name) => window.addEventListener(name, used, { capture: true, passive: true }));
    // Compares times instead of counting, because timers stand still while the computer sleeps.
    const timer = setInterval(() => {
      if (now.current.writing) used();
      else if (Date.now() - last.current >= minutes * 60_000) now.current.lock(false);
    }, 5000);
    return () => {
      ACTIVITY.forEach((name) => window.removeEventListener(name, used, { capture: true }));
      clearInterval(timer);
    };
  }, [minutes]);
}
