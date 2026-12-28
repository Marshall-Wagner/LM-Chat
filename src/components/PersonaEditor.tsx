import { useEffect, useState } from 'react';
import { Mode, PersonaRow, ToolInfo, deletePersona, savePersona } from '../lib/api';

interface Props {
  mode: Mode;
  /** null creates a new one */
  persona: PersonaRow | null;
  tools: ToolInfo[];
  onSaved: (row: PersonaRow) => void;
  onDeleted: () => void;
  onClose: () => void;
  onToast: (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
}

/** Dialog for creating or changing an assistant or agent. */
export default function PersonaEditor({ mode, persona, tools, onSaved, onDeleted, onClose, onToast }: Props) {
  const noun = mode === 'agent' ? 'agent' : 'assistant';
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

  const save = async () => {
    const row = {
      id: persona?.id ?? null,
      kind: mode,
      name: name.trim(),
      system_prompt: prompt.trim(),
      tools: mode === 'agent' ? allowed : [],
    };
    try {
      const id = await savePersona(row);
      onToast('ok', `Saved "${row.name}".`);
      onSaved({ ...row, id });
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const remove = async () => {
    if (!persona || !confirm(`Delete "${persona.name}"? Chats that use it are kept.`)) return;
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
          System prompt
          <textarea
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            rows={7}
            placeholder={mode === 'agent' ? 'What this agent does and how it should work' : 'How this assistant should behave'}
          />
        </label>
        {mode === 'agent' && (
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
          <button className="primary" onClick={save} disabled={!name.trim()}>Save</button>
        </div>
      </div>
    </div>
  );
}
