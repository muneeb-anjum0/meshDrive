export function bytes(n: number) {
  if (!Number.isSafeInteger(n) || n < 0) return "Unknown";
  const power = Math.min(5, Math.floor(Math.log2(Math.max(1, n)) / 10));
  return (
    (n / 1024 ** power).toLocaleString("en", { maximumFractionDigits: 1 }) +
    " " +
    ["B", "KiB", "MiB", "GiB", "TiB", "PiB"][power]
  );
}
export const date = (iso: string) =>
  Number.isFinite(Date.parse(iso)) ? new Date(iso).toLocaleString() : "Unknown";
export const duration = (seconds: number) =>
  Number.isFinite(seconds) && seconds >= 0
    ? Math.floor(seconds / 60) + "m " + Math.floor(seconds % 60) + "s"
    : "Unknown";
export const identifier = (id: string) =>
  id.length > 16 ? id.slice(0, 8) + "…" + id.slice(-4) : id;
export const copies = (n: number) =>
  Number.isSafeInteger(n) && n > 0 ? "RF " + n : "Unknown";
export type Transfer =
  | "preparing"
  | "transferring"
  | "awaiting acknowledgement"
  | "committed"
  | "completed"
  | "failed"
  | "cancelled locally"
  | "outcome uncertain"
  | "integrity verified";
export function uploadState(
  dispatched: boolean,
  committed: boolean,
  cancelled: boolean,
): Transfer {
  if (committed) return "committed";
  if (dispatched)
    return cancelled ? "outcome uncertain" : "awaiting acknowledgement";
  return cancelled ? "cancelled locally" : "preparing";
}
