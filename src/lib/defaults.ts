export const DEFAULT_TEMPERATURE = 0.7;
export const DEFAULT_CONTEXT = 8192;

export function isDefaultTemperature(t: number): boolean {
  return Math.abs(t - DEFAULT_TEMPERATURE) < 1e-6;
}

/** Rough number of tokens, counted as in context.rs. */
export function estimateTokens(text: string): number {
  const other = text.replace(/[\x00-\x7f]+/g, '').length;
  return Math.ceil((text.length - other) / 3) + other;
}
