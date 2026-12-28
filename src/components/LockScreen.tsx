import { useState } from 'react';
import { vaultUnlock } from '../lib/api';

interface Props {
  onUnlock: (notice: string | null) => void;
}

export default function LockScreen({ onUnlock }: Props) {
  const [passphrase, setPassphrase] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (passphrase.length < 4) {
      setError('A passphrase has at least 4 characters.');
      return;
    }
    setLoading(true);
    setError(null);
    try {
      onUnlock(await vaultUnlock(passphrase));
    } catch (e) {
      setError(String(e));
    }
    setLoading(false);
  }

  return (
    <div className="lock-screen">
      <div className="lock-card">
        <h1>LM Chat</h1>
        <p>Enter your passphrase to unlock your chats.</p>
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
