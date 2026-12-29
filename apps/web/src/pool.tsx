import { Database } from "lucide-react";
import type { Cluster, NodeSummary } from "./contracts";
import { bytes } from "./format";
import { Facts } from "./components";

export function placement(n: NodeSummary) {
  if (n.operational_intent === "RETIRED") return "Retired";
  if (n.observed_health !== "HEALTHY") return "Unavailable";
  if (n.capacity_fresh === false) return "Stale observation";
  if (!n.capacity_fresh || n.allocatable_bytes === null) return "Unknown";
  if (n.operational_intent === "DRAINING") return "Draining";
  if (n.protocol_version !== 1) return "Unsupported protocol";
  if (!n.allocatable_bytes) return "No placement space";
  return bytes(n.allocatable_bytes);
}
export function Pool({ data }: { data: Cluster }) {
  const p = data.pool;
  const rf = data.effective_replication_factor;
  if (!p || data.storage_mode !== "remote_cluster") return null;
  const estimate =
    rf > 0
      ? data.eligible_nodes < rf
        ? 0
        : Math.floor(p.allocatable_bytes / rf)
      : null;
  return (
    <section className="panel pool">
      <div className="bar">
        <h2>
          <Database /> Storage pool
        </h2>
        <small>
          {p.eligible_domains} eligible failure domain
          {p.eligible_domains === 1 ? "" : "s"}
        </small>
      </div>
      <div className="poolGrid">
        <div>
          <small>Estimated space for your files</small>
          <strong>{estimate === null ? "Unknown" : bytes(estimate)}</strong>
          {p.configured_bytes > 0 && (
            <progress
              aria-label="Available share of configured quota"
              value={p.allocatable_bytes}
              max={p.configured_bytes}
            />
          )}
          <p>
            Keeps {rf} copies of each file part. Actual space depends on
            connected devices.
          </p>
        </div>
        <details>
          <summary>Technical capacity details</summary>
          <Facts
            rows={{
              "Configured quota": bytes(p.configured_bytes),
              "Reachable quota": bytes(p.reachable_bytes),
              "Eligible quota": bytes(p.eligible_bytes),
            }}
          />
          <Facts
            rows={{
              "Reachable payloads": bytes(p.observed_payload_bytes),
              "Reserved for writes": bytes(data.replication.reserved_bytes),
              "Logical files": bytes(p.logical_bytes),
            }}
          />
        </details>
      </div>
      {p.stale_nodes > 0 && (
        <p className="notice warn">
          {p.stale_nodes} stale capacity observations excluded. Refresh after
          the next health check.
        </p>
      )}
      {(p.eligible_domains < rf ||
        data.replication.reduced_domain_diversity > 0) && (
        <p className="notice warn">
          {data.eligible_nodes < rf
            ? "Too few eligible nodes for new chunks at this replication factor. "
            : ""}
          Limited domain diversity. Copies on the same computer can fail
          together.{" "}
          {data.replication.reduced_domain_diversity > 0 && (
            <>
              Generations below target diversity ·{" "}
              {data.replication.reduced_domain_diversity}
            </>
          )}
        </p>
      )}
      <details>
        <summary>How much can I store?</summary>
        <p>
          Configured quota includes offline nodes and excludes retired ones.
          Reachable quota includes draining nodes. Eligible nodes accept new
          placements. The bar shows their remaining space after disk limits and
          placement charges.
        </p>
        <p>
          The estimate divides that space by the default copy count. Unequal
          disks, replica placement and encryption overhead can reduce writable
          space. Shared chunks can save space. Logical file sizes count each
          file separately. Host labels are operator declarations.
        </p>
      </details>
    </section>
  );
}
