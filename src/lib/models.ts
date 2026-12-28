import { useEffect, useState } from 'react';
import { ModelInfo, ProviderRow, fetchModels, providerApiKey } from './api';

/** The models a provider offers. Without a provider the last list is kept. */
export function useModels(
  provider: ProviderRow | undefined,
  onToast: (kind: 'err', text: string) => void
): ModelInfo[] {
  const [models, setModels] = useState<ModelInfo[]>([]);
  useEffect(() => {
    if (!provider) return;
    let cancelled = false;
    (async () => {
      const key = await providerApiKey(provider.id).catch(() => '');
      // LM Studio can take a moment to respond, so try twice.
      let lastErr: unknown = null;
      for (let attempt = 0; attempt < 2 && !cancelled; attempt++) {
        try {
          const list = await fetchModels(provider.base_url, key);
          if (!cancelled) setModels(list);
          return;
        } catch (e) {
          lastErr = e;
          await new Promise((r) => setTimeout(r, 800));
        }
      }
      if (!cancelled) {
        // Only after both attempts: a good list stays until there is none.
        setModels([]);
        onToast('err', `Could not load models from ${provider.name}: ${lastErr instanceof Error ? lastErr.message : String(lastErr)}`);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [provider, onToast]);
  return models;
}
