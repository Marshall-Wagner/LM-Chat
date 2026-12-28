import { useEffect, useState } from 'react';
import { Approval } from '../lib/api';

interface Props {
  approval: Approval;
  folder: string;
  onAnswer: (choice: 'once' | 'all' | 'no') => void;
}

/** Asks the user before an agent does something. */
export default function ApprovalCard({ approval, folder, onAnswer }: Props) {
  // The second click of a double-click must not approve the next question unseen.
  const [ready, setReady] = useState(false);
  useEffect(() => {
    setReady(false);
    const timer = setTimeout(() => setReady(true), 700);
    return () => clearTimeout(timer);
  }, [approval.id]);

  const { kind, removed, added, notes } = approval;
  const lines = removed.split('\n').length + added.split('\n').length;
  const allowAll = { change: 'Allow all file changes in this reply', read: 'Allow all reading in this reply', command: '', switch: '' }[kind];
  return (
    <div className="msg assistant approval" role="alertdialog" aria-label={approval.title}>
      <strong>{approval.title}</strong>
      {removed && <pre className="removed">{removed}</pre>}
      {(added || (kind === 'change' && !removed)) && <pre className={kind === 'change' ? 'added' : ''}>{added || '(empty)'}</pre>}
      {(lines > 14 || added.length > 900) && <div className="approval-note">This is long. Scroll to read all of it.</div>}
      {notes.length > 0 && (
        <ul className="approval-warnings">
          {notes.map((note) => <li key={note}>{note}</li>)}
        </ul>
      )}
      {kind !== 'switch' && (
        <div className="approval-note">
          {kind === 'command'
            ? `Runs in ${folder}, but a command can reach the rest of your computer too. If you don't know what it does, choose Don't allow.`
            : `In ${folder}`}
        </div>
      )}
      <div className="modal-buttons">
        <button className="primary" disabled={!ready} onClick={() => onAnswer('once')}>Allow</button>
        {allowAll && (
          <button disabled={!ready} onClick={() => onAnswer('all')} title="Commands still need your approval each time">
            {allowAll}
          </button>
        )}
        <button disabled={!ready} onClick={() => onAnswer('no')}>Don't allow</button>
      </div>
    </div>
  );
}
