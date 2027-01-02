import { useEffect, useRef, useState } from 'react';
import { ModelInfo, ProviderRow, detectContextSize, fetchModels, getSetting, providerApiKey } from './api';

/** Size of a model's context window in tokens, and whether the user typed it in. */
export async function contextOf(model: string, info?: ModelInfo) {
  const own = parseInt((await getSetting(`ctx_override:${model}`)) || '0', 10);
  return own > 0 ? { size: own, own: true } : { size: await detectContextSize(model, info?.context_length), own: false };
}

/** The models a provider offers. LM Studio can take a moment to respond, so it is asked twice. */
export async function listModels(provider: ProviderRow) {
  const ask = async () => fetchModels(provider.base_url, await providerApiKey(provider.id));
  try {
    return await ask();
  } catch {
    await new Promise((r) => setTimeout(r, 800));
    return ask();
  }
}

/** The saved model may not be offered any more. Then it is the first one. */
export function pickModel(offered: ModelInfo[], wanted: string) {
  const info = offered.find((m) => m.id === wanted) ?? offered[0];
  return { info, model: info?.id ?? wanted };
}

/**
 * The models a provider offers. Without a provider the last list is kept. They are looked
 * up again whenever `again` changes.
 */
export function useModels(
  provider: ProviderRow | undefined,
  onToast: (kind: 'err', text: string) => void,
  again = false,
): ModelInfo[] {
  const [models, setModels] = useState<ModelInfo[]>([]);
  const listed = useRef<ProviderRow | undefined>(undefined);
  useEffect(() => {
    if (!provider) return;
    let cancelled = false;
    listModels(provider).then(
      (list) => {
        if (cancelled) return;
        setModels(list);
        listed.current = provider;
      },
      (error) => {
        if (cancelled || listed.current === provider) return;
        setModels([]);
        onToast('err', `Could not load models from ${provider.name}: ${error instanceof Error ? error.message : String(error)}`);
      }
    );
    return () => {
      cancelled = true;
    };
  }, [provider, onToast, again]);
  return models;
}
