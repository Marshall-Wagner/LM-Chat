import { useEffect, useState } from 'react';
import { PersonaRow, ToolInfo, deletePersona, savePersona } from '../lib/api';
import { commandName } from '../lib/commands';

interface Props {
  kind: PersonaRow['kind'];
  /** null creates a new one */
  persona: PersonaRow | null;
  tools: ToolInfo[];
  /** Whether another command has this name. */
  isTaken: (name: string) => boolean;
  onSaved: (row: PersonaRow) => void;
  onDeleted: () => void;
  onClose: () => void;
  onToast: (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
}

const TEXT = {
  chat: { noun: 'assistant', prompt: 'System prompt', hint: 'How this assistant should behave', deleted: 'Chats that use it are kept.' },
  agent: { noun: 'agent', prompt: 'System prompt', hint: 'What this agent does and how it should work', deleted: 'Tasks that use it are kept.' },
  command: { noun: 'command', prompt: 'What the agent should do', hint: 'Look through my files and write a README for them.', deleted: '' },
};

/** Dialog for creating or changing an assistant, agent or slash command. */
export default function PersonaEditor({ kind, persona, tools, isTaken, onSaved, onDeleted, onClose, onToast }: Props) {
  const { noun, ...text } = TEXT[kind];
  const [name, setName] = useState(persona?.name ?? '');
  const [prompt, setPrompt] = useState(persona?.system_prompt ?? '');
  const [allowed, setAllowed] = useState<string[]>(
    persona?.tools ?? tools.filter((t) => !t.needs_folder).map((t) => t.name)
  );

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  const finalName = kind === 'command' ? commandName(name) : name.trim();
  const save = async () => {
    const row = {
      id: persona?.id ?? null,
      kind,
      name: finalName,
      system_prompt: prompt.trim(),
      tools: kind === 'agent' ? allowed : [],
    };
    if (kind === 'command' && isTaken(finalName)) {
      onToast('warn', `There is already a command /${finalName}. Choose another name.`);
      return;
    }
    try {
      const id = await savePersona(row);
      onToast('ok', `Saved "${row.name}".`);
      onSaved({ ...row, id });
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const remove = async () => {
    if (!persona || !confirm(`Delete "${persona.name}"? ${text.deleted}`.trim())) return;
    try {
      await deletePersona(persona.id);
      onDeleted();
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const toggle = (tool: string) =>
    setAllowed((list) => (list.includes(tool) ? list.filter((t) => t !== tool) : [...list, tool]));

  const toolGrid = (list: ToolInfo[]) => (
    <div className="tool-grid">
      {list.map((t) => (
        <label key={t.name}>
          <input type="checkbox" checked={allowed.includes(t.name)} onChange={() => toggle(t.name)} />
          {t.label}
        </label>
      ))}
    </div>
  );

  return (
    <div className="modal-backdrop">
      <div className="card modal" role="dialog" aria-label={persona ? `Edit ${noun}` : `New ${noun}`}>
        <h3>{persona ? `Edit ${noun}` : `New ${noun}`}</h3>
        <label className="field">
          Name
          <input type="text" value={name} onChange={(e) => setName(e.target.value)} autoFocus />
        </label>
        <label className="field">
          {text.prompt}
          <textarea
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            rows={7}
            placeholder={text.hint}
          />
        </label>
        {kind === 'command' && (
          <div className="field">
            <span>
              Type /{finalName || 'name'} in an agent task to use it. What you type after that is added at the end. In
              Plan mode it changes nothing.
            </span>
          </div>
        )}
        {kind === 'agent' && (
          <div className="field">
            Image tools
            {toolGrid(tools.filter((t) => !t.needs_folder))}
            <span style={{ marginTop: 6 }}>Files and commands</span>
            {toolGrid(tools.filter((t) => t.needs_folder))}
            <span>
              These work in a folder you choose for each task. You are asked before every step, unless you let safe
              steps run on their own. Files the agent reads are sent to the model's provider.
            </span>
          </div>
        )}
        <div className="modal-buttons">
          {persona && <button className="danger" onClick={remove}>Delete</button>}
          <span style={{ flex: 1 }} />
          <button onClick={onClose}>Cancel</button>
          <button className="primary" onClick={save} disabled={!finalName || (kind === 'command' && !prompt.trim())}>Save</button>
        </div>
      </div>
    </div>
  );
}
