// Factory defaults for per-chat controls, shared by reset + lock logic.
export const DEFAULT_TEMPERATURE = 0.7;
export const DEFAULT_PRESET = 'general';
export const DEFAULT_SYSTEM_PROMPT = '';
export const DEFAULT_CONTEXT = 8192;

export function isDefaultTemperature(t: number): boolean {
  return Math.abs(t - DEFAULT_TEMPERATURE) < 1e-6;
}