import { useEffect, useState } from 'react';
import {
  ModelPrice,
  PriceListInfo,
  ProviderRow,
  modelPrice,
  priceListInfo,
  refreshPriceList,
  setModelPrice,
  spending,
} from '../lib/api';
import { useModels } from '../lib/models';
import { dollars } from '../lib/money';
import ModelPicker from './ModelPicker';

/** The model whose price the user wants to see. */
export interface PriceFor {
  providerId: number;
  model: string;
}

interface Props {
  providers: ProviderRow[];
  initial: PriceFor | null;
  onToast: (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
}

const SOURCES = {
  own: 'You typed this price in.',
  local: 'This server is on your computer or home network, so it counts as free.',
  list: 'This is the starting price from the list.',
};

const quiet = () => undefined;

/** Prices of models, and what was spent. */
export default function CostsCard({ providers, initial, onToast }: Props) {
  const [info, setInfo] = useState<PriceListInfo | null>(null);
  const [spent, setSpent] = useState<[number, number]>([0, 0]);
  const [loading, setLoading] = useState(false);

  const [{ providerId, model }, setPicked] = useState<PriceFor>(initial ?? { providerId: -1, model: '' });
  const models = useModels(providers.find((p) => p.id === providerId), quiet);
  const [price, setPrice] = useState<ModelPrice | null>(null);
  const [form, setForm] = useState({ input: '', output: '', cached: '' });
  const [revision, setRevision] = useState(0); // bump to look the price up again

  useEffect(() => {
    priceListInfo().then(setInfo).catch(quiet);
    spending().then(setSpent).catch(quiet);
  }, []);

  useEffect(() => {
    let cancelled = false;
    const show = (p: ModelPrice | null) => {
      if (cancelled) return;
      setPrice(p);
      const text = (n: number | null | undefined) => (n == null ? '' : String(n));
      setForm({ input: text(p?.input), output: text(p?.output), cached: text(p?.cached) });
    };
    if (providerId < 0 || !model.trim()) show(null);
    else modelPrice(providerId, model.trim()).then(show).catch(() => show(null));
    return () => {
      cancelled = true;
    };
  }, [providerId, model, revision]);

  const refresh = async () => {
    setLoading(true);
    try {
      const next = await refreshPriceList();
      setInfo(next);
      setRevision((r) => r + 1);
      onToast('ok', `Got prices for ${next.models.toLocaleString()} models.`);
    } catch (e) {
      onToast('err', String(e));
    }
    setLoading(false);
  };

  const save = async (next: { input: number; output: number; cached: number | null } | null) => {
    try {
      await setModelPrice(providerId, model.trim(), next);
      setRevision((r) => r + 1);
      onToast('ok', next ? `Saved the price of ${model.trim()}.` : `Removed your price for ${model.trim()}.`);
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const [input, output, cached] = [form.input, form.output, form.cached].map(amount);
  const valid = input !== null && output !== null && (cached !== null || !form.cached.trim());

  const field = (key: keyof typeof form, label: string, hint: string) => (
    <div className="form-row price">
      <label>{label}</label>
      <input type="text" inputMode="decimal" aria-label={label} value={form[key]} placeholder={hint} onChange={(e) => setForm({ ...form, [key]: e.target.value })} />
    </div>
  );

  return (
    <div className="card" id="costs">
      <h3>Costs</h3>
      <p style={{ color: 'var(--muted)', marginTop: 0 }}>
        LM Chat estimates what a reply costs from the tokens it used and the model's price per 1 million tokens. Your
        provider's bill can differ a little.
      </p>
      <p>
        This month {dollars(spent[0])}, in total {dollars(spent[1])}
      </p>
      <div className="form-row">
        <button className={info?.fetched_at ? '' : 'primary'} disabled={loading} onClick={refresh}>
          {loading ? 'Getting prices…' : 'Get current prices'}
        </button>
        <span className="hint">
          {info?.fetched_at
            ? `${info.models.toLocaleString()} prices from models.dev, ${new Date(info.fetched_at).toLocaleDateString(undefined, { dateStyle: 'medium' })}.`
            : 'Downloads a public price list from models.dev. Nothing about you or your chats is sent.'}
        </span>
      </div>

      <h4>Price of a model</h4>
      <ModelPicker
        providers={providers}
        providerId={providerId}
        model={model}
        models={models}
        none="Choose a provider"
        onChange={(providerId, model) => setPicked({ providerId, model })}
      />
      {providerId >= 0 && model.trim() && (
        <>
          <p className="hint">
            {price ? SOURCES[price.source] : 'The price is not known. Get the current prices, or type it in.'} US dollars per 1
            million tokens:
          </p>
          {field('input', 'Input', 'What you send, for example 0.50')}
          {field('output', 'Output', 'What the model writes, for example 2')}
          {field('cached', 'Cached input', 'Optional. Same as input if left out')}
          <div className="form-row">
            <label />
            <button className="primary" disabled={!valid} onClick={() => valid && save({ input: input!, output: output!, cached })}>
              Save my price
            </button>
            {price?.source === 'own' && <button onClick={() => save(null)}>Remove my price</button>}
          </div>
        </>
      )}
    </div>
  );
}

/** A price as people type it: 0.5, 0,5 or $0.50. null if it is not one. */
function amount(text: string): number | null {
  const plain = text.trim().replace(/^\$/, '').replace(',', '.');
  return /^(\d+\.?\d*|\.\d+)$/.test(plain) ? Number(plain) : null;
}
