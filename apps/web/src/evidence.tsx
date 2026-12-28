import { HeartPulse, ShieldCheck } from "lucide-react";
import type { Cluster } from "./contracts";
import { Facts } from "./components";
export function Evidence({ data }: { data: Cluster }) {
  const r = data.replication,
    j = data.recovery;
  return (
    <>
      {(j.degraded ||
        j.blocked ||
        r.under_replicated ||
        r.corrupt ||
        r.missing ||
        r.insufficient_recent_verification ||
        data.unavailable_nodes) > 0 && (
        <div className="notice warn" role="status">
          Review protection. {j.degraded} degraded generations · {j.blocked}{" "}
          blocked jobs · {r.insufficient_recent_verification} without enough
          recent checks. Unavailable copies may return.
        </div>
      )}
      <div className="panels">
        <section className="panel">
          <h2>
            <ShieldCheck />
            Replica protection
          </h2>
          <Facts
            rows={{
              "Confirmed replicas": r.confirmed,
              "Under-replicated generations": r.under_replicated,
              "Insufficient recent verification":
                r.insufficient_recent_verification,
              "Unreachable replicas": r.unreachable,
              "Missing replicas": r.missing,
              "Corrupt replicas": r.corrupt,
            }}
          />
        </section>
        <section className="panel">
          <h2>
            <HeartPulse />
            Recovery
          </h2>
          <Facts
            rows={{
              "Pending jobs": j.pending,
              "Running jobs": j.running,
              "Waiting to retry": j.retry_wait,
              "Blocked jobs": j.blocked,
              "Draining nodes": j.draining,
              "Unavailable nodes": data.unavailable_nodes,
            }}
          />
        </section>
      </div>
    </>
  );
}
