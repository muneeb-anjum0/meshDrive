// Wire shapes follow meshdrive-protocol. Parse before displaying or acknowledging.
import { z } from "zod";

// Use the interpreter under the console CSP without probing dynamic code.
z.config({ jitless: true });
export const uuid = z.uuidv4().lowercase();
const uint = z.int().nonnegative();
const small = uint.max(65535);
const digest = z.string().regex(/^[0-9a-f]{64}$/);
const timestamp = z.iso.datetime({ offset: true });
const text = z.string();
export const file = z.object({
  file_id: uuid,
  name: text,
  size_bytes: uint,
  file_plaintext_digest: digest,
  chunk_size_bytes: uint.positive(),
  chunk_count: uint,
  effective_replication_factor: small.positive(),
  state: z.enum(["COMMITTED", "DELETED"]),
  created_at: timestamp,
  updated_at: timestamp,
  deleted_at: timestamp.nullable(),
});
const entry = z.object({
  chunk_index: uint,
  chunk_id: uuid,
  generation_id: uuid,
  plaintext_offset: uint,
  plaintext_length: uint,
  plaintext_digest: digest,
});
export const inspection = z.object({
  file,
  manifest_entries: z.array(entry),
  manifest_truncated: z.boolean(),
});
export const verification = z.object({
  file_id: uuid,
  status: z.enum([
    "VALID",
    "UNAVAILABLE",
    "MISSING",
    "CORRUPTED",
    "INCONSISTENT",
  ]),
  verified_chunks: uint,
  total_chunks: uint,
  message: text,
  replicas: z.object({
    required: small,
    confirmed: uint,
    verified: uint,
    missing: uint,
    corrupt: uint,
    authentication_failed: uint,
    unreachable: uint,
    unknown: uint,
    below_requirement: uint,
  }),
});
const intent = z.enum(["ACTIVE", "DRAINING", "RETIRED"]);
export const node = z.object({
  capacity_fresh: z.boolean().optional(),
  reserved_bytes: uint.nullable().optional(),
  node_id: uuid,
  display_name: text,
  endpoint_url: text,
  failure_domain: text.nullable(),
  operational_intent: intent,
  observed_health: z.enum(["REGISTERED", "HEALTHY", "UNREACHABLE", "OFFLINE"]),
  protocol_version: small,
  configured_quota_bytes: uint,
  allocatable_bytes: uint.nullable(),
  managed_payload_bytes: uint.nullable(),
  last_seen_at: timestamp.nullable(),
  consecutive_failures: uint,
  last_error: text.nullable(),
});
export const drain = z.object({
  intent,
  remaining: uint,
  outstanding: uint,
  affected: uint,
  blocked: uint,
  capacity_blocked: uint,
  safe_to_retire: z.boolean(),
});
export const jobStates = [
  "PENDING",
  "RUNNING",
  "RETRY_WAIT",
  "BLOCKED",
  "COMPLETED",
  "CANCELLED",
] as const;
const job = z.object({
  job_id: uint,
  generation_id: uuid,
  state: z.enum(jobStates),
  priority: z.int(),
  reason: text,
  attempts: uint,
  created: uint,
  due: uint,
  finished: uint.nullable(),
  last_error: text.nullable(),
});
export const jobs = z.array(job);
export const jobDetail = job.extend({
  source: uuid.nullable(),
  destination: uuid.nullable(),
});
export const protection = z.object({
  generation_id: uuid,
  rf: small,
  receipts: uint,
  structural: uint,
  available: uint,
  verified: uint,
  prolonged: uint,
  bad: uint,
  draining: uint,
  readable: uint,
  invalid: uint,
  unknown: uint,
  health: text,
  blocked: z.boolean(),
});
export const candidates = z.array(
  z.object({
    cursor: uint,
    generation_id: uuid,
    node_id: uuid,
    classification: text,
  }),
);
export const uploadStates = [
  "PENDING",
  "RECEIVING",
  "COMMITTING",
  "COMMITTED",
  "FAILED",
  "ABORTED",
] as const;
export const transfer = z.object({
  upload_id: uuid,
  target_file_name: text,
  expected_size_bytes: uint.nullable(),
  bytes_received: uint,
  state: z.enum(uploadStates),
  committed_file_id: uuid.nullable(),
  error_code: text.nullable(),
  error_message: text.nullable(),
  created_at: timestamp,
  updated_at: timestamp,
});
const page = z.object({
  limit: uint.positive().max(4294967295),
  offset: uint.max(4294967295),
  total: uint,
});
export const files = page.extend({ files: z.array(file) });
export const nodes = page.extend({ nodes: z.array(node) });
export const transfers = page.extend({ transfers: z.array(transfer) });
export type FileMetadata = z.infer<typeof file>;
export type NodeSummary = z.infer<typeof node>;
export type UploadStatus = z.infer<typeof transfer>;
export type Job = z.infer<typeof job>;
export type Page = z.infer<typeof page>;
export type FileId = FileMetadata["file_id"];
export type NodeId = NodeSummary["node_id"];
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
const pool = z
  .object({
    configured_bytes: uint,
    reachable_bytes: uint,
    eligible_bytes: uint,
    observed_payload_bytes: uint,
    allocatable_bytes: uint,
    logical_bytes: uint,
    eligible_domains: uint,
    stale_nodes: uint,
  })
  .refine(
    (p) =>
      p.allocatable_bytes <= p.eligible_bytes &&
      p.eligible_bytes <= p.reachable_bytes &&
      p.reachable_bytes <= p.configured_bytes,
  );
export type Cluster = Record<(typeof summary)[number], number> & {
  pool?: z.infer<typeof pool> | null;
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
    (x.pool == null || pool.safeParse(x.pool).success) &&
    typeof x.storage_mode === "string" &&
    counts(x.replication, replication) &&
    counts(x.recovery, recovery) &&
    (x.recovery.last_scrub === null || count(x.recovery.last_scrub))
  );
}
export function isSession(x: unknown): x is Session {
  return object(x) && count(x.remaining_ms) && x.remaining_ms <= 28800000;
}
