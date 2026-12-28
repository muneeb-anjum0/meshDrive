// Mirror meshdrive-protocol/{api,node,recovery,error}.rs. Preserve wire names.
export type FileId = string;
export type NodeId = string;
export type Page = { limit: number; offset: number; total: number };
export interface FileMetadata {
  file_id: FileId;
  name: string;
  size_bytes: number;
  file_plaintext_digest: string;
  chunk_size_bytes: number;
  chunk_count: number;
  effective_replication_factor: number;
  state: string;
  created_at: string;
  updated_at: string;
  deleted_at: string | null;
}
export interface NodeSummary {
  node_id: NodeId;
  display_name: string;
  endpoint_url: string;
  failure_domain: string | null;
  operational_intent: "ACTIVE" | "DRAINING" | "RETIRED";
  observed_health: "REGISTERED" | "HEALTHY" | "UNREACHABLE" | "OFFLINE";
  protocol_version: number;
  configured_quota_bytes: number;
  allocatable_bytes: number | null;
  managed_payload_bytes: number | null;
  last_seen_at: string | null;
  consecutive_failures: number;
  last_error: string | null;
}
export interface Job {
  job_id: number;
  generation_id: string;
  state: string;
  priority: number;
  reason: string;
  attempts: number;
  created: number;
  due: number;
  finished: number | null;
  last_error: string | null;
}
export interface UploadStatus {
  upload_id: string;
  target_file_name: string;
  expected_size_bytes: number | null;
  bytes_received: number;
  state: string;
  committed_file_id: FileId | null;
  error_code: string | null;
  error_message: string | null;
  created_at: string;
  updated_at: string;
}
export type ErrorEnvelope = {
  error: { code: string; message: string; request_id: string };
};
export type Session = { remaining_ms: number };
export const replication = [
  "generations",
  "under_replicated",
  "insufficient_recent_verification",
  "no_observed_readable_copy",
  "reduced_domain_diversity",
  "confirmed",
  "unreachable",
  "unknown",
  "missing",
  "corrupt",
  "reserved_bytes",
  "writing_bytes",
  "unsettled_bytes",
  "uncertain_bytes",
] as const;
export const recovery = [
  "pending",
  "running",
  "retry_wait",
  "blocked",
  "completed",
  "draining",
  "degraded",
  "excess",
  "reserved_bytes",
  "checked",
] as const;
export const summary = [
  "total_nodes",
  "eligible_nodes",
  "unavailable_nodes",
  "effective_replication_factor",
] as const;
export type Cluster = Record<(typeof summary)[number], number> & {
  storage_mode: string;
  replication: Record<(typeof replication)[number], number>;
  recovery: Record<(typeof recovery)[number], number> & {
    last_scrub: number | null;
  };
};
export function object(x: unknown): x is Record<string, unknown> {
  return typeof x === "object" && x !== null && !Array.isArray(x);
}
function count(n: unknown): n is number {
  return typeof n === "number" && Number.isSafeInteger(n) && n >= 0;
}
function counts(
  x: unknown,
  keys: readonly string[],
): x is Record<string, unknown> {
  return object(x) && keys.every((k) => count(x[k]));
}
export function isCluster(x: unknown): x is Cluster {
  return (
    counts(x, summary) &&
    typeof x.storage_mode === "string" &&
    counts(x.replication, replication) &&
    counts(x.recovery, recovery) &&
    (x.recovery.last_scrub === null || count(x.recovery.last_scrub))
  );
}
export function isSession(x: unknown): x is Session {
  return object(x) && count(x.remaining_ms) && x.remaining_ms <= 28800000;
}
