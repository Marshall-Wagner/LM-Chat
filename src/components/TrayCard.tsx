import { useEffect, useState } from 'react';
import { getSetting, traySetOn } from '../lib/api';

interface Props {
  encrypted: boolean;
  onToast: (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
}

/** Only for Windows. On Linux, not every desktop can show such an icon. */
export default function TrayCard({ encrypted, onToast }: Props) {
  const [on, setOn] = useState<boolean | null>(null);
  useEffect(() => {
    getSetting('tray').then((v) => setOn(v !== '0')).catch((e) => onToast('err', String(e)));
  }, [onToast]);

  const change = async (next: boolean) => {
    setOn(next);
    try {
      await traySetOn(next);
    } catch (e) {
      setOn(!next);
      onToast('err', String(e));
    }
  };

  if (on === null) return null;

  return (
    <div className="card">
      <h3>System tray</h3>
      <p style={{ color: 'var(--muted)', marginTop: 0 }}>
        Click the icon next to the clock to open LM Chat. Right-click it to start a new chat, to translate something, or
        to quit. If you don't see the icon, click the arrow there. You can drag it out next to the clock.
      </p>
      <label className="check" style={{ marginBottom: 0 }}>
        <input type="checkbox" checked={on} onChange={(e) => change(e.target.checked)} />
        Keep LM Chat in the system tray when the window is closed
      </label>
      {on && encrypted && (
        <p className="hint" style={{ marginBottom: 0 }}>
          Closing the window doesn't lock LM Chat then. It locks after the time set below, or when you click Lock.
        </p>
      )}
    </div>
  );
}
