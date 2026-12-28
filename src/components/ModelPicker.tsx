import { useId } from 'react';
import { ModelInfo, ProviderRow } from '../lib/api';

interface Props {
  providers: ProviderRow[];
  /** -1 for none */
  providerId: number;
  model: string;
  /** Models to suggest. Others can be typed in. */
  models: ModelInfo[];
  /** Text for having no provider picked */
  none: string;
  onChange: (providerId: number, model: string) => void;
}

/** A provider and one of its models. */
export default function ModelPicker({ providers, providerId, model, models, none, onChange }: Props) {
  const list = useId();
  return (
    <>
      <div className="form-row">
        <label>Provider</label>
        <select aria-label="Provider" value={providerId} onChange={(e) => onChange(Number(e.target.value), '')}>
          <option value={-1}>{none}</option>
          {providers.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
      </div>
      {providerId >= 0 && (
        <div className="form-row">
          <label>Model</label>
          <input
            type="text"
            aria-label="Model"
            list={list}
            value={model}
            onChange={(e) => onChange(providerId, e.target.value)}
            placeholder={models.length > 0 ? 'Pick one from the list, or type its name' : 'Name of the model'}
          />
          <datalist id={list}>{models.map((m) => <option key={m.id} value={m.id} />)}</datalist>
        </div>
      )}
    </>
  );
}
