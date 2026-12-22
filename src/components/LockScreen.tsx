import { useState } from 'react';
import { vault_unlock } from '../lib/api';

interface Props {
  onUnlock: () => void;
}

export default function LockScreen({ onUnlock }: Props) {
  const [passphrase, setPassphrase] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (passphrase.length < 4) {
      setError('Passphrase must be at least 4 characters');
      return;
    }
    setLoading(true);
    setError(null);
    try {
      await vault_unlock(passphrase);
      onUnlock();
    } catch (err: any) {
      setError(err?.toString() || 'Failed to unlock');
    } finally {
      setLoading(false);
    }
  }

  return (
    <div className="lock-screen">
      <div className="lock-card">
        <h1>🔒 LM Chat</h1>
        <p>Your vault is encrypted. Enter your passphrase to unlock.</p>
        <form onSubmit={handleSubmit}>
          <input
            type="password"
            placeholder="Passphrase"
            value={passphrase}
            onChange={(e) => setPassphrase(e.target.value)}
            autoFocus
            disabled={loading}
          />
          {error && <div className="lock-error">{error}</div>}
          <button type="submit" disabled={loading}>
            {loading ? 'Unlocking…' : 'Unlock'}
          </button>
        </form>
      </div>
    </div>
  );
}