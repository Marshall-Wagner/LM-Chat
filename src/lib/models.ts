import { useEffect, useRef, useState } from 'react';
import { ModelInfo, ProviderRow, fetchModels, providerApiKey } from './api';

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
    (async () => {
      const key = await providerApiKey(provider.id).catch(() => '');
      // LM Studio can take a moment to respond, so try twice.
      let error: unknown;
      for (let attempt = 0; attempt < 2 && !cancelled; attempt++) {
        try {
          const list = await fetchModels(provider.base_url, key);
          if (cancelled) return;
          setModels(list);
          listed.current = provider;
          return;
        } catch (e) {
          error = e;
          await new Promise((r) => setTimeout(r, 800));
        }
      }
      if (cancelled || listed.current === provider) return;
      setModels([]);
      onToast('err', `Could not load models from ${provider.name}: ${error instanceof Error ? error.message : String(error)}`);
    })();
    return () => {
      cancelled = true;
    };
  }, [provider, onToast, again]);
  return models;
}
