import { useEffect, useState } from 'react';
import { ProviderRow, getSetting, setSetting } from '../lib/api';
import { useModels } from '../lib/models';
import ModelPicker from './ModelPicker';

interface Props {
  providers: ProviderRow[];
  onToast: (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
}

const NONE = { providerId: -1, model: '' };

/** Picks the model that takes over from an agent that is stuck. */
export default function FallbackModelCard({ providers, onToast }: Props) {
  const [picked, setPicked] = useState(NONE);
  const [saved, setSaved] = useState(NONE);
  const models = useModels(providers.find((p) => p.id === picked.providerId), () => undefined);

  useEffect(() => {
    getSetting('agent_fallback')
      .then((text) => {
        if (!text) return;
        const { providerId, model } = JSON.parse(text);
        setPicked({ providerId, model });
        setSaved({ providerId, model });
      })
      .catch(() => undefined);
  }, []);

  const store = async (next: typeof NONE) => {
    const model = next.model.trim();
    const info = models.find((m) => m.id === model);
    // Agents need to know how much the model can read, and whether it can look at images.
    const text = model ? JSON.stringify({ providerId: next.providerId, model, contextLength: info?.context_length ?? null, vision: info?.vision ?? null }) : '';
    try {
      await setSetting('agent_fallback', text);
      setSaved({ ...next, model });
      onToast('ok', model ? `${model} takes over when an agent gets stuck.` : 'Agents stop when they get stuck.');
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const change = (providerId: number, model: string) => {
    setPicked({ providerId, model });
    if (providerId < 0 && saved.providerId >= 0) store(NONE);
  };

  const provider = providers.find((p) => p.id === saved.providerId);
  const changed = picked.providerId !== saved.providerId || picked.model.trim() !== saved.model;
  return (
    <div className="card">
      <h3>Fallback model for agents</h3>
      <p style={{ color: 'var(--muted)', marginTop: 0 }}>
        If an agent keeps repeating itself or its model stops working, another model can take over the task, once. It
        gets the chat and what the agent found out so far, including parts of files. With an online service this leaves
        your computer and costs money.
      </p>
      <ModelPicker {...picked} providers={providers} models={models} none="None, the agent just stops" onChange={change} />
      {picked.providerId >= 0 && (
        <div className="form-row">
          <label />
          <button className="primary" disabled={!changed || !picked.model.trim()} onClick={() => store(picked)}>Save</button>
          <span className="hint">{provider && saved.model ? `Now: ${saved.model} from ${provider.name}` : 'Not saved yet'}</span>
        </div>
      )}
    </div>
  );
}
