import { useEffect, useState } from 'react';
import { Approval } from '../lib/api';

interface Props {
  approval: Approval;
  folder: string;
  onAnswer: (choice: 'once' | 'all' | 'no') => void;
}

/** Asks the user before an agent changes a file or runs a command. */
export default function ApprovalCard({ approval, folder, onAnswer }: Props) {
  // The second click of a double-click must not approve the next question unseen.
  const [ready, setReady] = useState(false);
  useEffect(() => {
    setReady(false);
    const timer = setTimeout(() => setReady(true), 700);
    return () => clearTimeout(timer);
  }, [approval.id]);

  const command = approval.kind === 'command';
  const lines = approval.removed.split('\n').length + approval.added.split('\n').length;
  return (
    <div className="msg assistant approval" role="alertdialog" aria-label={approval.title}>
      <strong>{approval.title}</strong>
      {approval.removed && <pre className="removed">{approval.removed}</pre>}
      {(approval.added || !approval.removed) && <pre className={command ? '' : 'added'}>{approval.added || '(empty)'}</pre>}
      {(lines > 14 || approval.added.length > 900) && <div className="approval-note">This is long. Scroll to read all of it.</div>}
      <div className="approval-note">
        {command
          ? `Runs in ${folder}, but a command can reach the rest of your computer too. If you don't know what it does, choose Don't allow.`
          : `In ${folder}`}
      </div>
      <div className="modal-buttons">
        <button className="primary" disabled={!ready} onClick={() => onAnswer('once')}>Allow</button>
        {!command && (
          <button disabled={!ready} onClick={() => onAnswer('all')} title="Commands still need your approval each time">
            Allow all file changes in this reply
          </button>
        )}
        <button disabled={!ready} onClick={() => onAnswer('no')}>Don't allow</button>
      </div>
    </div>
  );
}
