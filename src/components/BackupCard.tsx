import { useCallback, useEffect, useState } from 'react';
import {
  BackupStatus,
  BackupSummary,
  backupChooseFile,
  backupChooseFolder,
  backupCode,
  backupExport,
  backupImport,
  backupLook,
  backupNewCode,
  backupNow,
  backupSaveCode,
  backupSetAuto,
  backupStatus,
  onBackup,
} from '../lib/api';
import { listCounts } from '../lib/counts';

interface Props {
  onImported: () => void;
  onToast: (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
}

/** What is being imported. Without a summary, the user has to enter its code. */
interface Chosen {
  path: string;
  code?: string;
  summary: BackupSummary | null;
}

const KEPT = 5;

function CodeGroups({ code }: { code: string }) {
  return (
    <div className="code-groups mono" aria-label="Backup code">
      {code.match(/.{5}/g)?.map((group, i) => <span key={i}>{group}</span>)}
    </div>
  );
}

export default function BackupCard({ onImported, onToast }: Props) {
  const [status, setStatus] = useState<BackupStatus | null>(null);
  const [newCode, setNewCode] = useState<string | null>(null);
  const [written, setWritten] = useState(false);
  const [shownCode, setShownCode] = useState<string | null>(null);
  const [chosen, setChosen] = useState<Chosen | null>(null);
  const [typed, setTyped] = useState('');
  const [busy, setBusy] = useState('');

  const refresh = useCallback(() => backupStatus().then(setStatus).catch((e) => onToast('err', String(e))), [onToast]);
  useEffect(() => {
    refresh();
    const listener = onBackup(refresh);
    return () => void listener.then((unlisten) => unlisten());
  }, [refresh]);

  const run = async (label: string, work: () => Promise<void>) => {
    setBusy(label);
    try {
      await work();
    } catch (e) {
      onToast('err', String(e));
    }
    await refresh();
    setBusy('');
  };

  const makeCode = () =>
    run('code', async () => {
      setNewCode(await backupNewCode());
      setWritten(false);
      setShownCode(null);
    });

  const saveCode = (code: string) =>
    run('code', async () => {
      await backupSaveCode(code);
      setNewCode(null);
      onToast('ok', 'The code is saved. You can make backups now.');
    });

  const save = () =>
    run('export', async () => {
      const done = await backupExport();
      if (!done) return;
      onToast('ok', `Saved ${done.path} with ${listCounts(done.counts) || 'nothing in it yet'}.`);
      if (done.counts.unreadable > 0) onToast('warn', `${done.counts.unreadable} entries could not be decrypted and are not in the backup.`);
    });

  const setAuto = (on: boolean) =>
    run('auto', async () => {
      if (on && !status?.folder && !(await backupChooseFolder())) return;
      if (await backupSetAuto(on)) onToast('ok', 'The first automatic backup is done.');
    });

  const changeFolder = () =>
    run('auto', async () => {
      if ((await backupChooseFolder()) && (await backupNow())) onToast('ok', 'Backed up to the new folder.');
    });

  const choose = () =>
    run('import', async () => {
      const path = await backupChooseFile();
      if (!path) return;
      setTyped('');
      setChosen({ path, summary: await backupLook(path) });
    });

  const openWithCode = (path: string) =>
    run('import', async () => setChosen({ path, code: typed, summary: await backupLook(path, typed) }));

  const importChosen = ({ path, code }: Chosen) =>
    run('import', async () => {
      try {
        const news = listCounts(await backupImport(path, code));
        onToast('ok', news ? `Imported ${news}.` : 'Everything in this backup is here already.');
        setChosen(null);
      } finally {
        onImported(); // after an error, some of it can be in already
      }
    });

  if (!status) return null;

  return (
    <div className="card">
      <h3>Backups</h3>
      <p style={{ color: 'var(--muted)', marginTop: 0 }}>
        A backup is a file with your chats, translations, assistants, agents and commands, and the addresses of your
        servers. It is encrypted with a code of 30 digits. API keys and other settings are not in it. Files work on
        Windows, Linux and Android.
      </p>

      {newCode ? (
        <>
          <p style={{ margin: 0 }}>
            Write this code down and keep it somewhere other than this computer, for example on paper or in a password
            manager. Nobody can open your backups without it, and it can't be recovered.
          </p>
          <CodeGroups code={newCode} />
          <label className="check">
            <input type="checkbox" checked={written} onChange={(e) => setWritten(e.target.checked)} />
            I have written it down
          </label>
          <div className="form-row">
            <button className="primary" disabled={!written || !!busy} onClick={() => saveCode(newCode)}>Use this code</button>
            <button disabled={!!busy} onClick={() => setNewCode(null)}>Cancel</button>
          </div>
        </>
      ) : (
        <>
          <div className="form-row">
            {status.ready ? (
              <button className="primary" disabled={!!busy} onClick={save}>{busy === 'export' ? 'Saving…' : 'Save a backup'}</button>
            ) : (
              <button className="primary" disabled={!!busy} onClick={makeCode}>Set up backups</button>
            )}
            <button disabled={!!busy} onClick={choose}>{busy === 'import' ? 'Reading…' : 'Import a backup'}</button>
            {status.ready && (
              <button onClick={() => (shownCode ? setShownCode(null) : backupCode().then(setShownCode).catch((e) => onToast('err', String(e))))}>
                {shownCode ? 'Hide the code' : 'Show the code'}
              </button>
            )}
          </div>
          {shownCode && (
            <>
              <CodeGroups code={shownCode} />
              <div className="form-row">
                <button className="small" disabled={!!busy} onClick={makeCode}>Make a new code</button>
                <span className="hint">Backups you already have keep their old code.</span>
              </div>
            </>
          )}
        </>
      )}

      {status.ready && !newCode && (
        <>
          <h4>Automatic backups</h4>
          <label className="check">
            <input type="checkbox" checked={status.auto} disabled={!!busy} onChange={(e) => setAuto(e.target.checked)} />
            Back up once a day while LM Chat is open
          </label>
          {status.auto && status.folder && (
            <div className="form-row">
              <span className="mono" style={{ overflowWrap: 'anywhere' }}>{status.folder}</span>
              <button className="small" disabled={!!busy} onClick={changeFolder}>Change the folder</button>
              <button className="small" disabled={!!busy} onClick={() => run('auto', async () => void (await backupNow()))}>
                {busy === 'auto' ? 'Working…' : 'Back up now'}
              </button>
            </div>
          )}
          {status.auto && status.problem && <p className="warning" role="alert">{status.problem}</p>}
          <p className="hint" style={{ margin: 0 }}>
            {status.auto && status.last ? `Last backup: ${new Date(status.last).toLocaleString()}. ` : ''}
            LM Chat keeps the newest {KEPT} and deletes older ones, so a chat you delete is gone from them after a while.
            Nothing is backed up while LM Chat is locked. A folder on another drive also helps if this one breaks.
          </p>
        </>
      )}

      {chosen && (
        <div className="modal-backdrop">
          <div className="card modal" role="dialog" aria-label="Import a backup">
            <h3>Import a backup</h3>
            {chosen.summary ? (
              <>
                <p>
                  From {chosen.summary.device}, {new Date(chosen.summary.created_at).toLocaleString()}:{' '}
                  {listCounts(chosen.summary.counts) || 'nothing'}.
                </p>
                <p className="hint">
                  Only what is missing here is added, also chats that you deleted since. Nothing that is here gets lost.
                </p>
              </>
            ) : (
              <div className="field">
                <label htmlFor="backup-code">The code of this backup, 30 digits</label>
                <input
                  id="backup-code"
                  type="text"
                  className="mono"
                  autoFocus
                  autoComplete="off"
                  value={typed}
                  onChange={(e) => setTyped(e.target.value)}
                  onKeyDown={(e) => e.key === 'Enter' && !busy && openWithCode(chosen.path)}
                />
              </div>
            )}
            <div className="modal-buttons">
              <button disabled={!!busy} onClick={() => setChosen(null)}>Cancel</button>
              {chosen.summary ? (
                <button className="primary" disabled={!!busy} onClick={() => importChosen(chosen)}>{busy ? 'Importing…' : 'Import'}</button>
              ) : (
                <button className="primary" disabled={!!busy || typed.replace(/\D/g, '').length !== 30} onClick={() => openWithCode(chosen.path)}>
                  {busy ? 'Opening…' : 'Open'}
                </button>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
