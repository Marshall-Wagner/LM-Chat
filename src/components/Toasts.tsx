import { useCallback, useRef, useState } from 'react';

export type ToastKind = 'info' | 'ok' | 'warn' | 'err';

export interface Toast {
  id: number;
  kind: ToastKind;
  text: string;
}

export function useToasts() {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const nextId = useRef(1);

  const push = useCallback((kind: ToastKind, text: string, ttlMs = 6000) => {
    const id = nextId.current++;
    setToasts((t) => [...t, { id, kind, text }]);
    if (ttlMs > 0) {
      setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), ttlMs);
    }
    return id;
  }, []);

  const dismiss = useCallback((id: number) => {
    setToasts((t) => t.filter((x) => x.id !== id));
  }, []);

  return { toasts, push, dismiss };
}

export function ToastStack({ toasts, onDismiss }: { toasts: Toast[]; onDismiss: (id: number) => void }) {
  return (
    <div className="toast-stack">
      {toasts.map((t) => (
        <div key={t.id} className={`toast ${t.kind}`} onClick={() => onDismiss(t.id)}>
          {t.text}
        </div>
      ))}
    </div>
  );
}
