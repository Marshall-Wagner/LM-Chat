import type { Draft } from '../lib/drafts';
import { Queue } from '../lib/queue';

interface Props {
  queue: Queue;
  /** Something is in the message box already. */
  isBoxFull: boolean;
  onContinue: () => void;
  onEdit: (message: Draft) => void;
  onRemove: (message: Draft) => void;
}

const count = (n: number, what: string) => (n === 0 ? '' : n === 1 ? `1 ${what}` : `${n} ${what}s`);

/** The messages that are waiting to be sent, above the message box. */
export default function QueueList({ queue: { messages, paused }, isBoxFull, onContinue, onEdit, onRemove }: Props) {
  return (
    <div className="queue" role="group" aria-label="Queued messages">
      <div>
        <span>{paused ? 'The queue is paused.' : `${count(messages.length, 'message')} queued, sent when the reply is done.`}</span>
        {paused && <button className="small primary" onClick={onContinue}>Continue</button>}
      </div>
      <ol>
        {messages.map((message, i) => {
          const attached = [count(message.images.length, 'picture'), count(message.documents.length, 'document')].filter(Boolean).join(', ');
          return (
            <li key={i}>
              <span title={message.text}>{message.text.trim() || attached}</span>
              {message.text.trim() && attached && <small>{attached}</small>}
              <button
                className="small"
                disabled={isBoxFull}
                title={isBoxFull ? 'Send or clear what is in the message box first' : 'Take it out of the queue and put it into the message box'}
                onClick={() => onEdit(message)}
              >
                Edit
              </button>
              <button className="small" onClick={() => onRemove(message)}>Remove</button>
            </li>
          );
        })}
      </ol>
    </div>
  );
}
