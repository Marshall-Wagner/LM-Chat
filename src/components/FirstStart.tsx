import { useState } from 'react';
import { vaultSetup } from '../lib/api';
import { PASSPHRASE_HINT, longEnough } from '../lib/lock';

interface Props {
  /** After encryption was turned on */
  onEncrypted: () => Promise<void>;
  onSkip: () => void;
}

/** Asks new users once whether they want a passphrase. */
export default function FirstStart({ onEncrypted, onSkip }: Props) {
  const [typing, setTyping] = useState(false);
  const [passphrase, setPassphrase] = useState('');
  const [again, setAgain] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const back = () => {
    setTyping(false);
    setPassphrase('');
    setAgain('');
    setError(null);
  };

  const encrypt = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!longEnough(passphrase)) return setError(`${PASSPHRASE_HINT}.`);
    if (passphrase !== again) return setError('The two passphrases are not the same.');
    setBusy(true);
    setError(null);
    try {
      await vaultSetup(passphrase);
    } catch (e) {
      setError(String(e));
    }
    // Also after an error: encryption can be on with only the cleanup failing.
    await onEncrypted();
    setBusy(false);
  };

  return (
    <div className="lock-screen first-start">
      <div className="lock-card">
        <h1>LM Chat</h1>
        {!typing ? (
          <>
            <h2>Do you want to encrypt your chats?</h2>
            <p>
              Your chats are saved on this computer. With a passphrase, messages, translations and API keys are
              encrypted. LM Chat then asks for it at every start.
            </p>
            <p>If you forget the passphrase, nobody can recover your chats.</p>
            <p>You can change this in Settings at any time.</p>
            <div className="choices">
              <button onClick={() => setTyping(true)}>Set a passphrase</button>
              <button onClick={onSkip}>Not now</button>
            </div>
          </>
        ) : (
          <form onSubmit={encrypt}>
            <h2>Set a passphrase</h2>
            <p>{PASSPHRASE_HINT}. Write it down in a safe place, because nobody can recover it.</p>
            <input type="password" placeholder="Passphrase" aria-label="Passphrase" value={passphrase} onChange={(e) => setPassphrase(e.target.value)} autoFocus disabled={busy} />
            <input type="password" placeholder="The same again" aria-label="The same again" value={again} onChange={(e) => setAgain(e.target.value)} disabled={busy} />
            {error && <div className="lock-error" role="alert">{error}</div>}
            <div className="choices">
              <button type="button" disabled={busy} onClick={back}>Back</button>
              <button type="submit" className="primary" disabled={busy || !passphrase || !again}>{busy ? 'Working…' : 'Encrypt'}</button>
            </div>
          </form>
        )}
      </div>
    </div>
  );
}
