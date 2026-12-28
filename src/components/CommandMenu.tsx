import { PersonaRow } from '../lib/api';
import { Command } from '../lib/commands';

interface Props {
  /** Those that match what was typed so far. */
  commands: Command[];
  selected: number;
  /** Shown below the list */
  note: string;
  onPick: (command: Command) => void;
  onEdit: (row: PersonaRow | null) => void;
}

/** Commands to pick from, shown above the message box after typing a /. */
export default function CommandMenu({ commands, selected, note, onPick, onEdit }: Props) {
  return (
    <div className="command-menu" onMouseDown={(e) => e.preventDefault() /* keep the cursor in the message box */}>
      <div role="listbox" aria-label="Commands">
        {commands.map((c, i) => (
          <div key={c.row?.id ?? c.name} role="option" aria-selected={i === selected} onClick={() => onPick(c)}>
            <strong>/{c.name}</strong>
            <span>{c.hint}</span>
            {c.row && (
              <button className="small" onClick={(e) => { e.stopPropagation(); onEdit(c.row!); }}>Edit</button>
            )}
          </div>
        ))}
      </div>
      <div className="command-menu-end">
        <span>{note || (commands.length === 0 ? 'No command starts with that.' : '')}</span>
        <button className="small" onClick={() => onEdit(null)}>+ New command</button>
      </div>
    </div>
  );
}
