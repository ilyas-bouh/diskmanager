const UNITS = ["B", "KB", "MB", "GB", "TB", "PB"] as const;

/** Binary units (1 KB = 1024 B), which is what Explorer shows. */
export function bytes(n: number, digits = 1): string {
  if (!Number.isFinite(n) || n <= 0) return "0 B";
  const i = Math.min(Math.floor(Math.log(n) / Math.log(1024)), UNITS.length - 1);
  const v = n / 1024 ** i;
  return `${i === 0 ? v.toFixed(0) : v.toFixed(v >= 100 ? 0 : digits)} ${UNITS[i]}`;
}

const nf = new Intl.NumberFormat();

export function count(n: number): string {
  return nf.format(n);
}

export function duration(ms: number): string {
  if (ms < 1000) return `${ms} ms`;
  const s = ms / 1000;
  if (s < 60) return `${s.toFixed(1)} s`;
  const m = Math.floor(s / 60);
  return `${m} min ${Math.round(s % 60)} s`;
}

export function percent(part: number, whole: number): string {
  if (whole <= 0) return "0%";
  const p = (part / whole) * 100;
  return p < 0.1 && p > 0 ? "<0.1%" : `${p.toFixed(p < 10 ? 1 : 0)}%`;
}

/** Shortens long paths in the middle so both drive and leaf stay visible. */
export function middleEllipsis(s: string, max = 80): string {
  if (s.length <= max) return s;
  const keep = Math.floor((max - 1) / 2);
  return `${s.slice(0, keep)}…${s.slice(s.length - keep)}`;
}
