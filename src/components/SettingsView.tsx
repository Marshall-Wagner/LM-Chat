import { useEffect, useState } from 'react';
import {
  ProviderRow,
  addProvider,
  updateProvider,
  deleteProvider,
  testConnection,
  getSetting,
  setSetting,
  vault_status,
  vault_setup,
  vault_change,
  vault_disable,
  providerApiKey,
} from '../lib/api';
import { SERVICES } from '../lib/services';
import CherryImport from './CherryImport';
import CostsCard, { PriceFor } from './CostsCard';
import FallbackModelCard from './FallbackModelCard';

interface Props {
  providers: ProviderRow[];
  refreshProviders: () => Promise<void>;
  /** Set when the user came here to look at a price. */
  priceFor: PriceFor | null;
  /** After chats or translations were imported */
  onImported: () => void;
  onToast: (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
}

const KINDS = ['openai-compatible', 'lm-studio', 'ollama'];
/// Mirrors `MIN_PASSPHRASE_LEN` in vault.rs.
const MIN_PASSPHRASE_LEN = 8;

export default function SettingsView({ providers, refreshProviders, priceFor, onImported, onToast }: Props) {
  const [editing, setEditing] = useState<Partial<ProviderRow> | null>(null);
  const [fallbackOrder, setFallbackOrder] = useState<string>('');
  const [fallbackEnabled, setFallbackEnabled] = useState(false);

  const [name, setName] = useState('');
  const [baseUrl, setBaseUrl] = useState('http://localhost:1234/v1');
  const [apiKey, setApiKey] = useState('');
  const [kind, setKind] = useState('lm-studio');

  // id is -1 for the unsaved form
  const [testResult, setTestResult] = useState<{ id: number; ok: boolean; text: string } | null>(null);

  const [vaultEnabled, setVaultEnabled] = useState(false);
  const [newPass, setNewPass] = useState('');
  const [oldPass, setOldPass] = useState('');
  const [showChange, setShowChange] = useState(false);
  const [vaultBusy, setVaultBusy] = useState(false);

  useEffect(() => {
    if (priceFor) document.getElementById('costs')?.scrollIntoView();
  }, [priceFor]);

  useEffect(() => {
    vault_status().then((s) => setVaultEnabled(s.enabled)).catch(() => {});
  }, []);

  async function doVault(fn: () => Promise<void>, okMsg: string) {
    setVaultBusy(true);
    try {
      await fn();
      onToast('ok', okMsg);
      setNewPass(''); setOldPass(''); setShowChange(false);
    } catch (e) {
      onToast('err', String(e));
    }
    // Refresh even after an error: encryption can be on with only the cleanup failing.
    await vault_status().then((s) => setVaultEnabled(s.enabled)).catch(() => {});
    setVaultBusy(false);
  }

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
    let key = '';
    try {
      key = await providerApiKey(p.id);
    } catch {
      key = '';
    }
    await test(p.id, p.base_url, key);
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
    // Start from the list on screen: the saved order can miss new providers or
    // still contain deleted ones.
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
      // Roll the screen back to what the database still holds.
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
            <div className="form-row">
              <label>API key</label>
              <input type="password" value={apiKey} onChange={(e) => setApiKey(e.target.value)} placeholder={editing.api_key_enc ? '•••••••• (saved, type to replace)' : service?.keys ? 'Needed for this service' : 'Optional'} />
            </div>
            {service?.keys && (
              <div className="form-row">
                <label />
                <span className="hint">
                  Get a key at <span className="mono">{service.keys}</span>. {service.note} The key is stored on this computer. Turn on
                  encryption below to protect it.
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
      <CherryImport onImported={onImported} onToast={onToast} />

      <div className="card">
        <h3>Security</h3>
        {!vaultEnabled ? (
          <>
            <p style={{ color: 'var(--muted)', marginTop: 0 }}>
              Encrypts chats, translations, system prompts and API keys with AES-256-GCM. The key is derived from your
              passphrase with Argon2id and is never written to disk.
            </p>
            <div className="form-row">
              <label>Passphrase</label>
              <input type="password" value={newPass} onChange={(e) => setNewPass(e.target.value)} placeholder={`At least ${MIN_PASSPHRASE_LEN} characters`} />
            </div>
            <div className="form-row">
              <label />
              <button
                className="primary"
                disabled={vaultBusy || newPass.length < MIN_PASSPHRASE_LEN}
                onClick={() => doVault(() => vault_setup(newPass), 'Encryption enabled.')}
              >
                {vaultBusy ? 'Working…' : 'Enable encryption'}
              </button>
            </div>
            <p style={{ color: 'var(--muted)', fontSize: 12, marginBottom: 0 }}>
              If you forget your passphrase, your data cannot be recovered.
            </p>
          </>
        ) : (
          <>
            <p style={{ color: 'var(--muted)', marginTop: 0 }}>
              Encryption is <strong>on</strong>. You'll be asked for your passphrase each time the app starts.
            </p>
            {!showChange ? (
              <div className="form-row">
                <label />
                <button onClick={() => setShowChange(true)}>Change passphrase</button>
                <button
                  className="danger"
                  disabled={vaultBusy}
                  onClick={() => {
                    const p = prompt('Enter your current passphrase to disable encryption:');
                    if (p !== null) doVault(() => vault_disable(p), 'Encryption disabled. Data is now stored as plaintext.');
                  }}
                >
                  Disable encryption
                </button>
              </div>
            ) : (
              <>
                <div className="form-row">
                  <label>Current</label>
                  <input type="password" value={oldPass} onChange={(e) => setOldPass(e.target.value)} />
                </div>
                <div className="form-row">
                  <label>New</label>
                  <input type="password" value={newPass} onChange={(e) => setNewPass(e.target.value)} placeholder={`At least ${MIN_PASSPHRASE_LEN} characters`} />
                </div>
                <div className="form-row">
                  <label />
                  <button
                    className="primary"
                    disabled={vaultBusy || oldPass.length === 0 || newPass.length < MIN_PASSPHRASE_LEN}
                    onClick={() => doVault(() => vault_change(oldPass, newPass), 'Passphrase changed.')}
                  >
                    {vaultBusy ? 'Working…' : 'Change passphrase'}
                  </button>
                  <button disabled={vaultBusy} onClick={() => setShowChange(false)}>Cancel</button>
                </div>
              </>
            )}
          </>
        )}
      </div>
    </div>
  );
}