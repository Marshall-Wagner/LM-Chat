import { useCallback, useEffect, useState } from 'react';
import { CherryFound, cherryChoose, cherryImport, cherryLook, onImportProgress } from '../lib/api';

type OnToast = (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;

interface DialogProps {
  found: CherryFound;
  /** Asked by the app itself, not opened from Settings. */
  first: boolean;
  onImported: () => void;
  onClose: () => void;
  onToast: OnToast;
}

const count = (n: number, noun: string) => `${n.toLocaleString()} ${noun}${n === 1 ? '' : 's'}`;

/** Lets the user choose what to copy from Cherry Studio. */
export function CherryDialog({ found, first, onImported, onClose, onToast }: DialogProps) {
  const [chats, setChats] = useState(found.chats > 0);
  const [translations, setTranslations] = useState(found.translations > 0);
  const [progress, setProgress] = useState<string | null>(null);
  const busy = progress !== null;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && !busy && onClose();
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [busy, onClose]);

  useEffect(() => {
    const listener = onImportProgress((e) => setProgress(`Importing chats: ${e.done.toLocaleString()} of ${e.total.toLocaleString()}`));
    return () => void listener.then((unlisten) => unlisten());
  }, []);

  const start = async () => {
    setProgress('Importing');
    try {
      const done = await cherryImport(found.path, chats, translations);
      const parts = [chats && count(done.chats, 'chat'), translations && count(done.translations, 'translation')];
      onToast('ok', `Imported ${parts.filter(Boolean).join(' and ')}.`);
      onImported();
      onClose();
    } catch (e) {
      onImported(); // some of it can be in already
      onToast('err', String(e));
      setProgress(null);
    }
  };

  const nothing = found.chats + found.translations === 0;
  return (
    <div className="modal-backdrop">
      <div className="card modal" role="dialog" aria-label="Import from Cherry Studio">
        <h3>{first ? 'Import from Cherry Studio?' : 'Import from Cherry Studio'}</h3>
        <p>
          {nothing
            ? 'There is nothing new to import.'
            : `${first ? 'Cherry Studio is on this computer. ' : ''}LM Chat can copy your history from it. Nothing changes in Cherry Studio.`}
        </p>
        {!nothing && (
          <div className="import-choices">
            <label>
              <input type="checkbox" checked={chats} disabled={busy || found.chats === 0} onChange={(e) => setChats(e.target.checked)} />
              {count(found.chats, 'chat')}
            </label>
            <label>
              <input type="checkbox" checked={translations} disabled={busy || found.translations === 0} onChange={(e) => setTranslations(e.target.checked)} />
              {count(found.translations, 'translation')}
            </label>
          </div>
        )}
        {found.before > 0 && (
          <p className="hint">{found.before.toLocaleString()} imported earlier. Those are skipped, also if you changed or deleted them since.</p>
        )}
        {found.unreadable > 0 && <p className="hint">{count(found.unreadable, 'more chat')} can't be read and will be left out.</p>}
        {!nothing && (
          <p className="hint">
            If a message has several answers, you get the one Cherry Studio shows. Thinking, tool steps, attached files other
            than pictures, agents and API keys are not copied.{first && ' You can also do this later in Settings.'}
          </p>
        )}
        <div className="modal-buttons">
          <span className="hint" role="status">{progress}</span>
          <button disabled={busy} onClick={onClose}>{nothing ? 'Close' : first ? 'Not now' : 'Cancel'}</button>
          {!nothing && <button className="primary" disabled={busy || !(chats || translations)} onClick={start}>Import</button>}
        </div>
      </div>
    </div>
  );
}

/** The part of Settings that opens the dialog. */
export default function CherryImport({ onImported, onToast }: { onImported: () => void; onToast: OnToast }) {
  const [found, setFound] = useState<CherryFound | null>(null);
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const close = useCallback(() => setFound(null), []);

  const look = async (choose: boolean) => {
    setBusy(true);
    setNote('');
    try {
      const path = choose ? await cherryChoose() : undefined;
      if (path === null) return;
      const result = await cherryLook(path);
      setFound(result);
      if (!result) setNote('Cherry Studio was not found. If you moved its data, choose the file cherrystudio.sqlite in its Data folder.');
    } catch (e) {
      setNote(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="card">
      <h3>Import from Cherry Studio</h3>
      <p style={{ color: 'var(--muted)', marginTop: 0 }}>
        Copies your chats and translations from Cherry Studio 2. You see what was found before anything is copied.
        Importing again only adds what is new.
      </p>
      <div className="form-row">
        <button className="primary" disabled={busy} onClick={() => look(false)}>{busy ? 'Looking…' : 'Look for chats'}</button>
        <button disabled={busy} onClick={() => look(true)}>Choose a file</button>
      </div>
      {note && <p className="hint" role="status" style={{ marginBottom: 0 }}>{note}</p>}
      {found && <CherryDialog found={found} first={false} onImported={onImported} onClose={close} onToast={onToast} />}
    </div>
  );
}
