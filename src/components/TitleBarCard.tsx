import { useEffect, useRef, useState } from 'react';
import { getSetting, titleBarSet } from '../lib/api';

/** What title_bar.rs understands. */
const COLORS = [
  { value: '', label: 'Same as LM Chat' },
  { value: '#1b2a4e', label: 'Dark blue' },
  { value: '#000000', label: 'Black' },
  { value: 'windows', label: 'Same as other windows' },
];
const OWN = 'own';

/** Only for Windows. On Linux, the desktop draws the title bar. */
export default function TitleBarCard({ onToast }: { onToast: (kind: 'err', text: string) => void }) {
  const [color, setColor] = useState<string | null>(null);
  const [isOwn, setIsOwn] = useState(false);
  const timer = useRef<number>(undefined);

  useEffect(() => {
    getSetting('title_bar')
      .then((saved) => {
        setColor(saved ?? '');
        setIsOwn(!COLORS.some((c) => c.value === (saved ?? '')));
      })
      .catch((e) => onToast('err', String(e)));
  }, [onToast]);

  const change = (next: string) => {
    setColor(next);
    // While a color is being picked there are many of them.
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => titleBarSet(next).catch((e) => onToast('err', String(e))), 100);
  };

  const choose = (value: string) => {
    setIsOwn(value === OWN);
    if (value !== OWN) change(value);
    else if (!color?.startsWith('#')) change(COLORS[1].value); // something to start with
  };

  if (color === null) return null;

  return (
    <div className="card">
      <h3>Title bar</h3>
      <div className="form-row" style={{ marginBottom: 0 }}>
        <label htmlFor="title-bar">Color</label>
        <select id="title-bar" value={isOwn ? OWN : color} onChange={(e) => choose(e.target.value)}>
          {COLORS.map((c) => <option key={c.value} value={c.value}>{c.label}</option>)}
          <option value={OWN}>Your own color</option>
        </select>
        {isOwn && <input type="color" aria-label="Your own color" value={color} onChange={(e) => change(e.target.value)} />}
      </div>
    </div>
  );
}
