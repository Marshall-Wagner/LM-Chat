/** US dollars, with enough digits to tell small amounts apart. */
export function dollars(n: number): string {
  if (n > 0 && n < 0.0001) return 'less than $0.0001';
  const digits = n === 0 || n >= 1 ? 2 : n >= 0.01 ? 3 : 4;
  return `$${n.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: digits })}`;
}

/** An estimated cost, or nothing if it is free or not known. */
export const about = (cost: number | null | undefined) => (cost ? (cost < 0.0001 ? dollars(cost) : `about ${dollars(cost)}`) : '');
