import { useState } from 'react';
import { ProviderRow, setSetting, vaultChange, vaultDisable, vaultSetup } from '../lib/api';
import { LOCK_AFTER, LOCK_CHOICES, MIN_PASSPHRASE_LEN, longEnough } from '../lib/lock';

interface Props {
  encrypted: boolean;
  /** Minutes, 0 for never */
  lockAfter: number;
  onLockAfter: (minutes: number) => void;
  providers: ProviderRow[];
  /** After encryption was turned on or off */
  onChanged: () => Promise<void>;
  onToast: (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
}

const NEW_PASSPHRASE = `At least ${MIN_PASSPHRASE_LEN} characters, for example four random words`;

export default function SecurityCard({ encrypted, lockAfter, onLockAfter, providers, onChanged, onToast }: Props) {
  const [newPass, setNewPass] = useState('');
  const [oldPass, setOldPass] = useState('');
  const [showing, setShowing] = useState<'change' | 'disable' | null>(null);
  const [busy, setBusy] = useState(false);

  const show = (form: 'change' | 'disable' | null) => {
    setShowing(form);
    setNewPass('');
    setOldPass('');
  };

  const run = async (change: () => Promise<void>, done: string) => {
    setBusy(true);
    try {
      await change();
      onToast('ok', done);
      show(null);
    } catch (e) {
      onToast('err', String(e));
    }
    // Also after an error: encryption can be on with only the cleanup failing.
    await onChanged();
    setBusy(false);
  };

  const changeLockAfter = async (minutes: number) => {
    onLockAfter(minutes);
    try {
      await setSetting(LOCK_AFTER, String(minutes));
    } catch (e) {
      onLockAfter(lockAfter);
      onToast('err', String(e));
    }
  };

  const newField = (
    <input type="password" aria-label="New passphrase" value={newPass} onChange={(e) => setNewPass(e.target.value)} placeholder={NEW_PASSPHRASE} />
  );

  if (!encrypted) {
    return (
      <div className="card">
        <h3>Security</h3>
        <p style={{ color: 'var(--muted)', marginTop: 0 }}>
          A passphrase encrypts chats, translations, system prompts and API keys with AES-256-GCM. The key is derived
          from it with Argon2id and is never written to disk. Without one, only API keys are protected, by your user
          account on this computer.
        </p>
        {providers.some((p) => p.key === 'plain') && (
          <p className="warning">
            LM Chat can't use the keyring of this system, so your API keys are saved as plain text. A passphrase protects them.
          </p>
        )}
        <div className="form-row">
          <label>Passphrase</label>
          {newField}
        </div>
        <div className="form-row">
          <label />
          <button className="primary" disabled={busy || !longEnough(newPass)} onClick={() => run(() => vaultSetup(newPass), 'Encryption enabled.')}>
            {busy ? 'Working…' : 'Enable encryption'}
          </button>
        </div>
        <p style={{ color: 'var(--muted)', fontSize: 12, marginBottom: 0 }}>
          If you forget your passphrase, your data cannot be recovered.
        </p>
      </div>
    );
  }

  return (
    <div className="card">
      <h3>Security</h3>
      <p style={{ color: 'var(--muted)', marginTop: 0 }}>
        Encryption is <strong>on</strong>. LM Chat asks for your passphrase when it starts and after it was locked.
      </p>
      <div className="form-row">
        <label>Lock after</label>
        <select aria-label="Lock after" value={lockAfter} onChange={(e) => changeLockAfter(Number(e.target.value))}>
          {LOCK_CHOICES.map((n) => <option key={n} value={n}>{n === 0 ? 'Never' : `${n} minutes`}</option>)}
        </select>
        <span className="hint">
          Without any input. It waits for a reply that is being written, but stops an agent that is waiting for you.
        </span>
      </div>
      {showing === null ? (
        <div className="form-row">
          <label />
          <button onClick={() => show('change')}>Change passphrase</button>
          <button className="danger" onClick={() => show('disable')}>Disable encryption</button>
        </div>
      ) : (
        <>
          <div className="form-row">
            <label>Current</label>
            <input type="password" aria-label="Current passphrase" value={oldPass} onChange={(e) => setOldPass(e.target.value)} />
          </div>
          {showing === 'change' && (
            <div className="form-row">
              <label>New</label>
              {newField}
            </div>
          )}
          <div className="form-row">
            <label />
            {showing === 'change' ? (
              <button
                className="primary"
                disabled={busy || !oldPass || !longEnough(newPass)}
                onClick={() => run(() => vaultChange(oldPass, newPass), 'Passphrase changed.')}
              >
                {busy ? 'Working…' : 'Change passphrase'}
              </button>
            ) : (
              <button
                className="danger"
                disabled={busy || !oldPass}
                onClick={() => run(() => vaultDisable(oldPass), 'Encryption is off. Chats are now saved as plain text.')}
              >
                {busy ? 'Working…' : 'Disable encryption'}
              </button>
            )}
            <button disabled={busy} onClick={() => show(null)}>Cancel</button>
          </div>
        </>
      )}
    </div>
  );
}
