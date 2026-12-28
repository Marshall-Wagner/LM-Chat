/** Services and servers with a known address, to pick from when adding a provider. */
export interface Service {
  name: string;
  url: string;
  kind: string;
  /** Where to get an API key; empty if none is needed. */
  keys: string;
  note?: string;
}

const cloud = (name: string, url: string, keys: string, note?: string): Service => ({ name, url, keys, note, kind: 'openai-compatible' });

export const SERVICES: Service[] = [
  { name: 'LM Studio', url: 'http://localhost:1234/v1', kind: 'lm-studio', keys: '' },
  { name: 'Ollama', url: 'http://localhost:11434/v1', kind: 'ollama', keys: '' },
  cloud('OpenAI (ChatGPT)', 'https://api.openai.com/v1', 'platform.openai.com/api-keys', 'This is billed separately. A ChatGPT subscription does not include it.'),
  cloud('Z.ai (GLM)', 'https://api.z.ai/api/paas/v4', 'z.ai/manage-apikey/apikey-list'),
  cloud('DeepSeek', 'https://api.deepseek.com/v1', 'platform.deepseek.com/api_keys'),
  cloud('Google Gemini', 'https://generativelanguage.googleapis.com/v1beta/openai', 'aistudio.google.com/apikey'),
  cloud('Anthropic (Claude)', 'https://api.anthropic.com/v1', 'platform.claude.com/keys/api-keys', 'This is billed separately. A Claude subscription does not include it.'),
  cloud('Moonshot (Kimi)', 'https://api.moonshot.ai/v1', 'platform.kimi.ai/console/api-keys'),
  cloud('Mistral', 'https://api.mistral.ai/v1', 'console.mistral.ai/api-keys'),
  cloud('xAI (Grok)', 'https://api.x.ai/v1', 'console.x.ai'),
  cloud('Groq', 'https://api.groq.com/openai/v1', 'console.groq.com/keys'),
  cloud('OpenRouter', 'https://openrouter.ai/api/v1', 'openrouter.ai/keys', 'One key for models from many companies.'),
];
