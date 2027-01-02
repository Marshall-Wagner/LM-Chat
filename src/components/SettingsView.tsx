import { useEffect, useState } from 'react';
import {
  ProviderRow,
  addProvider,
  updateProvider,
  deleteProvider,
  testConnection,
  getSetting,
  setSetting,
  isExposed,
  providerApiKey,
} from '../lib/api';
import { SERVICES } from '../lib/services';
import BackupCard from './BackupCard';
import CherryImport from './CherryImport';
import CostsCard, { PriceFor } from './CostsCard';
import FallbackModelCard from './FallbackModelCard';
import SecurityCard from './SecurityCard';
import SyncCard from './SyncCard';
import TitleBarCard from './TitleBarCard';
import TrayCard from './TrayCard';

interface Props {
  providers: ProviderRow[];
  refreshProviders: () => Promise<void>;
  /** Set when the user came here to look at a price. */
  priceFor: PriceFor | null;
  /** After chats and so on were added from elsewhere */
  onImported: () => void;
  encrypted: boolean;
  onEncryption: () => Promise<void>;
  lockAfter: number;
  onLockAfter: (minutes: number) => void;
  onToast: (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
}

const EXPOSED =
  'This address starts with http:// and is outside your home network. Others could read your chats and the API key on ' +
  'the way there. Use an https:// address if the server has one, or reach it through a VPN.';
const KINDS = ['openai-compatible', 'lm-studio', 'ollama'];

export default function SettingsView({
  providers, refreshProviders, priceFor, onImported, encrypted, onEncryption, lockAfter, onLockAfter, onToast,
}: Props) {
  const [editing, setEditing] = useState<Partial<ProviderRow> | null>(null);
  const [fallbackOrder, setFallbackOrder] = useState<string>('');
  const [fallbackEnabled, setFallbackEnabled] = useState(false);

  const [name, setName] = useState('');
  const [baseUrl, setBaseUrl] = useState('http://localhost:1234/v1');
  const [apiKey, setApiKey] = useState('');
  const [kind, setKind] = useState('lm-studio');

  // id is -1 for the unsaved form
  const [testResult, setTestResult] = useState<{ id: number; ok: boolean; text: string } | null>(null);

  useEffect(() => {
    if (priceFor) document.getElementById('costs')?.scrollIntoView();
  }, [priceFor]);

  // Keys saved by an earlier version are protected shortly after the start.
  useEffect(() => {
    if (providers.some((p) => p.key === 'plain')) refreshProviders();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const [exposed, setExposed] = useState(false);
  useEffect(() => {
    let current = true;
    isExposed(baseUrl).then((yes) => current && setExposed(yes)).catch(() => {});
    return () => {
      current = false;
    };
  }, [baseUrl]);

  useEffect(() => {
    getSetting('fallback_order').then((v) => setFallbackOrder(v ?? '')).catch(() => {});
    getSetting('fallback_enabled').then((v) => setFallbackEnabled(v === '1')).catch(() => {});
  }, []);

  const startAdd = () => {
    setEditing({ id: -1 });
    setName('');
    setBaseUrl(SERVICES[0].url);
    setApiKey('');
    setKind(SERVICES[0].kind);
    setTestResult(null);
  };

  const service = SERVICES.find((s) => s.url === baseUrl.trim());
  const pickService = (url: string) => {
    const next = SERVICES.find((s) => s.url === url);
    setBaseUrl(url);
    setKind(next?.kind ?? 'openai-compatible');
    // Keep a name the user typed in.
    if (!name.trim() || SERVICES.some((s) => s.name === name)) setName(next?.name ?? '');
    setTestResult(null);
  };

  const startEdit = (p: ProviderRow) => {
    setEditing(p);
    setName(p.name);
    setBaseUrl(p.base_url);
    setApiKey(''); // the saved key is never shown; blank keeps it
    setKind(p.kind);
    setTestResult(null);
  };

  const save = async () => {
    if (!name.trim() || !baseUrl.trim()) {
      onToast('warn', 'Name and base URL are required.');
      return;
    }
    try {
      if (editing && editing.id !== undefined && editing.id >= 0) {
        await updateProvider(editing.id, name.trim(), baseUrl.trim(), apiKey.trim(), kind);
        onToast('ok', `Updated "${name}".`);
      } else {
        await addProvider(name.trim(), baseUrl.trim(), apiKey.trim(), kind);
        onToast('ok', `Added "${name}".`);
      }
      await refreshProviders();
      setEditing(null);
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const remove = async (p: ProviderRow) => {
    if (!confirm(`Delete provider "${p.name}"?`)) return;
    try {
      await deleteProvider(p.id);
      onToast('ok', `Deleted "${p.name}".`);
      await refreshProviders();
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const test = async (id: number, url: string, key: string) => {
    setTestResult({ id, ok: false, text: 'Testing…' });
    try {
      const n = await testConnection(url, key);
      setTestResult({ id, ok: true, text: `Connected, ${n} model${n === 1 ? '' : 's'} found` });
    } catch (e) {
      setTestResult({ id, ok: false, text: String(e) });
    }
  };

  const testSaved = async (p: ProviderRow) => {
    try {
      await test(p.id, p.base_url, await providerApiKey(p.id));
    } catch (e) {
      setTestResult({ id: p.id, ok: false, text: String(e) });
    }
  };

  const toggleFallback = async (on: boolean) => {
    setFallbackEnabled(on);
    try {
      await setSetting('fallback_enabled', on ? '1' : '0');
    } catch (e) {
      setFallbackEnabled(!on);
      onToast('err', String(e));
    }
  };

  // The form never shows the saved key, so a blank field means "use the saved one".
  const testForm = async () => {
    let key = apiKey.trim();
    if (!key && editing?.id !== undefined && editing.id >= 0) {
      try {
        key = await providerApiKey(editing.id);
      } catch (e) {
        setTestResult({ id: -1, ok: false, text: String(e) });
        return;
      }
    }
    await test(-1, baseUrl, key);
  };

  const moveFallback = async (idx: number, dir: -1 | 1) => {
    // The saved order can miss new providers and still have deleted ones.
    const order = orderedProviders.map((p) => p.id);
    const j = idx + dir;
    if (j < 0 || j >= order.length) return;
    [order[idx], order[j]] = [order[j], order[idx]];
    const next = order.join(',');
    const before = fallbackOrder;
    setFallbackOrder(next);
    try {
      await setSetting('fallback_order', next);
    } catch (e) {
      setFallbackOrder(before);
      onToast('err', String(e));
    }
  };

  const orderedProviders = (() => {
    if (!fallbackOrder) return providers;
    const order = fallbackOrder.split(',').map(Number).filter((n) => !isNaN(n));
    const byId = new Map(providers.map((p) => [p.id, p]));
    const out: ProviderRow[] = [];
    for (const id of order) {
      const p = byId.get(id);
      if (p) { out.push(p); byId.delete(id); }
    }
    return [...out, ...byId.values()];
  })();

  return (
    <div className="settings-view">
      <div className="card">
        <h3>Providers</h3>
        {providers.length === 0 && !editing && (
          <p style={{ color: 'var(--muted)' }}>
            No providers yet. LM Studio's default address is{' '}
            <span className="mono">http://localhost:1234/v1</span>.
          </p>
        )}

        {providers.map((p) => (
          <div className="provider-item" key={p.id}>
            <span className="name">{p.name}</span>
            <span className="url mono">{p.base_url}</span>
            {p.exposed && <span className="badge warn" title={EXPOSED}>Not encrypted</span>}
            <span className="badge">{p.kind}</span>
            {testResult && testResult.id === p.id && (
              <span className={`badge ${testResult.ok ? 'ok' : 'err'}`}>{testResult.text}</span>
            )}
            <button className="small" onClick={() => testSaved(p)}>Test</button>
            <button className="small" onClick={() => startEdit(p)}>Edit</button>
            <button className="small danger" onClick={() => remove(p)}>Delete</button>
          </div>
        ))}

        {editing && (
          <div style={{ marginTop: 12, borderTop: '1px solid var(--border)', paddingTop: 12 }}>
            {editing.id === -1 && (
              <div className="form-row">
                <label>Service</label>
                <select aria-label="Service" value={service?.url ?? ''} onChange={(e) => pickService(e.target.value)}>
                  {SERVICES.map((s) => <option key={s.url} value={s.url}>{s.name}</option>)}
                  <option value="">Other</option>
                </select>
              </div>
            )}
            <div className="form-row">
              <label>Name</label>
              <input type="text" value={name} onChange={(e) => setName(e.target.value)} placeholder="My LM Studio" />
            </div>
            <div className="form-row">
              <label>Base URL</label>
              <input type="text" value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="http://localhost:1234/v1" />
            </div>
            {exposed && (
              <div className="form-row">
                <label />
                <span className="hint warning" role="alert">{EXPOSED}</span>
              </div>
            )}
            <div className="form-row">
              <label>API key</label>
              <input type="password" value={apiKey} onChange={(e) => setApiKey(e.target.value)} placeholder={editing.key && editing.key !== 'none' ? '•••••••• (saved, type to replace)' : service?.keys ? 'Needed for this service' : 'Optional'} />
            </div>
            {service?.keys && (
              <div className="form-row">
                <label />
                <span className="hint">
                  Get a key at <span className="mono">{service.keys}</span>. {service.note} It is saved on this computer,{' '}
                  {encrypted ? 'encrypted with your passphrase' : 'protected by your user account'}.
                </span>
              </div>
            )}
            <div className="form-row">
              <label>Type</label>
              <select value={kind} onChange={(e) => setKind(e.target.value)}>
                {KINDS.map((k) => (
                  <option key={k} value={k}>{k}</option>
                ))}
              </select>
            </div>
            <div className="form-row">
              <label />
              <button onClick={testForm}>Test connection</button>
              {testResult && testResult.id === -1 && (
                <span className={`badge ${testResult.ok ? 'ok' : 'err'}`}>{testResult.text}</span>
              )}
            </div>
            <div className="form-row">
              <label />
              <button className="primary" onClick={save}>Save</button>
              <button onClick={() => setEditing(null)}>Cancel</button>
            </div>
          </div>
        )}

        {!editing && (
          <div style={{ marginTop: 10 }}>
            <button className="primary" onClick={startAdd}>+ Add provider</button>
          </div>
        )}
      </div>

      {providers.length > 0 && (
        <div className="card">
          <h3>Fallback chain for chats</h3>
          <p style={{ color: 'var(--muted)', marginTop: 0 }}>
            If the selected provider fails, LM Chat can send the conversation to the next provider below
            that has the same model. This includes any cloud providers in the list. Use ▲▼ to reorder.
          </p>
          <label style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 10 }}>
            <input type="checkbox" checked={fallbackEnabled} onChange={(e) => toggleFallback(e.target.checked)} />
            Use fallback providers
          </label>
          {orderedProviders.map((p, i) => (
            <div className="provider-item" key={p.id}>
              <span style={{ width: 20, color: 'var(--muted)' }}>{i + 1}.</span>
              <span className="name">{p.name}</span>
              <button className="small" disabled={i === 0} onClick={() => moveFallback(i, -1)}>▲</button>
              <button className="small" disabled={i === orderedProviders.length - 1} onClick={() => moveFallback(i, 1)}>▼</button>
            </div>
          ))}
        </div>
      )}

      {providers.length > 0 && <FallbackModelCard providers={providers} onToast={onToast} />}
      <CostsCard key={priceFor ? `${priceFor.providerId} ${priceFor.model}` : ''} providers={providers} initial={priceFor} onToast={onToast} />
      <BackupCard onImported={onImported} onToast={onToast} />
      <SyncCard onToast={onToast} />
      {navigator.userAgent.includes('Windows') && (
        <>
          <TitleBarCard onToast={onToast} />
          <TrayCard encrypted={encrypted} onToast={onToast} />
        </>
      )}
      <CherryImport onImported={onImported} onToast={onToast} />

      <SecurityCard
        encrypted={encrypted}
        lockAfter={lockAfter}
        onLockAfter={onLockAfter}
        providers={providers}
        onChanged={onEncryption}
        onToast={onToast}
      />
    </div>
  );
}
