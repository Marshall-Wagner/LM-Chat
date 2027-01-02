import { useCallback, useEffect, useState } from 'react';
import { PairingCode, SyncStatus, onPaired, onSynced, syncForget, syncPair, syncSetKeys, syncSetOn, syncStatus, syncStopPairing } from '../lib/api';

type OnToast = (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;

export default function SyncCard({ onToast }: { onToast: OnToast }) {
  const [status, setStatus] = useState<SyncStatus | null>(null);
  const [offer, setOffer] = useState<PairingCode | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(() => syncStatus().then(setStatus).catch((e) => onToast('err', String(e))), [onToast]);
  useEffect(() => {
    refresh();
    const listeners = [
      onPaired(({ device }) => {
        setOffer(null);
        refresh();
        onToast('ok', `${device} is paired. Press "Sync now" on the phone.`);
      }),
      onSynced(refresh),
    ];
    return () => {
      listeners.forEach((l) => l.then((unlisten) => unlisten()));
      syncStopPairing().catch(() => undefined);
    };
  }, [refresh, onToast]);

  useEffect(() => {
    if (!offer) return;
    const timer = setTimeout(() => setOffer(null), offer.minutes * 60_000);
    return () => clearTimeout(timer);
  }, [offer]);

  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    try {
      await work();
    } catch (e) {
      onToast('err', String(e));
    }
    await refresh();
    setBusy(false);
  };

  const forget = (id: string, name: string) =>
    confirm(`Remove "${name}"? It can't sync any more until you pair it again. Chats stay on both devices.`) && run(() => syncForget(id));

  if (!status) return null;

  return (
    <div className="card">
      <h3>Sync with your phone</h3>
      <p style={{ color: 'var(--muted)', marginTop: 0 }}>
        Keeps chats, translations and your own assistants the same here and in the Android app, and adds servers that
        one of them doesn't have yet. Both have to be in the same home network. Everything goes directly from one to
        the other and is encrypted on the way. Agents are not synced.
      </p>
      <label className="check">
        <input type="checkbox" checked={status.on} disabled={busy} onChange={(e) => run(async () => {
          setOffer(null);
          await syncSetOn(e.target.checked);
        })} />
        Let paired phones sync while LM Chat is open
      </label>
      <label className="check" title="Anyone who can open LM Chat on the phone can use them there.">
        <input type="checkbox" checked={status.keys} disabled={busy} onChange={(e) => run(() => syncSetKeys(e.target.checked))} />
        Also sync the API keys of your servers
      </label>

      {status.phones.map((p) => (
        <div className="provider-item" key={p.id}>
          <span className="name">{p.name}</span>
          <span className="url">{p.last ? `Last synced ${new Date(p.last).toLocaleString()}` : 'Not synced yet'}</span>
          <button className="small danger" disabled={busy} onClick={() => forget(p.id, p.name)}>Remove</button>
        </div>
      ))}

      {status.on && !offer && (
        <div className="form-row" style={{ marginBottom: 0 }}>
          <button className={status.phones.length ? '' : 'primary'} disabled={busy} onClick={() => run(async () => setOffer(await syncPair()))}>
            Pair a phone
          </button>
          {status.phones.length === 0 && (
            <span className="hint">
              Your system may ask whether LM Chat may use the network. Allow it for the network your phone is in.
            </span>
          )}
        </div>
      )}

      {offer && (
        <>
          <div className="pairing">
            <svg className="qr" viewBox={`0 0 ${offer.size} ${offer.size}`} shapeRendering="crispEdges" role="img" aria-label="QR code for pairing">
              <path d={offer.path} fill="#000" />
            </svg>
            <ol>
              <li>Open LM Chat on your phone.</li>
              <li>Go to Settings and tap "Sync with a computer".</li>
              <li>Scan this picture, or type this code:</li>
              <li style={{ listStyle: 'none' }}><span className="mono" style={{ fontSize: 16, userSelect: 'text' }}>{offer.code}</span></li>
            </ol>
          </div>
          <div className="form-row" style={{ marginBottom: 0 }}>
            <button onClick={() => { setOffer(null); syncStopPairing().catch(() => undefined); }}>Cancel</button>
            <span className="hint">The code works once and for {offer.minutes} minutes. Don't show it to others.</span>
          </div>
        </>
      )}
    </div>
  );
}
